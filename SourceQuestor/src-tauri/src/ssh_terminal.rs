use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, PtySize};
use serde::Serialize;
use crate::ssh_profiles::{valid_target, public_host_key};
use crate::{runner::RunOutput, ssh_protocol::{self, Capture}, store::{AppState, id as new_id}};
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::PathBuf,
    sync::{mpsc::{self, SyncSender}, atomic::{AtomicBool, Ordering}, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, State};
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle};

// portable-pty 0.9's Windows clone_killer reverses TerminateProcess's success check.
// Keep an owned handle and interpret the Windows result directly.
#[cfg(windows)]
#[derive(Debug, Clone)]
struct WindowsKiller(Arc<OwnedHandle>);
#[cfg(windows)]
impl ChildKiller for WindowsKiller {
    fn kill(&mut self) -> std::io::Result<()> {
        use windows_sys::Win32::{Foundation::STILL_ACTIVE, System::Threading::{GetExitCodeProcess, TerminateProcess}};
        let handle = self.0.as_raw_handle();
        let mut code = 0;
        unsafe {
            if GetExitCodeProcess(handle, &mut code) != 0 && code != STILL_ACTIVE as u32 { return Ok(()); }
            if TerminateProcess(handle, 1) != 0 { return Ok(()); }
            let error = std::io::Error::last_os_error();
            if GetExitCodeProcess(handle, &mut code) != 0 && code != STILL_ACTIVE as u32 { return Ok(()); }
            Err(error)
        }
    }
    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> { Box::new(self.clone()) }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalEvent {
    Output { bytes: Vec<u8> },
    Exited { code: Option<u32> },
    Ready,
}

enum Input {
    Keys(String),
    Resize(PtySize),
}

struct Grant { conversation: String, token: String }

/// Surowe wyjście sesji (ostatnie 160 KB) do pokazania modelowi jako „ekran terminala”: logi, `tail -f`, wyniki poleceń. Model widzi tylko to,
/// co użytkownik mu udostępnił: ostatnie `VISIBLE_ON_SHARE_LINES` linii z chwili udostępnienia i wszystko, co pojawi się potem. Po odebraniu
/// udostępnienia zapis jest niedostępny (`from = None`), a wcześniejsza zawartość nigdy nie wychodzi poza te ostatnie linie.
#[derive(Default)]
struct ScreenLog { bytes: Vec<u8>, from: Option<usize>, observed:u64 }

const SCREEN_BYTES: usize = 160 * 1024;
const VISIBLE_ON_SHARE_LINES: usize = 50;
/// Domyślny rozmiar ekranu dołączanego do tury modelu.
pub const SCREEN_LINES: usize = 120;
pub const SCREEN_CHARS: usize = 12_000;

/// Zamiennik zakończonego, niepustego wyniku polecenia agenta: ten wynik model ma już w historii rozmowy, więc ekran go nie powtarza.
const AGENT_RESULT_PLACEHOLDER: &[u8] = "[wynik polecenia agenta pominięty: jest w historii rozmowy]\n".as_bytes();

/// Pierwsze wystąpienie znacznika (`CPT_BEGIN_`/`CPT_END_` + cyfra szesnastkowa nonce'a) od `from`; echo ramki ma po nazwie apostrof, więc nie pasuje.
fn find_marker(bytes: &[u8], from: usize, pattern: &[u8]) -> Option<usize> {
    let mut index = from;
    while index + pattern.len() < bytes.len() {
        if &bytes[index..index + pattern.len()] == pattern && bytes[index + pattern.len()].is_ascii_hexdigit() { return Some(index); }
        index += 1;
    }
    None
}

/// Wycina z surowego wyjścia ZAKOŃCZONE bloki poleceń agenta (od `CPT_BEGIN_<nonce>` do końca linii `CPT_END_<nonce>:<kod>`): ich wynik jest w historii,
/// więc powtarzanie go na ekranie tylko zużywałoby tokeny (przy pętli autonomicznej w każdym kroku). Niepusty blok zastępuje jedna linia informacyjna.
/// Trwające polecenie (znacznik początku bez końca) zostaje widoczne w całości: to właśnie żywe logi (`tail -f`), których model nie ma gdzie indziej.
fn elide_agent_blocks(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut pos = 0;
    while let Some(begin) = find_marker(bytes, pos, b"CPT_BEGIN_") {
        let Some(end) = find_marker(bytes, begin + 10, b"CPT_END_") else { break };
        let Some(newline) = bytes[end..].iter().position(|byte| *byte == b'\n') else { break };
        out.extend_from_slice(&bytes[pos..begin]);
        let inner = &bytes[begin..end];
        let has_output = ssh_protocol::render_screen(inner).iter().any(|line| !line.trim().is_empty() && !ssh_protocol::is_internal_line(line));
        if has_output { out.extend_from_slice(AGENT_RESULT_PLACEHOLDER); }
        pos = end + newline + 1;
    }
    out.extend_from_slice(&bytes[pos..]);
    out
}

impl ScreenLog {
    fn feed(&mut self, data: &[u8]) {
        self.observed=self.observed.saturating_add(data.len() as u64);
        self.bytes.extend_from_slice(data);
        if self.bytes.len() > SCREEN_BYTES {
            let cut = self.bytes.len() - SCREEN_BYTES;
            self.bytes.drain(..cut);
            if let Some(from) = self.from.as_mut() { *from = from.saturating_sub(cut); }
        }
    }

    fn open(&mut self) {
        let mut start = 0;
        let mut seen = 0;
        for index in (0..self.bytes.len()).rev() {
            if self.bytes[index] == b'\n' { seen += 1; if seen > VISIBLE_ON_SHARE_LINES { start = index + 1; break; } }
        }
        self.from = Some(start);
    }

    fn close(&mut self) { self.from = None; }

    /// Ostatnie `max_lines` linii (do `max_chars` znaków) bez linii technicznych ramki; `None`, gdy nic nie udostępniono albo nic nie wyświetlono.
    fn text(&self, max_lines: usize, max_chars: usize) -> Option<String> {
        let from = self.from?;
        let visible = elide_agent_blocks(self.bytes.get(from..)?);
        let mut lines: Vec<String> = ssh_protocol::render_screen(&visible).into_iter().filter(|line| !ssh_protocol::is_internal_line(line)).collect();
        while lines.first().is_some_and(|line| line.trim().is_empty()) { lines.remove(0); }
        while lines.last().is_some_and(|line| line.trim().is_empty()) { lines.pop(); }
        if lines.is_empty() { return None; }
        let mut cut = lines.len() > max_lines;
        if cut { lines.drain(..lines.len() - max_lines); }
        let mut text = lines.join("\n");
        if text.chars().count() > max_chars {
            let skip = text.chars().count() - max_chars;
            text = text.chars().skip(skip).collect::<String>();
            cut = true;
        }
        Some(if cut { format!("[… wcześniejsze linie pominięto]\n{text}") } else { text })
    }
}

/// Rodzaj sesji terminala: zdalna (ssh) albo lokalna powłoka; decyduje o ramce poleceń agenta i opisie dla modelu.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionKind {
    pub shell: ssh_protocol::Shell,
    pub local: bool,
    /// Krótki klucz: `ssh`, `bash`, `pwsh`, `powershell`.
    pub key: String,
    /// Opis dla ludzi i modelu, np. „lokalny bash”, „root@host”.
    pub label: String,
}

impl SessionKind {
    pub fn ssh(target: &str) -> Self { Self { shell: ssh_protocol::Shell::Posix, local: false, key: "ssh".into(), label: target.into() } }
}

struct Session {
    id: String,
    conversation: String,
    input: SyncSender<Input>,
    process: Box<dyn ChildKiller + Send + Sync>,
    authenticated: bool,
    grant: Option<Grant>,
    capture: Option<Capture>,
    kind: SessionKind,
    manual_only: bool,
    screen: ScreenLog,
}

#[derive(Clone, Default)]
pub struct TerminalSessions(Arc<Mutex<HashMap<String, Session>>>);

impl TerminalSessions {
    pub fn has_sessions(&self) -> Result<bool, String> {
        self.0.lock().map(|sessions| !sessions.is_empty()).map_err(|_| "Blokada sesji terminala".into())
    }
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn start(
        &self,
        id: String,
        conversation: String,
        command: CommandBuilder,
        size: PtySize,
        ready_marker: Option<String>,
        pin: Option<tempfile::TempDir>,
        emit: impl Fn(TerminalEvent) + Send + Sync + 'static,
    ) -> Result<(), String> {
        self.start_kind(id, conversation, SessionKind::ssh(""), command, size, ready_marker, pin, emit)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_kind(
        &self,
        id: String,
        conversation: String,
        kind: SessionKind,
        command: CommandBuilder,
        size: PtySize,
        ready_marker: Option<String>,
        pin: Option<tempfile::TempDir>,
        emit: impl Fn(TerminalEvent) + Send + Sync + 'static,
    ) -> Result<(), String> {
        self.start_kind_mode(id, conversation, kind, command, size, ready_marker, pin, false, emit)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_kind_mode(&self, id: String, conversation: String, kind: SessionKind, command: CommandBuilder,
        size: PtySize, ready_marker: Option<String>, pin: Option<tempfile::TempDir>, manual_only: bool,
        emit: impl Fn(TerminalEvent) + Send + Sync + 'static) -> Result<(), String> {
        let mut slot = self.0.lock().map_err(|_| "Blokada terminala SSH.")?;
        if slot.contains_key(&id) || (!manual_only && slot.values().any(|session| session.conversation == conversation && !session.manual_only)) {
            return Err("Ta rozmowa ma już otwarty terminal (SSH albo lokalny). Rozłącz go przed otwarciem nowego.".into());
        }
        if slot.len() >= 16 { return Err("Osiągnięto limit 16 sesji SSH. Rozłącz nieużywaną sesję.".into()); }

        let pair = native_pty_system().openpty(size)
            .map_err(|_| "Nie można utworzyć terminala (PTY).")?;
        let mut reader = pair.master.try_clone_reader().map_err(|_| "Brak wyjścia terminala.")?;
        let mut writer = pair.master.take_writer().map_err(|_| "Brak wejścia terminala.")?;
        let mut child = pair.slave.spawn_command(command).map_err(|_| "Nie można uruchomić klienta SSH.")?;
        #[cfg(windows)]
        let process: Box<dyn ChildKiller + Send + Sync> = {
            let raw = child.as_raw_handle().ok_or("Brak uchwytu procesu terminala SSH.")?;
            match unsafe { BorrowedHandle::borrow_raw(raw) }.try_clone_to_owned() {
                Ok(handle) => Box::new(WindowsKiller(Arc::new(handle))),
                Err(_) => { let _ = child.kill(); return Err("Nie można zabezpieczyć uchwytu procesu SSH.".into()); }
            }
        };
        // Unix: portable-pty wysyła SIGHUP do procesu ssh, co zamyka sesję jak zamknięcie okna terminala.
        #[cfg(not(windows))]
        let process: Box<dyn ChildKiller + Send + Sync> = child.clone_killer();
        drop(pair.slave);

        let (input, queue) = mpsc::sync_channel(64);
        slot.insert(id.clone(), Session { id: id.clone(), conversation, input, process,
            authenticated: false, grant: None, capture: None, kind, manual_only, screen: ScreenLog::default() });
        drop(slot);

        let sessions = self.clone();
        let emit = Arc::new(emit);
        let publish = emit.clone();
        let reader_sessions = sessions.clone();
        let reader_id = id.clone();
        let read_task = thread::spawn(move || {
            let mut buffer = [0; 4096];
            let mut ready_marker = ready_marker;
            let mut tail = Vec::new();
            while let Ok(count) = reader.read(&mut buffer) {
                if count == 0 { break; }
                let bytes = &buffer[..count];
                let mut ready = false;
                if let Ok(mut slot) = reader_sessions.0.lock() {
                    if let Some(session) = slot.get_mut(&reader_id) {
                        if let Some(marker) = &ready_marker {
                            tail.extend_from_slice(bytes);
                            if tail.windows(marker.len()).any(|window| window == marker.as_bytes()) {
                                session.authenticated = true;
                                ready_marker = None;
                                ready = true;
                                tail.clear();
                            } else {
                                let discard = tail.len().saturating_sub(marker.len());
                                tail.drain(..discard);
                            }
                        }
                        session.screen.feed(bytes);
                        if let Some(result) = session.capture.as_mut().and_then(|capture| capture.feed(bytes)) {
                            if let Some(capture) = session.capture.take() {
                                let _ = capture.done.send(result);
                            }
                        }
                    }
                }
                publish(TerminalEvent::Output { bytes: bytes.to_vec() });
                if ready { publish(TerminalEvent::Ready); }
            }
        });
        let write_task = thread::spawn(move || {
            let master = pair.master;
            for event in queue {
                match event {
                    Input::Keys(data) => {
                        if writer.write_all(data.as_bytes()).and_then(|_| writer.flush()).is_err() {
                            break;
                        }
                    }
                    Input::Resize(size) => { let _ = master.resize(size); }
                }
            }
            drop(writer);
            drop(master);
        });
        thread::spawn(move || {
            let code = child.wait().ok().map(|status| status.exit_code());
            drop(pin);
            if let Ok(mut slot) = sessions.0.lock() {
                slot.remove(&id);
            }
            // Keep draining output while the PTY closes, then publish the final status.
            let _ = write_task.join();
            let _ = read_task.join();
            emit(TerminalEvent::Exited { code });
        });
        Ok(())
    }

    fn send(&self, id: &str, input: Input) -> Result<(), String> {
        let slot = self.0.lock().map_err(|_| "Blokada terminala SSH.")?;
        let session = slot.get(id)
            .ok_or("Sesja SSH została zamknięta.")?;
        // Przy udostępnionej sesji klawiatura jest zablokowana, ale automatyczne odpowiedzi emulatora terminala
        // (pozycja kursora, identyfikacja) muszą przejść: PowerShell (PSReadLine) czeka na nie po każdej linii.
        if matches!(&input, Input::Keys(data) if !is_terminal_report(data)) && session.grant.is_some() {
            return Err("Przejmij klawiaturę, aby pisać w udostępnionej sesji SSH.".into());
        }
        session.input.try_send(input).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => "Terminal SSH nie nadąża z odbiorem danych. Spróbuj ponownie.".into(),
            mpsc::TrySendError::Disconnected(_) => "Sesja SSH została zamknięta.".into(),
        })
    }

    /// Adresy aktywnych sesji SSH (login@host albo host) do pseudonimizacji danych wysyłanych do modeli.
    pub fn remote_targets(&self) -> Vec<String> {
        self.0.lock().map(|slot| slot.values().filter(|s| !s.kind.local && !s.kind.label.is_empty()).map(|s| s.kind.label.clone()).collect()).unwrap_or_default()
    }

    /// Rodzaj sesji udostępnionej agentowi w tej rozmowie (None, gdy nic nie udostępniono).
    pub fn shared_kind(&self, conversation: &str) -> Option<SessionKind> {
        let slot = self.0.lock().ok()?;
        slot.values().find(|s| s.conversation == conversation && s.grant.as_ref().is_some_and(|g| g.conversation == conversation)).map(|s| s.kind.clone())
    }

    pub fn grant(&self, conversation: &str) -> Option<String> {
        self.0.lock().ok()?.values().find(|session| session.conversation == conversation && !session.manual_only)?.grant.as_ref().filter(|grant| grant.conversation == conversation)
            .map(|grant| grant.token.clone())
    }

    fn share(&self, id: &str, conversation: Option<String>) -> Result<(), String> {
        let mut slot = self.0.lock().map_err(|_| "Blokada terminala SSH.")?;
        let session = slot.get_mut(id).filter(|session| session.authenticated)
            .ok_or("Najpierw zaloguj się do powłoki SSH.")?;
        if session.manual_only { return Err("Ta sesja jest przeznaczona wyłącznie do ręcznej pracy użytkownika.".into()); }
        if conversation.as_deref().is_some_and(|owner| owner != session.conversation) {
            return Err("Sesję SSH można udostępnić wyłącznie rozmowie, w której ją otwarto.".into());
        }
        if session.capture.is_some() { return Err("Agent wykonuje polecenie. Poczekaj albo użyj Stop w czacie.".into()); }
        session.grant = conversation.map(|conversation| Grant { conversation, token: new_id() });
        if session.grant.is_some() { session.screen.open(); } else { session.screen.close(); }
        Ok(())
    }

    /// Tekst widoczny w sesji udostępnionej tej rozmowie (do `max_lines` ostatnich linii): logi i wyniki poleceń, także tych uruchomionych poza
    /// ramką agenta (`tail -f`, zadania w tle). `None`, gdy sesji nie udostępniono albo nic się nie wyświetliło. Wołający maskuje sekrety.
    pub fn screen(&self, conversation: &str, max_lines: usize, max_chars: usize) -> Option<String> {
        let slot = self.0.lock().ok()?;
        slot.values().find(|session| session.conversation == conversation && !session.manual_only
            && session.grant.as_ref().is_some_and(|grant| grant.conversation == conversation))?.screen.text(max_lines, max_chars)
    }

    /// Monotonic transport cursor, scoped to the current conversation and grant. No text is exposed.
    pub fn observed_bytes(&self,conversation:&str,token:&str)->Option<u64> {
        self.0.lock().ok()?.values().find(|s|s.conversation==conversation && !s.manual_only && s.grant.as_ref().is_some_and(|g|g.token==token && g.conversation==conversation)).map(|s|s.screen.observed)
    }

    pub async fn run(&self, conversation: &str, token: &str, command: &str, timeout: u64,
        cancel: Arc<AtomicBool>) -> Result<RunOutput, String> {
        ssh_protocol::validate_script(command)?;
        let shell = self.0.lock().ok().and_then(|slot| slot.values().find(|s| s.conversation == conversation && !s.manual_only).map(|s| s.kind.shell))
            .ok_or("Udostępniona sesja terminala wygasła. Udostępnij aktualną sesję i ponów prośbę.")?;
        let probe = self.run_step(conversation, token, shell.probe(), timeout.min(6), cancel.clone(), true).await?;
        if probe.status != "success" { return Ok(probe); }
        if ssh_protocol::is_single_line(command) { return self.run_step(conversation, token, command, timeout, cancel, false).await; }
        self.run_script(conversation, token, command, shell, timeout, cancel).await
    }

    /// Skrypt wieloliniowy albo dłuższy niż jedna linia: przesyła go jako plik tymczasowy kawałkami (każdy to zwykły, jednolinijkowy krok
    /// ramki), uruchamia w osobnym procesie powłoki i usuwa pliki. Wynik to wynik uruchomienia; błąd przesyłania kończy się czytelnym komunikatem.
    async fn run_script(&self, conversation: &str, token: &str, script: &str, shell: ssh_protocol::Shell, timeout: u64, cancel: Arc<AtomicBool>) -> Result<RunOutput, String> {
        let plan = ssh_protocol::script_plan(shell, script, &new_id().replace('-', ""));
        let started = Instant::now();
        for step in &plan.upload {
            let sent = self.run_step(conversation, token, step, timeout.min(30), cancel.clone(), false).await?;
            if sent.status != "success" {
                let _ = self.run_step(conversation, token, &plan.cleanup, 10, cancel.clone(), false).await;
                let reason = if sent.status == "success" { String::new() } else { format!("{}{}", sent.stdout, sent.stderr) };
                return Ok(RunOutput { stdout: String::new(), stderr: format!("Nie udało się przesłać skryptu do sesji (brak base64 albo /tmp tylko do odczytu?): {}", reason.trim()),
                    exit_code: sent.exit_code, status: "error".into(), duration_ms: started.elapsed().as_millis() as u64 });
            }
        }
        let mut result = self.run_step(conversation, token, &plan.run, timeout, cancel, false).await?;
        result.duration_ms = started.elapsed().as_millis() as u64;
        Ok(result)
    }

    async fn run_step(&self, conversation: &str, token: &str, command: &str, timeout: u64,
        cancel: Arc<AtomicBool>, clear_line: bool) -> Result<RunOutput, String> {
        let nonce = new_id().replace('-', "");
        let (done, result) = mpsc::channel();
        let started = Instant::now();
        let session_id = {
            let mut slot = self.0.lock().map_err(|_| "Blokada terminala SSH.")?;
            let session = slot.values_mut().find(|session| session.conversation == conversation && session.grant.as_ref().is_some_and(|grant|
                grant.token == token && grant.conversation == conversation))
                .ok_or("Udostępniona sesja terminala wygasła. Udostępnij aktualną sesję i ponów prośbę.")?;
            let shell = session.kind.shell;
            let mut line = ssh_protocol::framed_command_for(shell, command, &nonce);
            if clear_line { line.insert(0, shell.clear_line()); }
            if line.len() > 3800 { return Err("Polecenie terminala jest zbyt długie po przetworzeniu.".into()); }
            if session.capture.is_some() { return Err("W sesji SSH już trwa polecenie.".into()); }
            if cancel.load(Ordering::SeqCst) { return Err("Anulowano polecenie SSH przed wysłaniem.".into()); }
            session.input.try_send(Input::Keys(line)).map_err(|_| "Terminal SSH nie przyjmuje danych.")?;
            session.capture = Some(Capture::new(&nonce, done));
            session.id.clone()
        };
        loop {
            match result.try_recv() {
                Ok((stdout, code)) => return Ok(RunOutput { stdout, stderr: String::new(), exit_code: Some(code),
                    status: if code == 0 { "success" } else { "error" }.into(), duration_ms: started.elapsed().as_millis() as u64 }),
                Err(mpsc::TryRecvError::Disconnected) => return Err("Sesja SSH zakończyła się przed otrzymaniem wyniku.".into()),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            let cancelled = cancel.load(Ordering::SeqCst);
            if cancelled || started.elapsed() >= Duration::from_secs(timeout) {
                let mut slot = self.0.lock().map_err(|_| "Blokada terminala SSH.")?;
                let mut stdout=String::new();
                if let Some(session) = slot.get_mut(&session_id) {
                    stdout=session.capture.as_ref().map(Capture::partial).unwrap_or_default();
                    let _ = session.input.try_send(Input::Keys("\x03".into()));
                    session.capture = None;
                    session.grant = None;
                    session.screen.close();
                }
                return Ok(RunOutput { stdout, stderr: "Przerwano oczekiwanie. Sprawdź stan polecenia w terminalu przed wznowieniem.".into(),
                    exit_code: None, status: if cancelled { "cancelled" } else { "timeout" }.into(),
                    duration_ms: started.elapsed().as_millis() as u64 });
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub fn close(&self, id: Option<&str>) -> Result<(), String> {
        let mut slot = self.0.lock().map_err(|_| "Blokada terminala SSH.")?;
        let mut error = None;
        for session in slot.values_mut().filter(|session| id.is_none_or(|id| session.id == id)) {
            if session.process.kill().is_err() { error = Some("Nie można rozłączyć sesji SSH.".to_owned()); }
        }
        error.map_or(Ok(()), Err)
    }

    pub fn close_conversation(&self, conversation: &str) -> Result<(), String> {
        let mut slot = self.0.lock().map_err(|_| "Blokada terminala SSH.")?;
        for session in slot.values_mut().filter(|session| session.conversation == conversation) {
            session.process.kill().map_err(|_| "Nie można rozłączyć sesji SSH.")?;
        }
        Ok(())
    }
}

/// Testy innych modułów: lokalny bash udostępniony rozmowie (jak w `local_shells_keep_state_and_report_exit_codes`).
#[cfg(all(test, unix))]
impl TerminalSessions {
    pub(crate) fn test_shared_bash(&self, conversation: &str, cwd: &std::path::Path) -> Option<String> {
        let (program, kind) = local_shell("bash").ok()?;
        let nonce = new_id().replace('-', "");
        let id = format!("test-{}", new_id());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let terminal = self.clone();
        let sid = id.clone();
        self.start_kind(id.clone(), conversation.into(), kind.clone(), local_command(&program, &kind, cwd, &nonce), size(160, 40),
            Some(ssh_protocol::marker("READY", &nonce)), None, move |event| {
                if let TerminalEvent::Output { bytes } = &event { if bytes.windows(4).any(|w| w == b"\x1b[6n") { let _ = terminal.send(&sid, Input::Keys("\x1b[1;1R".into())); } }
                if matches!(event, TerminalEvent::Ready) { let _ = ready_tx.send(()); }
            }).ok()?;
        ready_rx.recv_timeout(std::time::Duration::from_secs(30)).ok()?;
        self.share(&id, Some(conversation.into())).ok()?;
        Some(id)
    }
    pub(crate) fn test_unshare(&self, id: &str) { let _ = self.share(id, None); }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize { cols: cols.clamp(56, 500), rows: rows.clamp(1, 200), pixel_width: 0, pixel_height: 0 }
}

/// Systemowy klient OpenSSH. Na Windows wyłącznie wbudowany, na Linuksie pakiet `openssh-client`.
#[cfg(windows)]
fn ssh_client() -> Result<PathBuf, String> {
    let root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Brak katalogu Windows.")?);
    let client = root.join("System32").join("OpenSSH").join("ssh.exe");
    if !client.is_file() { return Err("Windows OpenSSH Client nie jest zainstalowany.".into()); }
    Ok(client)
}
#[cfg(not(windows))]
fn ssh_client() -> Result<PathBuf, String> {
    ["/usr/bin/ssh", "/bin/ssh", "/usr/local/bin/ssh"].iter().map(PathBuf::from).find(|path| path.is_file())
        .ok_or_else(|| "Klient OpenSSH nie jest zainstalowany. Zainstaluj pakiet openssh-client (sudo apt install openssh-client).".into())
}

/// Minimalne środowisko klienta SSH: profil użytkownika, agent kluczy i ścieżka do systemowych narzędzi.
#[cfg(windows)]
fn ssh_environment(command: &mut CommandBuilder, client: &std::path::Path) {
    for name in ["USERPROFILE", "HOMEDRIVE", "HOMEPATH", "USERNAME", "USERDOMAIN",
        "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "ProgramData", "SSH_AUTH_SOCK"] {
        if let Some(value) = std::env::var_os(name) { command.env(name, value); }
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        let system = PathBuf::from(&root).join("System32");
        let openssh = client.parent().map(|dir| dir.display().to_string()).unwrap_or_default();
        command.env("SystemRoot", &root);
        command.env("WINDIR", &root);
        command.env("PATH", format!("{openssh};{}", system.display()));
    }
}
#[cfg(not(windows))]
fn ssh_environment(command: &mut CommandBuilder, _client: &std::path::Path) {
    // Bez DISPLAY: hasło nigdy nie trafia do graficznego askpass innego programu.
    for name in ["HOME", "USER", "LOGNAME", "SSH_AUTH_SOCK", "XDG_RUNTIME_DIR", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) { command.env(name, value); }
    }
    command.env("PATH", "/usr/local/bin:/usr/bin:/bin");
}

/// Polityka klucza hosta. Przypięty klucz: ścisła weryfikacja względem niego. Bez przypięcia: `accept-new`,
/// czyli pierwsze połączenie zapamiętuje klucz w known_hosts użytkownika, a późniejsza zmiana klucza blokuje połączenie.
fn host_key_policy(pinned: bool) -> &'static str {
    if pinned { "StrictHostKeyChecking=yes" } else { "StrictHostKeyChecking=accept-new" }
}

const LOG_TAIL: usize = 4096;

/// Usuwa sekwencje ANSI i znaki sterujące z wyjścia klienta ssh, zostawia ostatnie `limit` znaków po maskowaniu sekretów.
fn clean_ssh_output(bytes: &[u8], limit: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(n) = chars.next() { if ('@'..='~').contains(&n) { break; } }
            } else { chars.next(); }
        } else if c == '\n' || c == '\t' || !c.is_control() {
            out.push(c);
        }
    }
    let lines: Vec<&str> = out.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    let joined = lines.join("\n");
    let start = joined.char_indices().rev().nth(limit).map(|(i, _)| i).unwrap_or(0);
    crate::store::redact(&joined[start..])
}

/// Czytelna przyczyna nieudanego połączenia na podstawie komunikatów OpenSSH.
fn ssh_failure_reason(output: &str, host: &str) -> String {
    let has = |needle: &str| output.contains(needle);
    if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        format!("Klucz hosta {host} różni się od zapamiętanego (możliwe podszycie się pod serwer). Jeśli serwer przeinstalowano, usuń stary wpis: ssh-keygen -R {host}")
    } else if has("Host key verification failed") {
        "Weryfikacja klucza hosta nie powiodła się (klucz niezgodny z przypiętym w profilu albo z known_hosts).".into()
    } else if has("Permission denied") || has("Too many authentication failures") {
        "Odmowa dostępu: sprawdź login, hasło albo klucz prywatny.".into()
    } else if has("Could not resolve hostname") {
        "Nie można rozwiązać nazwy hosta.".into()
    } else if has("Connection refused") {
        "Serwer odrzucił połączenie (port zamknięty albo sshd nie działa).".into()
    } else if has("timed out") {
        "Przekroczono czas połączenia z serwerem.".into()
    } else if has("No route to host") || has("Network is unreachable") {
        "Brak trasy do serwera (sieć albo VPN).".into()
    } else if has("Connection closed") || has("Connection reset") {
        "Serwer zamknął połączenie przed zalogowaniem.".into()
    } else {
        "Sesja SSH zakończyła się przed zalogowaniem.".into()
    }
}

#[derive(Default)]
struct SessionLogState { ready: bool, tail: Vec<u8>, host_key_added: bool }

/// Log techniczny sesji terminala SSH (kategoria `ssh`): zalogowanie, zapamiętany klucz hosta, zakończenie, błąd klienta.
/// Zapisuje tylko wyjście sprzed zalogowania (komunikaty OpenSSH), nigdy klawiszy ani treści sesji.
struct SessionLog {
    state: Arc<AppState>,
    /// `ssh` dla sesji zdalnych, `terminal` dla lokalnych powłok.
    category: &'static str,
    conversation: String,
    session: String,
    host: String,
    started: Instant,
    inner: Mutex<SessionLogState>,
}

impl SessionLog {
    fn write(&self, level: &str, action: &str, status: &str, mut details: serde_json::Value, message: &str) {
        details["session_id"] = self.session.clone().into();
        details["host"] = self.host.clone().into();
        details["duration_ms"] = (self.started.elapsed().as_millis() as u64).into();
        let _ = self.state.log(level, self.category, action, status, Some(&self.conversation), details, message);
    }

    fn event(&self, event: &TerminalEvent) {
        let Ok(mut inner) = self.inner.lock() else { return };
        match event {
            TerminalEvent::Output { bytes } if !inner.ready => {
                inner.tail.extend_from_slice(bytes);
                let excess = inner.tail.len().saturating_sub(LOG_TAIL);
                inner.tail.drain(..excess);
                if !inner.host_key_added && String::from_utf8_lossy(&inner.tail).contains("Permanently added") {
                    inner.host_key_added = true;
                    self.write("info", "host_key_added", "success", serde_json::json!({}),
                        &format!("Zapamiętano klucz nowego hosta {} w known_hosts", self.host));
                }
            }
            TerminalEvent::Ready => {
                inner.ready = true;
                inner.tail.clear();
                let message = if self.category == "ssh" { format!("Zalogowano do {}", self.host) } else { format!("Uruchomiono powłokę: {}", self.host) };
                self.write("info", "terminal_ready", "success", serde_json::json!({}), &message);
            }
            TerminalEvent::Exited { code } => {
                if inner.ready {
                    let ok = *code == Some(0);
                    self.write(if ok { "info" } else { "warning" }, "terminal_closed", if ok { "success" } else { "error" },
                        serde_json::json!({"exit_code": code}), &if self.category == "ssh" { format!("Zakończono sesję SSH z {}", self.host) } else { format!("Zakończono powłokę: {}", self.host) });
                } else {
                    let output = clean_ssh_output(&inner.tail, 1500);
                    let reason = if self.category == "ssh" { ssh_failure_reason(&output, &self.host) } else { format!("Powłoka {} zakończyła się przed gotowością.", self.host) };
                    self.write("error", "terminal_failed", "error", serde_json::json!({"exit_code": code, "ssh_output": output}), &reason);
                }
            }
            _ => {}
        }
    }
}

fn ssh_command(target: &str, password: bool, port: Option<u16>, pin: Option<&str>, nonce: &str, saved_password: Option<&str>, identity: &str) -> Result<(CommandBuilder, Option<tempfile::TempDir>), String> {
    if !valid_target(target) {
        return Err("Podaj alias SSH, host lub adres w formacie użytkownik@host.".into());
    }
    if password && !target.contains('@') {
        return Err("W trybie hasła podaj użytkownika SSH.".into());
    }
    let pinned = public_host_key(pin.unwrap_or_default())?;
    let client = ssh_client()?;
    let mut command = CommandBuilder::new(&client);
    command.args([
        "-tt", "-o", "BatchMode=no", "-o", host_key_policy(pinned.is_some()),
        "-o", "ConnectTimeout=15", "-o", "ClearAllForwardings=yes", "-o", "ForwardAgent=no",
    ]);
    if password {
        command.args(["-o", "PubkeyAuthentication=no", "-o", "PasswordAuthentication=yes",
            "-o", if saved_password.is_some() {"KbdInteractiveAuthentication=no"} else {"KbdInteractiveAuthentication=yes"}, "-o", if saved_password.is_some() {"PreferredAuthentications=password"} else {"PreferredAuthentications=keyboard-interactive,password"}]);
        if saved_password.is_some() { command.args(["-o", "NumberOfPasswordPrompts=1"]); }
    }
    // Klucz prywatny wskazany w profilu: tylko ten klucz (bez prób kluczami agenta). Hasło do klucza OpenSSH zapyta w terminalu.
    if !identity.is_empty() {
        if password { return Err("Wybierz jedno: logowanie hasłem albo kluczem prywatnym.".into()); }
        command.args(["-o", "IdentitiesOnly=yes"]);
    }
    if let Some(port) = port {
        if port == 0 { return Err("Port SSH musi mieć wartość od 1 do 65535.".into()); }
        command.arg("-p");
        command.arg(port.to_string());
    }
    let mut pin_file = match pinned {
        Some((kind, key)) => {
            let directory = tempfile::tempdir().map_err(|_| "Nie można przygotować klucza hosta.")?;
            let known_hosts = directory.path().join("known_hosts");
            std::fs::write(&known_hosts, format!("cpt-verified {kind} {key}\n"))
                .map_err(|_| "Nie można zapisać klucza hosta.")?;
            command.args(["-o", "HostKeyAlias=cpt-verified", "-o", "GlobalKnownHostsFile=none",
                "-o", "UpdateHostKeys=no", "-o", "VerifyHostKeyDNS=no"]);
            command.arg("-o");
            command.arg(format!("UserKnownHostsFile=\"{}\"", known_hosts.display().to_string().replace('\\', "/")));
            Some(directory)
        }
        None => None,
    };
    if !identity.is_empty() {
        #[cfg(windows)]
        let identity = crate::ssh_files::session_identity(std::path::Path::new(identity), &mut pin_file)?;
        command.arg("-i");
        command.arg(identity);
    }
    command.args(["--", target, &ssh_protocol::remote_shell(nonce)]);
    command.env_clear();
    ssh_environment(&mut command, &client);
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("SSH_ASKPASS_REQUIRE", "never");
    if let Some(secret) = saved_password {
        let username=target.split_once('@').ok_or("Brak użytkownika SSH.")?.0;
        crate::ssh_askpass::configure(&mut command, &mut pin_file, username, secret)?;
    }
    Ok((command, pin_file))
}

// Desktop IPC only. Manual keystrokes and scrollback are kept separate from agent output.
type S<'a> = State<'a, Arc<AppState>>;
#[tauri::command]
#[allow(clippy::too_many_arguments)] // parametry odzwierciedlają obiekt wywołania IPC z frontendu
pub fn ssh_terminal_start(
    state: S<'_>,
    id: String,
    conversation_id: String,
    profile_id: Option<String>,
    target: String,
    password: bool,
    host_key: Option<String>,
    identity_file: Option<String>,
    manual_only: Option<bool>,
    port: Option<u16>,
    cols: u16,
    rows: u16,
    output: Channel<TerminalEvent>,
) -> Result<(), String> {
    if uuid::Uuid::parse_str(&id).is_err() {
        return Err("Nieprawidłowy identyfikator sesji SSH.".into());
    }
    // Serialize admission with conversation deletion; a deleted chat must not acquire a new PTY.
    if state.runtime.updating.load(Ordering::SeqCst) { return Err("Trwa instalacja aktualizacji".into()); }
    let _active = state.active.lock().map_err(|_| "Blokada zadania")?;
    if state.runtime.updating.load(Ordering::SeqCst) {return Err("Trwa instalacja aktualizacji".into());}
    let valid = state.with_db(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=0)",
        [&conversation_id], |row| row.get::<_,bool>(0)))?;
    if !valid { return Err("Wybierz aktywną rozmowę dla terminala SSH.".into()); }
    let nonce = new_id().replace('-', "");
    let profile_label = profile_id.clone();
    let (target,password,port,host_key,credential,identity) = if let Some(profile_id) = profile_id {
        let (profile,credential)=crate::ssh_profiles::connection(&state,&profile_id)?;
        // Login zapisany przy haśle albo kluczu prywatnym; przy konfiguracji OpenSSH pusty (alias).
        let expected=if !profile.username.is_empty() {format!("{}@{}",profile.username,profile.target)} else {profile.target.clone()};
        if target.trim()!=expected || password!=profile.password || port!=profile.port || host_key.as_deref().unwrap_or("").trim()!=profile.host_key
            || identity_file.as_deref().unwrap_or("").trim()!=profile.identity_file {
            return Err("Profil SSH zmienił się. Wybierz go ponownie przed połączeniem.".into());
        }
        (expected,profile.password,profile.port,Some(profile.host_key),credential,profile.identity_file)
    } else {
        let identity=crate::ssh_profiles::valid_identity_file(identity_file.as_deref().unwrap_or(""))?;
        (target,password,port,host_key,None,identity)
    };
    let host = target.trim().to_string();
    let pinned = host_key.as_deref().is_some_and(|key| !key.trim().is_empty());
    let auth = if password { if credential.is_some() { "saved_password" } else { "password" } } else if !identity.is_empty() { "key" } else { "openssh_config" };
    let details = serde_json::json!({"session_id": id, "host": host, "port": port, "auth": auth, "profile": profile_label,
        "host_key": if pinned { "pinned" } else { "accept-new" }});
    let fail = |error: String| {
        let _ = state.log("error", "ssh", "terminal_start", "error", Some(&conversation_id), details.clone(), &error);
        Err(error)
    };
    let (command, pin) = match ssh_command(&host, password, port, host_key.as_deref(), &nonce, credential.as_deref(), &identity) {
        Ok(value) => value,
        Err(error) => return fail(error),
    };
    let log = SessionLog { state: state.inner().clone(), category: "ssh", conversation: conversation_id.clone(), session: id.clone(), host: host.clone(),
        started: Instant::now(), inner: Mutex::new(SessionLogState::default()) };
    if let Err(error) = state.ssh_terminal.start_kind_mode(id, conversation_id.clone(), SessionKind::ssh(&host), command, size(cols, rows), Some(ssh_protocol::marker("READY", &nonce)), pin, manual_only.unwrap_or(false), move |event| {
        log.event(&event);
        let _ = output.send(event);
    }) { return fail(error); }
    let _ = state.log("info", "ssh", "terminal_start", "started", Some(&conversation_id), details, &format!("Łączenie z {host}"));
    Ok(())
}

/// Automatyczna odpowiedź emulatora terminala: raport pozycji kursora `ESC[wiersz;kolumnaR` albo identyfikacja `ESC[?…c`.
fn is_terminal_report(data: &str) -> bool {
    let Some(body) = data.strip_prefix("\x1b[") else { return false };
    let (body, last) = body.split_at(body.len().saturating_sub(1));
    match last {
        "R" => !body.is_empty() && body.split(';').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())),
        "c" => body.strip_prefix('?').unwrap_or(body).bytes().all(|b| b.is_ascii_digit() || b == b';'),
        _ => false,
    }
}

/// Program i rodzaj lokalnej powłoki wybranej w GUI: bash (Linux/macOS), pwsh (PowerShell 7), powershell (Windows PowerShell 5.1).
fn local_shell(choice: &str) -> Result<(PathBuf, SessionKind), String> {
    use ssh_protocol::Shell;
    let first = |candidates: &[PathBuf]| candidates.iter().find(|p| p.is_file()).cloned();
    let kind = |shell, key: &str, label: &str| SessionKind { shell, local: true, key: key.into(), label: label.into() };
    match choice {
        "bash" if !cfg!(windows) => first(&["/bin/bash".into(), "/usr/bin/bash".into()])
            .map(|p| (p, kind(Shell::Posix, "bash", "lokalny bash"))).ok_or_else(|| "Brak programu /bin/bash.".into()),
        "pwsh" => {
            let program = if cfg!(windows) {
                let mut candidates: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).map(|dir| dir.join("pwsh.exe")).collect()).unwrap_or_default();
                if let Some(files) = std::env::var_os("ProgramFiles") { candidates.push(PathBuf::from(files).join("PowerShell").join("7").join("pwsh.exe")); }
                first(&candidates)
            } else {
                first(&["/usr/bin/pwsh".into(), "/opt/microsoft/powershell/7/pwsh".into(), "/snap/bin/pwsh".into(), "/usr/local/bin/pwsh".into()])
            };
            program.map(|p| (p, kind(Shell::PowerShell, "pwsh", "lokalny PowerShell 7")))
                .ok_or_else(|| "PowerShell 7 (pwsh) nie jest zainstalowany.".into())
        }
        "powershell" if cfg!(windows) => {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            first(&[root.join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe")])
                .map(|p| (p, kind(Shell::PowerShell, "powershell", "lokalny Windows PowerShell"))).ok_or_else(|| "Brak Windows PowerShell.".into())
        }
        _ => Err("Nieobsługiwana powłoka terminala lokalnego.".into()),
    }
}

/// Środowisko lokalnej powłoki: zmienne potrzebne do pracy (PATH użytkownika, katalog domowy, język, sesja graficzna),
/// bez dziedziczenia reszty środowiska aplikacji (klucze API itp.).
fn local_environment(command: &mut CommandBuilder) {
    command.env_clear();
    let names: &[&str] = if cfg!(windows) {
        &["PATH", "PATHEXT", "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "ProgramData", "ProgramFiles", "ProgramFiles(x86)",
          "ProgramW6432", "SystemRoot", "SystemDrive", "WINDIR", "COMSPEC", "TEMP", "TMP", "USERNAME", "USERDOMAIN", "COMPUTERNAME", "OS",
          "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "PSModulePath", "SSH_AUTH_SOCK"]
    } else {
        &["PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
          "XDG_CACHE_HOME", "XDG_STATE_HOME", "DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "SSH_AUTH_SOCK"]
    };
    for name in names {
        if let Some(value) = std::env::var_os(name) { command.env(name, value); }
    }
    if !cfg!(windows) && std::env::var_os("LANG").is_none() { command.env("LANG", "C.UTF-8"); }
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("POWERSHELL_TELEMETRY_OPTOUT", "1");
    command.env("POWERSHELL_UPDATECHECK", "Off");
}

fn local_command(program: &std::path::Path, kind: &SessionKind, cwd: &std::path::Path, nonce: &str) -> CommandBuilder {
    let mut command = CommandBuilder::new(program);
    match kind.shell {
        ssh_protocol::Shell::Posix => { command.arg("-c"); command.arg(ssh_protocol::posix_bootstrap(&program.to_string_lossy(), nonce)); }
        ssh_protocol::Shell::PowerShell => { command.args(["-NoLogo", "-NoExit", "-Command"]); command.arg(ssh_protocol::powershell_bootstrap(nonce)); }
    }
    command.cwd(cwd);
    local_environment(&mut command);
    command
}

/// Terminal lokalny: powłoka na tym komputerze w PTY, w folderze roboczym rozmowy (albo w katalogu domowym).
/// Udostępnianie agentowi, zgody i ramkowanie poleceń działają jak w sesji SSH.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn local_terminal_start(state: S<'_>, id: String, conversation_id: String, shell: String, cols: u16, rows: u16, output: Channel<TerminalEvent>) -> Result<(), String> {
    if state.runtime.updating.load(Ordering::SeqCst) {return Err("Trwa instalacja aktualizacji".into());}
    if uuid::Uuid::parse_str(&id).is_err() { return Err("Nieprawidłowy identyfikator sesji terminala.".into()); }
    let _active = state.active.lock().map_err(|_| "Blokada zadania")?;
    if state.runtime.updating.load(Ordering::SeqCst) {return Err("Trwa instalacja aktualizacji".into());}
    let valid = state.with_db(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=0)",
        [&conversation_id], |row| row.get::<_,bool>(0)))?;
    if !valid { return Err("Wybierz aktywną rozmowę dla terminala lokalnego.".into()); }
    let folder = state.with_db(|db| db.query_row("SELECT working_directory FROM conversations WHERE id=?1", [&conversation_id], |row| row.get::<_,String>(0)))?;
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let cwd = Some(PathBuf::from(folder.trim())).filter(|p| !p.as_os_str().is_empty() && p.is_dir()).unwrap_or(home);
    let details = serde_json::json!({"session_id": id, "shell": shell, "cwd": cwd.to_string_lossy()});
    let fail = |error: String| {
        let _ = state.log("error", "terminal", "terminal_start", "error", Some(&conversation_id), details.clone(), &error);
        Err(error)
    };
    let (program, kind) = match local_shell(&shell) { Ok(value) => value, Err(error) => return fail(error) };
    let nonce = new_id().replace('-', "");
    let command = local_command(&program, &kind, &cwd, &nonce);
    let label = kind.label.clone();
    let log = SessionLog { state: state.inner().clone(), category: "terminal", conversation: conversation_id.clone(), session: id.clone(), host: label.clone(),
        started: Instant::now(), inner: Mutex::new(SessionLogState::default()) };
    if let Err(error) = state.ssh_terminal.start_kind(id, conversation_id.clone(), kind, command, size(cols, rows), Some(ssh_protocol::marker("READY", &nonce)), None, move |event| {
        log.event(&event);
        let _ = output.send(event);
    }) { return fail(error); }
    let _ = state.log("info", "terminal", "terminal_start", "started", Some(&conversation_id), details, &format!("Uruchamianie: {label}"));
    Ok(())
}

#[tauri::command]
pub fn ssh_terminal_input(state: S<'_>, id: String, data: String) -> Result<(), String> {
    if data.len() > 65536 {
        return Err("Wklejono zbyt dużo danych do terminala.".into());
    }
    state.ssh_terminal.send(&id, Input::Keys(data))
}

#[tauri::command]
pub fn ssh_terminal_resize(state: S<'_>, id: String, cols: u16, rows: u16) -> Result<(), String> {
    state.ssh_terminal.send(&id, Input::Resize(size(cols, rows)))
}

#[tauri::command]
pub fn ssh_terminal_close(state: S<'_>, id: String) -> Result<(), String> {
    let result = state.ssh_terminal.close(Some(&id));
    let _ = state.log(if result.is_ok() { "info" } else { "error" }, "ssh", "terminal_close", if result.is_ok() { "success" } else { "error" },
        None, serde_json::json!({"session_id": id}), result.as_ref().err().map_or("Użytkownik rozłączył sesję SSH", String::as_str));
    result
}

#[tauri::command]
pub async fn ssh_terminal_share(state: S<'_>, id: String, conversation_id: Option<String>, confirm_takeover: Option<bool>) -> Result<(), String> {
    share_terminal_confirmed(state.inner().clone(), id, conversation_id, confirm_takeover.unwrap_or(false)).await
}

#[cfg(test)]
async fn share_terminal(state: Arc<AppState>, id: String, conversation_id: Option<String>) -> Result<(), String> {
    share_terminal_confirmed(state,id,conversation_id,false).await
}

async fn share_terminal_confirmed(state: Arc<AppState>, id: String, conversation_id: Option<String>, confirmed: bool) -> Result<(), String> {
    let result = {
    // Synchronizacja z usuwaniem rozmowy; aktywna tura nie blokuje udostępnienia.
    let _active = state.active.lock().map_err(|_| "Blokada zadania")?;
    if state.runtime.updating.load(Ordering::SeqCst) {return Err("Trwa instalacja aktualizacji".into());}
    if let Some(conversation) = &conversation_id {
        let valid = state.with_db(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=0)",
            [conversation], |row| row.get::<_,bool>(0)))?;
        if !valid { return Err("Wybierz aktywną rozmowę.".into()); }
    }
    if conversation_id.is_none() && !confirmed {
        let owner = state.ssh_terminal.0.lock().map_err(|_| "Blokada terminala SSH")?.get(&id).and_then(|s|s.grant.as_ref().map(|g|g.conversation.clone()));
        if let Some(owner)=owner {
            if _active.as_ref().is_some_and(|a|a.conversation_id==owner) || crate::task_runtime::has_live_tasks(&state,&owner)? {
                return Err("[SSH_TAKEOVER_CONFIRM] Agent pracuje. Potwierdź przejęcie terminala; może ono przerwać zadanie.".into());
            }
        }
    }
    let result = state.ssh_terminal.share(&id, conversation_id.clone());
    result
    };
    let shared = conversation_id.is_some();
    if result.is_ok() {
        let _ = state.log("info", "ssh", if shared { "terminal_share" } else { "terminal_unshare" }, "success", conversation_id.as_deref(),
            serde_json::json!({"session_id": id}), if shared { "Udostępniono sesję SSH agentowi" } else { "Odebrano agentowi dostęp do sesji SSH" });
        state.changed();
        if let Some(conv) = conversation_id.as_deref() {
            if let Some(task) = crate::task_runtime::foreground_id(&state, conv)? {
                if let Err(error) = crate::task_runtime::steer(state.clone(), task,
                    "Udostępniłem terminal tej rozmowie w trakcie pracy. Sprawdź bieżący stan udostępnionego terminala (SSH lub lokalnego); możesz użyć go w kolejnych krokach. Kontynuuj dotychczasowe zadanie.".into()).await {
                    let _ = state.log("warn", "ssh", "terminal_share_notify", "error", Some(conv), serde_json::json!({"error":error}), "Terminal udostępniony; nie dostarczono korekty bieżącej tury");
                }
            }
        }
    }
    result
}

#[cfg(test)]
#[path="ssh_process_watch_tests.rs"]
mod process_watch_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn sharing_during_active_turn_updates_access_and_notifies_the_running_task() {
        #[derive(Debug, Clone)] struct Killer;
        impl ChildKiller for Killer {
            fn kill(&mut self)->std::io::Result<()> {Ok(())}
            fn clone_killer(&self)->Box<dyn ChildKiller+Send+Sync> {Box::new(self.clone())}
        }
        let dir=tempfile::tempdir().unwrap();let state=Arc::new(AppState::open(&dir.path().join("share.sqlite3")).unwrap());
        let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
        let cancel=Arc::new(AtomicBool::new(false));
        let task=crate::task_runtime::begin_foreground(&state,&conv,cancel.clone()).unwrap();
        *state.active.lock().unwrap()=Some(crate::store::Active{conversation_id:conv.clone(),cancel});
        let (input,_rx)=mpsc::sync_channel(64);
        state.ssh_terminal.0.lock().unwrap().insert("source".into(),Session{id:"source".into(),conversation:conv.clone(),input,
            process:Box::new(Killer),authenticated:true,grant:None,capture:None,kind:SessionKind::ssh("fixture"),manual_only:false,screen:ScreenLog::default()});
        share_terminal(state.clone(),"source".into(),Some(conv.clone())).await.unwrap();
        assert!(state.ssh_terminal.grant(&conv).is_some());
        assert!(crate::task_runtime::has_steering(&state,&task).unwrap());
        assert!(state.active.lock().unwrap().is_some());
        assert!(share_terminal(state.clone(),"source".into(),None).await.unwrap_err().contains("SSH_TAKEOVER_CONFIRM"));
        assert!(state.ssh_terminal.grant(&conv).is_some());
        share_terminal_confirmed(state.clone(),"source".into(),None,true).await.unwrap();
        assert!(state.ssh_terminal.grant(&conv).is_none());
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_command_uses_system_client_clean_environment_and_hidden_password() {
        if ssh_client().is_err() { return; } // brak openssh-client na maszynie testowej
        let secret = "fixture-only password";
        let (command, pin) = ssh_command("fixture@host.example", true, Some(2222), None, "nonce", Some(secret), "").unwrap();
        let argv = format!("{:?}", command.get_argv());
        assert!(argv.contains("ssh") && argv.contains("2222") && argv.contains("fixture@host.example"), "{argv}");
        assert!(!argv.contains(secret));
        assert!(command.get_env("DISPLAY").is_none());
        assert_eq!(command.get_env("SSH_ASKPASS_REQUIRE").and_then(|v| v.to_str()), Some("force"));
        assert!(pin.is_some(), "askpass potrzebuje jednorazowego katalogu");
    }

    #[cfg(not(windows))]
    #[test]
    fn host_key_policy_is_accept_new_unless_key_is_pinned() {
        if ssh_client().is_err() { return; }
        let (command, _) = ssh_command("fixture@host.example", false, None, None, "nonce", None, "").unwrap();
        let argv = format!("{:?}", command.get_argv());
        assert!(argv.contains("StrictHostKeyChecking=accept-new") && !argv.contains("StrictHostKeyChecking=yes"), "{argv}");
        let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFixtureFixtureFixtureFixtureFixtureFixture";
        let (command, pin) = ssh_command("fixture@host.example", false, None, Some(key), "nonce", None, "").unwrap();
        let argv = format!("{:?}", command.get_argv());
        assert!(argv.contains("StrictHostKeyChecking=yes") && !argv.contains("accept-new") && argv.contains("HostKeyAlias=cpt-verified"), "{argv}");
        assert!(pin.is_some());
    }

    #[test]
    fn ssh_output_is_cleaned_and_failures_are_explained() {
        let raw = b"\x1b[1;31mNo ED25519 host key is known for 10.0.0.1 and you have requested strict checking.\r\nHost key verification failed.\r\n\x07";
        let cleaned = clean_ssh_output(raw, 1500);
        assert_eq!(cleaned, "No ED25519 host key is known for 10.0.0.1 and you have requested strict checking.\nHost key verification failed.");
        assert!(ssh_failure_reason(&cleaned, "10.0.0.1").contains("Weryfikacja klucza hosta"));
        assert!(ssh_failure_reason("@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@", "h").contains("ssh-keygen -R h"));
        assert!(ssh_failure_reason("alice@h: Permission denied (publickey,password).", "h").contains("Odmowa dostępu"));
        assert!(clean_ssh_output("x".repeat(3000).as_bytes(), 100).chars().count() <= 101);
    }

    #[test]
    fn session_log_records_host_key_login_and_failure_without_session_content() {
        let path = std::env::temp_dir().join(format!("cpt-ssh-log-{}.sqlite3", new_id()));
        let state = Arc::new(AppState::open(&path).unwrap());
        let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
        let log = |session: &str| SessionLog { state: state.clone(), category: "ssh", conversation: conv.clone(), session: session.into(), host: "u@10.0.0.1".into(),
            started: Instant::now(), inner: Mutex::new(SessionLogState::default()) };
        let ok = log("ok");
        ok.event(&TerminalEvent::Output { bytes: b"Warning: Permanently added '10.0.0.1' (ED25519) to the list of known hosts.\r\n".to_vec() });
        ok.event(&TerminalEvent::Ready);
        ok.event(&TerminalEvent::Output { bytes: b"sudo password: tajne-haslo\r\n".to_vec() });
        ok.event(&TerminalEvent::Exited { code: Some(0) });
        let bad = log("bad");
        bad.event(&TerminalEvent::Output { bytes: b"Host key verification failed.\r\n".to_vec() });
        bad.event(&TerminalEvent::Exited { code: Some(255) });
        let rows: Vec<(String, String, String, String)> = state.with_db(|db| {
            let mut stmt = db.prepare("SELECT action,status,message,details_json FROM technical_logs WHERE category='ssh' ORDER BY id")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<Vec<_>, _>>();
            rows
        }).unwrap();
        let actions: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(actions, ["host_key_added", "terminal_ready", "terminal_closed", "terminal_failed"]);
        assert!(rows.iter().all(|r| !r.3.contains("tajne-haslo")));
        assert!(rows[3].2.contains("Weryfikacja klucza hosta") && rows[3].3.contains("Host key verification failed"));
        drop(state);
        let _ = std::fs::remove_file(&path);
    }

    /// Terminal lokalny na prawdziwej powłoce w PTY: gotowość, trwały katalog między krokami, kody wyjścia, błędy, tabele PowerShella.
    #[cfg(not(windows))]
    #[tokio::test(flavor = "multi_thread")]
    async fn local_shells_keep_state_and_report_exit_codes() {
        let cases: [(&str, Vec<(&str, &str, i32)>); 2] = [
            ("bash", vec![("cd /tmp && echo start", "start", 0), ("pwd", "/tmp", 0), ("ls /nonexistent-cpt-dir", "nonexistent-cpt-dir", 2), ("echo \"it's\"", "it's", 0)]),
            ("pwsh", vec![("Set-Location /tmp; Write-Output 'start'", "start", 0), ("(Get-Location).Path", "/tmp", 0),
                ("Get-Item /nonexistent-cpt-dir", "nonexistent-cpt-dir", 1), ("bash -c 'exit 3'", "", 3),
                ("Get-Item /tmp | Select-Object Name, Mode", "tmp", 0), ("Write-Output \"it's\"", "it's", 0)]),
        ];
        for (choice, steps) in cases {
            let Ok((program, kind)) = local_shell(choice) else { eprintln!("pominięto {choice}: brak programu"); continue };
            let sessions = TerminalSessions::default();
            let dir = tempfile::tempdir().unwrap();
            let nonce = new_id().replace('-', "");
            let conversation = format!("local-{choice}");
            let (ready_tx, ready_rx) = mpsc::channel();
            // Atrapa emulatora: odpowiada na zapytanie o pozycję kursora (ESC[6n) tak jak xterm.js w GUI.
            let terminal = sessions.clone();
            let id = choice.to_string();
            sessions.start_kind(choice.into(), conversation.clone(), kind.clone(), local_command(&program, &kind, dir.path(), &nonce), size(160, 40),
                Some(ssh_protocol::marker("READY", &nonce)), None, move |event| {
                    if let TerminalEvent::Output { bytes } = &event { if bytes.windows(4).any(|w| w == b"\x1b[6n") { let _ = terminal.send(&id, Input::Keys("\x1b[1;1R".into())); } }
                    if matches!(event, TerminalEvent::Ready) { let _ = ready_tx.send(()); }
                }).unwrap();
            ready_rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| panic!("{choice}: powłoka nie zgłosiła gotowości"));
            sessions.share(choice, Some(conversation.clone())).unwrap();
            assert_eq!(sessions.shared_kind(&conversation).unwrap().key, choice);
            let token = sessions.grant(&conversation).unwrap();
            for (command, expected, code) in steps {
                let output = sessions.run(&conversation, &token, command, 30, Arc::new(AtomicBool::new(false))).await.unwrap();
                assert_eq!(output.exit_code, Some(code), "{choice}: {command} → {output:?}");
                assert!(output.stdout.contains(expected), "{choice}: {command} → {:?}", output.stdout);
                assert!(!output.stdout.contains("CPT_"), "{choice}: znaczniki w wyniku: {:?}", output.stdout);
            }
            sessions.close(None).unwrap();
        }
    }

    /// Skrypt wieloliniowy i dłuższy niż 1800 bajtów trafia do sesji jako plik: heredoc, pętle, tabulatory, polskie znaki, kod wyjścia skryptu,
    /// brak wpływu na katalog sesji i brak śmieci po wykonaniu.
    #[cfg(not(windows))]
    #[tokio::test(flavor = "multi_thread")]
    async fn multiline_and_long_scripts_run_as_a_file_without_touching_the_session() {
        let long: String = (0..400).map(|i| format!("echo \"wiersz-{i:04}-xxxxxxxxxxxxxxxxxxxx\" > /dev/null\n")).collect::<String>() + "echo KONIEC_DLUGIEGO\n";
        assert!(long.len() > 1800 && !ssh_protocol::is_single_line(&long));
        let cases: [(&str, String, i32, Vec<&str>); 2] = [
            ("bash", "cd /\nVAR=\"zażółć gęślą\"\ncat <<'EOF'\nheredoc $VAR\nEOF\nfor i in 1 2 3; do\n\techo \"linia $i\"\ndone\necho \"$VAR\"\nexit 3\n".into(), 3, vec!["heredoc $VAR", "linia 3", "zażółć gęślą"]),
            ("pwsh", "$a = \"zażółć gęślą\"\nSet-Location /\nWrite-Output 'linia1'\nforeach ($i in 1..3) {\n    Write-Output \"i=$i\"\n}\nWrite-Output $a\nexit 4\n".into(), 4, vec!["linia1", "i=3", "zażółć gęślą"]),
        ];
        for (choice, script, code, expected) in cases {
            let Ok((program, kind)) = local_shell(choice) else { eprintln!("pominięto {choice}: brak programu"); continue };
            let sessions = TerminalSessions::default();
            let dir = tempfile::tempdir().unwrap();
            let nonce = new_id().replace('-', "");
            let conversation = format!("script-{choice}");
            let (ready_tx, ready_rx) = mpsc::channel();
            let terminal = sessions.clone();
            let id = choice.to_string();
            sessions.start_kind(choice.into(), conversation.clone(), kind.clone(), local_command(&program, &kind, dir.path(), &nonce), size(160, 40),
                Some(ssh_protocol::marker("READY", &nonce)), None, move |event| {
                    if let TerminalEvent::Output { bytes } = &event { if bytes.windows(4).any(|w| w == b"\x1b[6n") { let _ = terminal.send(&id, Input::Keys("\x1b[1;1R".into())); } }
                    if matches!(event, TerminalEvent::Ready) { let _ = ready_tx.send(()); }
                }).unwrap();
            ready_rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| panic!("{choice}: powłoka nie zgłosiła gotowości"));
            sessions.share(choice, Some(conversation.clone())).unwrap();
            let token = sessions.grant(&conversation).unwrap();
            let run = |command: String| { let sessions = sessions.clone(); let conversation = conversation.clone(); let token = token.clone();
                async move { sessions.run(&conversation, &token, &command, 60, Arc::new(AtomicBool::new(false))).await.unwrap() } };
            let output = run(script).await;
            assert_eq!(output.exit_code, Some(code), "{choice}: {output:?}");
            for text in expected { assert!(output.stdout.contains(text), "{choice}: brak {text:?} w {:?}", output.stdout); }
            assert!(!output.stdout.contains("CPT_") && !output.stdout.contains(".quaestor-"), "{choice}: śmieci w wyniku: {:?}", output.stdout);
            // Długi skrypt (wiele kawałków) kończy się sukcesem i pokazuje ostatnią linię.
            let long_script = if choice == "pwsh" { long.replace("echo \"", "Write-Output \"").replace(" > /dev/null", " | Out-Null").replace("echo KONIEC", "Write-Output KONIEC") } else { long.clone() };
            let output = run(long_script).await;
            assert_eq!(output.exit_code, Some(0), "{choice}: {output:?}");
            assert!(output.stdout.contains("KONIEC_DLUGIEGO"), "{choice}: {:?}", output.stdout);
            // Skrypt działał w podprocesie: katalog sesji się nie zmienił (`cd /` w skrypcie), a pliki tymczasowe zniknęły.
            let cwd = run(if choice == "pwsh" { "(Get-Location).Path".to_string() } else { "pwd".to_string() }).await;
            let dir_name = dir.path().file_name().unwrap().to_string_lossy().to_string();
            assert!(cwd.stdout.contains(&dir_name), "{choice}: katalog sesji zmieniony: {:?}", cwd.stdout);
            let left = run(if choice == "pwsh" { "(Get-ChildItem ([IO.Path]::GetTempPath()) -Force -Filter '.quaestor-*' | Measure-Object).Count".to_string() } else { "ls -A /tmp | grep -c '^.quaestor-' || true".to_string() }).await;
            assert!(left.stdout.trim().ends_with('0'), "{choice}: zostały pliki tymczasowe: {:?}", left.stdout);
            sessions.close(None).unwrap();
        }
    }

    /// Model widzi tekst z udostępnionej sesji: ostatnie linie z chwili udostępnienia (nie starsze), wynik polecenia bez śmieci ramki i logi, które pojawiły się
    /// później poza ramką (zadanie w tle, jak `tail -f`). Po odebraniu udostępnienia i dla innej rozmowy ekran jest niedostępny.
    #[cfg(not(windows))]
    #[tokio::test(flavor = "multi_thread")]
    async fn shared_terminal_text_is_visible_to_the_model_without_internal_lines() {
        let Ok((program, kind)) = local_shell("bash") else { eprintln!("pominięto: brak bash"); return };
        let sessions = TerminalSessions::default();
        let dir = tempfile::tempdir().unwrap();
        let nonce = new_id().replace('-', "");
        let conversation = "screen-A".to_string();
        let (ready_tx, ready_rx) = mpsc::channel();
        sessions.start_kind("bash".into(), conversation.clone(), kind.clone(), local_command(&program, &kind, dir.path(), &nonce), size(160, 40),
            Some(ssh_protocol::marker("READY", &nonce)), None, move |event| { if matches!(event, TerminalEvent::Ready) { let _ = ready_tx.send(()); } }).unwrap();
        ready_rx.recv_timeout(Duration::from_secs(30)).expect("powłoka nie zgłosiła gotowości");
        // Użytkownik pracuje w terminalu przed udostępnieniem: starsza zawartość nie może dotrzeć do modelu.
        assert!(sessions.screen(&conversation, 120, 12_000).is_none(), "bez udostępnienia ekran jest niedostępny");
        sessions.send("bash", Input::Keys("echo STARE_PRYWATNE; seq 1 80\r".into())).unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        sessions.share("bash", Some(conversation.clone())).unwrap();
        let token = sessions.grant(&conversation).unwrap();
        let shown = sessions.screen(&conversation, 120, 12_000).expect("ostatnie linie z chwili udostępnienia");
        let lines: Vec<&str> = shown.lines().collect();
        assert!(lines.contains(&"80") && lines.contains(&"40"), "widać ostatnie linie: {shown}");
        assert!(!lines.contains(&"10") && !shown.contains("STARE_PRYWATNE"), "linie starsze niż ok. 50 nie są dostępne: {shown}");
        // Wynik polecenia agenta jest na ekranie, ale bez linii technicznych ramki.
        sessions.run(&conversation, &token, "echo W_TRAKCIE_1", 30, Arc::new(AtomicBool::new(false))).await.unwrap();
        let shown = sessions.screen(&conversation, 120, 12_000).unwrap();
        assert!(!shown.contains("W_TRAKCIE_1") && shown.contains("wynik polecenia agenta pominięty") && !shown.contains("CPT_") && !shown.contains("eval "),
            "wynik zakończonego polecenia agenta jest w historii, więc ekran go nie powtarza: {shown}");
        // Log, który pojawia się później poza ramką agenta (zadanie w tle).
        sessions.run(&conversation, &token, "(sleep 1; echo LOG_PO_CZASIE_42) &", 30, Arc::new(AtomicBool::new(false))).await.unwrap();
        tokio::time::sleep(Duration::from_millis(2200)).await;
        let shown = sessions.screen(&conversation, 120, 12_000).unwrap();
        assert!(shown.contains("LOG_PO_CZASIE_42"), "log z zadania w tle: {shown}");
        // Limit linii obcina z przodu i mówi o tym.
        let short = sessions.screen(&conversation, 2, 12_000).unwrap();
        assert!(short.starts_with("[… wcześniejsze linie pominięto]") && short.lines().count() == 3, "{short}");
        assert!(sessions.screen("inna-rozmowa", 120, 12_000).is_none());
        // Odebranie udostępnienia zamyka dostęp.
        sessions.share("bash", None).unwrap();
        assert!(sessions.screen(&conversation, 120, 12_000).is_none());
        sessions.close(None).unwrap();
    }

    #[test]
    fn finished_agent_blocks_are_elided_but_running_ones_and_other_output_stay() {
        let nonce = "0a1b2c";
        let begin = format!("\r\nCPT_BEGIN_{nonce}\r\n");
        let end = |code: i32| format!("\r\nCPT_END_{nonce}:{code}\r\n");
        let echo = "$ command printf '\\n%s%s\\n' 'CPT_BEGIN_' 'abc'; eval 'ls'\r\n";
        // Zakończony niepusty blok: znika, zostaje jedna linia informacyjna; log użytkownika przed i po zostaje.
        let raw = format!("log przed\r\n{echo}{begin}wynik polecenia agenta\r\ndruga linia\r\n{}log po\r\n", end(0));
        let text = String::from_utf8(elide_agent_blocks(raw.as_bytes())).unwrap();
        assert!(text.contains("log przed") && text.contains("log po") && text.contains("wynik polecenia agenta pominięty") && !text.contains("druga linia"), "{text}");
        // Pusty blok (np. sonda `:`) nie zostawia nawet linii informacyjnej.
        let empty = format!("a\r\n{begin}{}b\r\n", end(0));
        let text = String::from_utf8(elide_agent_blocks(empty.as_bytes())).unwrap();
        assert!(!text.contains("pominięty") && text.contains("a\r\n") && text.contains("b\r\n"), "{text:?}");
        // Trwające polecenie (bez znacznika końca): wyjście zostaje widoczne (żywe logi).
        let running = format!("{begin}linia logu 1\r\nlinia logu 2\r\n");
        let text = String::from_utf8(elide_agent_blocks(running.as_bytes())).unwrap();
        assert!(text.contains("linia logu 1") && text.contains("linia logu 2"), "{text}");
        // Kilka bloków pod rząd i echo ramki z apostrofem po nazwie znacznika nie jest znacznikiem.
        let many = format!("{begin}x\r\n{}{begin}y\r\n{}koniec\r\n", end(0), end(1));
        let text = String::from_utf8(elide_agent_blocks(many.as_bytes())).unwrap();
        assert_eq!(text.matches("pominięty").count(), 2);
        assert!(text.contains("koniec") && !text.contains("\r\nx\r\n"), "{text:?}");
        assert!(find_marker(b"'CPT_BEGIN_' 'abc'", 0, b"CPT_BEGIN_").is_none());
    }

    #[test]
    fn screen_log_keeps_the_last_lines_trims_old_bytes_and_hides_after_close() {
        let mut log = ScreenLog::default();
        log.feed(b"stare\r\n");
        assert!(log.text(10, 1000).is_none(), "bez udostępnienia nic");
        for i in 1..=70 { log.feed(format!("{i}\r\n").as_bytes()); }
        log.open();
        let text = log.text(200, 10_000).unwrap();
        assert!(text.lines().next() == Some("20") || text.lines().next() == Some("21"), "ok. 50 ostatnich linii: {text}");
        log.feed(b"nowe\r\n");
        assert!(log.text(200, 10_000).unwrap().ends_with("nowe"));
        log.feed(&vec![b'x'; SCREEN_BYTES + 10]);
        log.feed(b"\r\nkoniec\r\n");
        assert!(log.bytes.len() <= SCREEN_BYTES + 12 && log.text(5, 100).unwrap().ends_with("koniec"));
        assert!(log.text(5, 100).unwrap().chars().count() <= 100 + "[… wcześniejsze linie pominięto]\n".chars().count());
        log.close();
        assert!(log.text(5, 100).is_none());
    }

    #[test]
    fn only_terminal_reports_pass_while_shared() {
        assert!(is_terminal_report("\x1b[12;40R") && is_terminal_report("\x1b[?1;2c") && is_terminal_report("\x1b[c"));
        for typed in ["ls\r", "\x1b[A", "\x1b[;R", "\x1b[1;xR", "\x1b[12R\rrm -rf /", "R"] { assert!(!is_terminal_report(typed), "{typed:?}"); }
    }

    #[test]
    fn target_is_a_single_ssh_destination() {
        for target in ["linux-dev", "alice@host.example", "2001:db8::1"] {
            assert!(valid_target(target), "{target}");
        }
        for target in ["", "-V", "alice@", "a@b@c", "host -p 22", "host;whoami"] {
            assert!(!valid_target(target), "{target}");
        }
    }

    #[test]
    fn conversations_keep_independent_live_terminals_and_grants() {
        let sessions = TerminalSessions::default();
        struct Cleanup(TerminalSessions);
        impl Drop for Cleanup { fn drop(&mut self) { let _ = self.0.close(None); } }
        let _cleanup = Cleanup(sessions.clone());
        #[cfg(windows)]
        fn command(marker: &str) -> CommandBuilder {
            let mut command = CommandBuilder::new(PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32/WindowsPowerShell/v1.0/powershell.exe"));
            command.args(["-NoLogo", "-NoProfile", "-Command",
                &format!("$v = Read-Host 'INPUT_{marker}'; Write-Host ('VALUE_{marker}=' + $v); Start-Sleep -Seconds 30")]);
            command
        }
        #[cfg(not(windows))]
        fn command(marker: &str) -> CommandBuilder {
            let mut command = CommandBuilder::new("/bin/sh");
            command.args(["-c", &format!("printf 'INPUT_{marker}: '; read v; echo \"VALUE_{marker}=$v\"; sleep 30")]);
            command
        }
        fn until(sessions: &TerminalSessions, id: &str, events: &mpsc::Receiver<TerminalEvent>, marker: &str) -> String {
            let end = Instant::now() + Duration::from_secs(10);
            let mut output = String::new();
            loop {
                match events.recv_timeout(end.saturating_duration_since(Instant::now())).expect("terminal fixture timed out") {
                    TerminalEvent::Output { bytes } => {
                        let text = String::from_utf8_lossy(&bytes);
                        if text.contains("\x1b[6n") { sessions.send(id, Input::Keys("\x1b[1;1R".into())).unwrap(); }
                        output.push_str(&text);
                        if output.contains(marker) { return output; }
                    }
                    TerminalEvent::Exited { .. } => panic!("Terminal exited before {marker}: {output}"),
                    TerminalEvent::Ready => {}
                }
            }
        }
        let (a_tx, a) = mpsc::channel();
        let (b_tx, b) = mpsc::channel();
        sessions.start("A".into(), "chat-A".into(), command("A"), size(100, 30), Some("INPUT_A".into()), None,
            move |event| { let _ = a_tx.send(event); }).unwrap();
        sessions.start("B".into(), "chat-B".into(), command("B"), size(100, 30), Some("INPUT_B".into()), None,
            move |event| { let _ = b_tx.send(event); }).unwrap();
        until(&sessions, "A", &a, "INPUT_A");
        until(&sessions, "B", &b, "INPUT_B");
        assert!(sessions.start("duplicate".into(), "chat-A".into(), command("A"), size(100, 30), None, None, |_| {}).is_err());
        assert!(sessions.share("A", Some("chat-B".into())).is_err());
        sessions.share("A", Some("chat-A".into())).unwrap();
        sessions.share("B", Some("chat-B".into())).unwrap();
        let grant_b = sessions.grant("chat-B").unwrap();
        let grant_a = sessions.grant("chat-A").unwrap();
        let (manual_tx, manual_events) = mpsc::channel();
        sessions.start_kind_mode("MANUAL".into(), "chat-A".into(), SessionKind::ssh("host-A"), command("MANUAL"),
            size(100,30), Some("INPUT_MANUAL".into()), None, true, move |event| { let _=manual_tx.send(event); }).unwrap();
        until(&sessions,"MANUAL",&manual_events,"INPUT_MANUAL");
        assert!(sessions.share("MANUAL",Some("chat-A".into())).is_err());
        sessions.send("MANUAL",Input::Keys("manual-value\r".into())).unwrap();
        until(&sessions,"MANUAL",&manual_events,"VALUE_MANUAL=manual-value");
        assert_eq!(sessions.grant("chat-A").unwrap(),grant_a);
        sessions.close(Some("MANUAL")).unwrap();
        assert_eq!(sessions.grant("chat-A").unwrap(),grant_a);
        assert_ne!(sessions.grant("chat-A").unwrap(), grant_b);
        assert!(sessions.grant("other-chat").is_none());
        assert!(sessions.send("B", Input::Keys("blocked".into())).is_err());
        sessions.share("A", None).unwrap();
        sessions.send("A", Input::Keys("ALPHA\r".into())).unwrap();
        assert!(!until(&sessions, "A", &a, "VALUE_A=ALPHA").contains("BETA"));
        sessions.close_conversation("chat-A").unwrap();
        assert_eq!(sessions.grant("chat-B"), Some(grant_b));
        sessions.share("B", None).unwrap();
        sessions.send("B", Input::Keys("BETA\r".into())).unwrap();
        assert!(!until(&sessions, "B", &b, "VALUE_B=BETA").contains("ALPHA"));
    }

    #[tokio::test]
    async fn timeout_and_foreign_tokens_do_not_revoke_another_conversation() {
        #[derive(Debug, Clone)] struct Killer;
        impl ChildKiller for Killer {
            fn kill(&mut self) -> std::io::Result<()> { Ok(()) }
            fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> { Box::new(self.clone()) }
        }
        let sessions = TerminalSessions::default();
        let (a_tx, a) = mpsc::sync_channel(64);
        let (b_tx, b) = mpsc::sync_channel(64);
        for (id, conversation, input, token) in [("A", "chat-A", a_tx, "token-A"), ("B", "chat-B", b_tx, "token-B")] {
            sessions.0.lock().unwrap().insert(id.into(), Session { id:id.into(), conversation:conversation.into(), input,
                process:Box::new(Killer), authenticated:true, grant:Some(Grant { conversation:conversation.into(), token:token.into() }), capture:None, kind:SessionKind::ssh("test"), manual_only:false, screen:ScreenLog::default() });
        }
        assert!(sessions.run_step("chat-B", "token-A", ":", 0, Arc::new(AtomicBool::new(false)), false).await.is_err());
        assert!(a.try_recv().is_err() && b.try_recv().is_err());
        let result = sessions.run_step("chat-A", "token-A", ":", 0, Arc::new(AtomicBool::new(false)), false).await.unwrap();
        assert_eq!(result.status, "timeout");
        assert!(sessions.grant("chat-A").is_none());
        assert_eq!(sessions.grant("chat-B").as_deref(), Some("token-B"));
        assert!(b.try_recv().is_err());
        assert!(a.try_recv().is_ok());
    }

    #[test]
    fn terminal_accepts_editing_and_enter_for_a_hidden_input() {
        let sessions = TerminalSessions::default();
        #[cfg(windows)]
        let command = {
            let mut command = CommandBuilder::new(
                PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                    .join("System32/WindowsPowerShell/v1.0/powershell.exe"),
            );
            command.args(["-NoLogo", "-NoProfile", "-Command",
                "$value = Read-Host 'ENTER_TEST_INPUT' -AsSecureString; Write-Host ('ACCEPTED_LENGTH=' + $value.Length)"]);
            command
        };
        // Unix: ukryte wejście jak przy haśle SSH; Backspace (0x7f) obsługuje dyscyplina linii PTY.
        #[cfg(not(windows))]
        let command = {
            let mut command = CommandBuilder::new("/bin/sh");
            command.args(["-c", "stty -echo; printf 'ENTER_TEST_INPUT: '; read value; stty echo; echo \"ACCEPTED_LENGTH=${#value}\""]);
            command
        };
        let (sender, events) = mpsc::channel();
        let id = "keyboard-test";
        sessions.start(id.into(), "keyboard-chat".into(), command, size(100, 30), None, None, move |event| { let _ = sender.send(event); }).unwrap();

        let result = (|| -> Result<String, String> {
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut bytes = Vec::new();
            let mut submitted = false;
            let mut reported_cursor = false;
            loop {
                match events.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|_| format!("Terminal timeout (submitted={submitted}): {:?}", String::from_utf8_lossy(&bytes)))? {
                    TerminalEvent::Output { bytes: chunk } => bytes.extend(chunk),
                    TerminalEvent::Ready => {}
                    TerminalEvent::Exited { code } => {
                        if code != Some(0) { return Err(format!("Unexpected terminal exit code: {code:?}")); }
                        return Ok(String::from_utf8_lossy(&bytes).into_owned());
                    }
                }
                let output = String::from_utf8_lossy(&bytes);
                if !reported_cursor && output.contains("\x1b[6n") {
                    sessions.send(id, Input::Keys("\x1b[1;1R".into()))?;
                    reported_cursor = true;
                }
                if !submitted && output.contains("ENTER_TEST_INPUT") {
                    sessions.send(id, Input::Keys("synthetic-abX\u{7f}c\r".into()))?;
                    submitted = true;
                }
            }
        })();
        let _ = sessions.close(Some(id));
        let output = result.unwrap();
        assert!(output.contains("ACCEPTED_LENGTH=13"), "{output:?}");
        assert!(!output.contains("synthetic-ab"));
    }
}
