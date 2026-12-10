//! Lokalny PowerShell: Windows PowerShell/pwsh na Windows, pwsh 7 na Linuksie. The working directory is not a sandbox.

use serde::Serialize;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

#[derive(Debug, Serialize)]
pub struct RunOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub status: String,
    pub duration_ms: u64,
}

pub type LiveOutput = Arc<dyn Fn(&str, &str) + Send + Sync>;
/// Surowy licznik odebranych bajtów (stdout+stderr), niezależny od podglądu, który jest ucinany do 32 KB i emitowany po końcu linii.
pub type ByteCounter = Arc<std::sync::atomic::AtomicU64>;

/// Stały bootstrap czyta kod użytkownika (UTF-8) ze stdin. Kod nigdy nie trafia do argumentów.
const BOOTSTRAP: &str = "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=New-Object System.Text.UTF8Encoding($false); $OutputEncoding=[Console]::OutputEncoding; $reader=New-Object System.IO.StreamReader([Console]::OpenStandardInput(),[Text.Encoding]::UTF8); $source=$reader.ReadToEnd(); try { & ([scriptblock]::Create($source)); if (-not $?) { exit 1 } } catch { [Console]::Error.WriteLine($_.FullyQualifiedErrorId); [Console]::Error.WriteLine($_.ToString()); exit 1 }";
/// Linux, bash: kod przychodzi przez stdin, a `exec </dev/null` odcina go od poleceń skryptu (inaczej zjadłyby resztę kodu).
#[cfg(unix)]
const BASH_BOOTSTRAP: &str = "set -o pipefail; __cpt_source=$(cat); exec </dev/null; eval \"$__cpt_source\"";

/// Interpreter agenta lokalnego: na Linuksie „auto” i „bash” = /bin/bash, „pwsh” = PowerShell 7. Na Windows zawsze PowerShell.
pub fn uses_bash(shell: &str) -> bool {
    cfg!(unix) && matches!(shell.to_lowercase().as_str(), "" | "auto" | "bash")
}

/// Dozwolone wartości ustawienia `shell` na tej platformie (walidacja w core.rs i config.rs).
pub fn valid_shell(shell: &str) -> bool {
    if cfg!(windows) { ["auto", "pwsh", "powershell"].contains(&shell) } else { ["auto", "bash", "pwsh", "powershell"].contains(&shell) }
}

/// Nazwa kroku lokalnego w interfejsie i komunikatach.
pub fn step_label(shell: &str) -> &'static str { if uses_bash(shell) { "polecenie bash" } else { "PowerShell" } }

/// Dopisek do instrukcji modelu: system i język pola `script` w propozycji `powershell` (nazwa rodzaju akcji zostaje dla zgodności kontraktu).
pub fn agent_note(shell: &str) -> &'static str {
    if uses_bash(shell) {
        "SYSTEM: komputer użytkownika działa pod Linuksem, a interpreterem kroków lokalnych jest bash. Propozycja o rodzaju powershell to krok lokalnej powłoki: w polu script podaj skrypt bash (nie PowerShell). Aplikacja uruchomi go jako /bin/bash z set -o pipefail w folderze roboczym, bez terminala i bez stdin. Używaj poleceń nieinteraktywnych (np. apt-get -y, bez sudo z pytaniem o hasło). Do SSH używaj ssh zamiast ssh.exe; kod wyjścia ostatniego polecenia jest kodem skryptu, więc exit $LASTEXITCODE nie jest potrzebne."
    } else if cfg!(unix) {
        "SYSTEM: komputer użytkownika działa pod Linuksem, a interpreterem kroków lokalnych jest PowerShell 7 (pwsh). Ścieżki są w stylu Linuksa, a do SSH używaj ssh zamiast ssh.exe."
    } else { "" }
}

#[cfg(all(test, windows))]
async fn run(script: &str, cwd: &str, shell: &str, timeout_secs: u64,
    cancel: Arc<AtomicBool>) -> Result<RunOutput, String> {
    run_with_output(script, cwd, shell, timeout_secs, cancel, None).await
}

pub async fn run_with_output(script: &str, cwd: &str, shell: &str, timeout_secs: u64,
    cancel: Arc<AtomicBool>, output: Option<LiveOutput>) -> Result<RunOutput, String> {
    run_limited(script,cwd,shell,timeout_secs.clamp(1,300),cancel,output,None).await
}

pub async fn run_watched(script:&str,cwd:&str,shell:&str,timeout_secs:u64,cancel:Arc<AtomicBool>,output:Option<LiveOutput>,bytes:ByteCounter)->Result<RunOutput,String> {
    run_limited(script,cwd,shell,timeout_secs.clamp(1,crate::process_watch::MAX_SECONDS),cancel,output,Some(bytes)).await
}

async fn run_limited(script:&str,cwd:&str,shell:&str,timeout_secs:u64,cancel:Arc<AtomicBool>,output:Option<LiveOutput>,bytes:Option<ByteCounter>)->Result<RunOutput,String> {
    if script.trim().is_empty() || script.len() > 800_000 {
        return Err("Polecenie jest puste lub zbyt duże.".into());
    }
    let (script, cwd, shell) = (script.to_owned(), cwd.to_owned(), shell.to_owned());
    let mut result=tokio::task::spawn_blocking(move || run_blocking(&script, &cwd, &shell,
        timeout_secs, cancel, output, bytes)).await
        .map_err(|_| "Zadanie PowerShell zostało nieoczekiwanie przerwane.".to_string())??;
    if result.status=="error" {
        if let Some(hint)=failure_hint(&result.stderr) {result.stderr=format!("{hint}\n{}",result.stderr);}
    }
    Ok(result)
}

fn failure_hint(stderr:&str)->Option<&'static str> {
    if stderr.contains("ParseException") || stderr.contains("ParserError") || stderr.contains("Variable reference is not valid") {
        Some("[TOOL_SYNTAX] Skrypt PowerShell ma błąd składni. Nie uruchomiono jego treści. Przy zmiennej przed dwukropkiem użyj np. ${t}: zamiast $t:. Poprawiony skrypt wymaga nowego zatwierdzenia.")
    } else if stderr.contains("CommandNotFoundException") || stderr.contains("System.Data.SQLite") {
        Some("[TOOL_UNAVAILABLE] Brakuje polecenia lub biblioteki wymaganej przez ten skrypt. Logi aplikacji odczytaj wbudowaną diagnostyką SQLite.")
    } else if stderr.contains("UnauthorizedAccessException") || stderr.contains("PermissionDenied") {
        Some("[ACCESS_DENIED] Brak dostępu do części danych. Sprawdź zakres i uprawnienia; dostępne wyniki pozostają w karcie.")
    } else if stderr.contains("syntax error near") || stderr.contains("syntax error:") || stderr.contains("unexpected end of file") {
        Some("[TOOL_SYNTAX] Skrypt bash ma błąd składni. Poprawiony skrypt wymaga nowego zatwierdzenia.")
    } else if stderr.contains("command not found") || stderr.contains("No such file or directory") && stderr.contains("bash:") {
        Some("[TOOL_UNAVAILABLE] Brakuje polecenia wymaganego przez skrypt (bash: command not found). Sprawdź, czy narzędzie jest zainstalowane.")
    } else if stderr.contains("Permission denied") {
        Some("[ACCESS_DENIED] Brak uprawnień (Permission denied). Sprawdź zakres i uprawnienia; dostępne wyniki pozostają w karcie.")
    } else {None}
}

fn drain(mut file: impl std::io::Read, stream: &str, output: Option<LiveOutput>, counter: Option<ByteCounter>) -> Result<String, String> {
    const PREVIEW_CAP: usize = 32 * 1024;
    const CAP: usize = 1_048_576;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    let mut truncated = false;
    let mut preview_end = 0;
    loop {
        let n = file.read(&mut buffer).map_err(|_| "Błąd odczytu wyjścia PowerShell.".to_string())?;
        if n == 0 { break; }
        if let Some(counter) = &counter { counter.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed); }
        let keep = n.min(CAP.saturating_sub(bytes.len()));
        let preview_grew = bytes.len() < PREVIEW_CAP;
        bytes.extend_from_slice(&buffer[..keep]);
        if let Some(emit) = output.as_ref().filter(|_| preview_grew) {
            let bounded = &bytes[..bytes.len().min(PREVIEW_CAP)];
            let end = bounded.iter().rposition(|byte| *byte == b'\n').map_or(0, |index| index + 1);
            let limit_reached = bytes.len() >= PREVIEW_CAP;
            if end > preview_end || limit_reached {
                let mut preview = String::from_utf8_lossy(&bounded[..end]).into_owned();
                if limit_reached {
                    preview.push_str("[Limit podglądu na żywo. Pełniejszy wynik po zakończeniu.]");
                }
                emit(stream, &preview);
                preview_end = end;
            }
        }
        truncated |= keep < n;
    }
    let mut value = String::from_utf8_lossy(&bytes).into_owned();
    if truncated { value.push_str("\n[Wyjście obcięte po 1 MB; pozostałe dane pominięto.]"); }
    Ok(value)
}


/// Linux: PowerShell 7 (`pwsh`) w osobnej grupie procesów z czystym środowiskiem.
/// Timeout i anulowanie zabijają całą grupę (odpowiednik Job Object z Windows).
#[cfg(unix)]
fn run_blocking(script: &str, cwd: &str, shell: &str, timeout_secs: u64,
    cancel: Arc<AtomicBool>, output: Option<LiveOutput>, bytes: Option<ByteCounter>) -> Result<RunOutput, String> {
    use std::{io::Write, os::unix::process::{CommandExt, ExitStatusExt}, path::{Path, PathBuf},
        process::{Command, Stdio}, thread, time::{Duration, Instant}};
    let started = Instant::now();
    if cancel.load(Ordering::SeqCst) {
        return Ok(RunOutput { stdout: String::new(), stderr: String::new(), exit_code: None,
            status: "cancelled".into(), duration_ms: 0 });
    }
    let cwd = Path::new(cwd).canonicalize().map_err(|_| "Folder roboczy nie istnieje lub jest niedostępny.".to_string())?;
    if !cwd.is_dir() { return Err("Katalog roboczy musi być folderem.".into()); }
    let bash = uses_bash(shell);
    if !bash && !["pwsh", "pwsh.exe", "7", "powershell", "powershell.exe", "5.1"].contains(&shell.to_lowercase().as_str()) {
        return Err("Nieobsługiwany interpreter. Na Linuksie wybierz bash albo PowerShell 7.".into());
    }
    // Stałe lokalizacje zamiast PATH: bash z systemu; pwsh z pakietu Microsoft (deb/rpm), snapa albo instalacji ręcznej.
    let interpreter = if bash {
        Some(PathBuf::from("/bin/bash")).filter(|p| p.is_file())
            .ok_or("[TOOL_UNAVAILABLE] Brak /bin/bash. Zainstaluj pakiet bash albo wybierz PowerShell 7 w Ustawieniach → Praca lokalna.")?
    } else {
        ["/usr/bin/pwsh", "/opt/microsoft/powershell/7/pwsh", "/snap/bin/pwsh", "/usr/local/bin/pwsh"]
            .iter().map(PathBuf::from).find(|p| p.is_file())
            .ok_or("[TOOL_UNAVAILABLE] PowerShell 7 (pwsh) nie jest zainstalowany. Zainstaluj go (sudo snap install powershell --classic) albo wybierz bash w Ustawieniach → Praca lokalna.")?
    };

    let mut command = Command::new(&interpreter);
    if bash { command.args(["--noprofile", "--norc", "-c", BASH_BOOTSTRAP]); }
    else { command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", BOOTSTRAP]); }
    command.current_dir(&cwd).env_clear()
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .process_group(0);
    // Nowe środowisko zamiast dziedziczenia kluczy API i innych sekretów procesu.
    for name in ["HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME",
        "XDG_DATA_HOME", "XDG_CACHE_HOME", "DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "SSH_AUTH_SOCK"] {
        if let Some(value) = std::env::var_os(name) { command.env(name, value); }
    }
    if std::env::var_os("LANG").is_none() { command.env("LANG", "C.UTF-8"); }
    command.env("PATH", format!("/usr/local/bin:/usr/bin:/bin:/snap/bin:{}", interpreter.parent().unwrap().display()))
        .env("POWERSHELL_TELEMETRY_OPTOUT", "1").env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("POWERSHELL_UPDATECHECK", "Off").env("TERM", "dumb");
    let mut child = command.spawn().map_err(|e| format!("Nie można uruchomić interpretera {} ({e}).", interpreter.display()))?;
    let pgid = child.id() as i32;
    let kill_group = || unsafe { libc::kill(-pgid, libc::SIGKILL); };
    let mut stdin = child.stdin.take().ok_or("Brak wejścia PowerShell.")?;
    let stdout_file = child.stdout.take().ok_or("Brak wyjścia PowerShell.")?;
    let stderr_file = child.stderr.take().ok_or("Brak wyjścia błędów PowerShell.")?;
    let source = script.as_bytes().to_vec();
    let input = thread::spawn(move || stdin.write_all(&source));
    let stdout_output = output.clone();
    let stdout_bytes = bytes.clone();
    let out = thread::spawn(move || drain(stdout_file, "stdout", stdout_output, stdout_bytes));
    let err = thread::spawn(move || drain(stderr_file, "stderr", output, bytes));
    let mut terminal_status = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => { kill_group(); terminal_status = Some("error"); break None; }
        }
        if cancel.load(Ordering::SeqCst) { kill_group(); terminal_status = Some("cancelled"); break None; }
        if started.elapsed() >= Duration::from_secs(timeout_secs) { kill_group(); terminal_status = Some("timeout"); break None; }
        thread::sleep(Duration::from_millis(50));
    };
    let status = status.or_else(|| child.wait().ok());
    // Jak zamknięcie Job Object: usuń potomków, którzy przeżyli główną powłokę.
    kill_group();
    let exit_code = if terminal_status.is_none() {
        status.and_then(|s| s.code().or_else(|| s.signal().map(|n| 128 + n)))
    } else { None };
    let input_result = input.join().map_err(|_| "Nie można przesłać polecenia do PowerShell.".to_string())?;
    if input_result.is_err() && terminal_status.is_none() { terminal_status = Some("error"); }
    let stdout = out.join().map_err(|_| "Przerwano odczyt stdout.".to_string())??;
    let stderr = err.join().map_err(|_| "Przerwano odczyt stderr.".to_string())??;
    Ok(RunOutput { stdout, stderr, exit_code,
        status: terminal_status.unwrap_or(if exit_code == Some(0) { "success" } else { "error" }).into(),
        duration_ms: started.elapsed().as_millis() as u64 })
}


#[cfg(windows)]
fn run_blocking(script: &str, cwd: &str, shell: &str, timeout_secs: u64,
    cancel: Arc<AtomicBool>, output: Option<LiveOutput>, bytes: Option<ByteCounter>) -> Result<RunOutput, String> {
    use std::{collections::BTreeMap, ffi::OsStr, fs::File, io::Write,
        mem::{size_of, zeroed}, os::windows::{ffi::OsStrExt, io::FromRawHandle},
        path::{Path, PathBuf}, ptr, thread, time::{Duration, Instant}};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT,
            INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Security::SECURITY_ATTRIBUTES,
        System::{
            JobObjects::{AssignProcessToJobObject, CreateJobObjectW,
                SetInformationJobObject, TerminateJobObject, JobObjectExtendedLimitInformation,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE},
            Pipes::CreatePipe,
            SystemInformation::GetSystemDirectoryW,
            Threading::{CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
                InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
                UpdateProcThreadAttribute, WaitForSingleObject,
                CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
                EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW},
        },
    };

    struct Handle(HANDLE);
    impl Drop for Handle { fn drop(&mut self) { unsafe {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE { CloseHandle(self.0); }
    } } }
    impl Handle {
        fn into_file(mut self) -> File {
            let handle = self.0;
            self.0 = ptr::null_mut();
            unsafe { File::from_raw_handle(handle) }
        }
    }
    fn win_error(action: &str) -> String {
        // OS error codes contain no script, token, environment or output.
        format!("{} (Windows {}).", action, std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    }
    fn wide(s: impl AsRef<OsStr>) -> Vec<u16> { s.as_ref().encode_wide().chain(Some(0)).collect() }
    fn pipe(parent_reads: bool) -> Result<(Handle, Handle), String> {
        let mut sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: ptr::null_mut(), bInheritHandle: 1 };
        let (mut r, mut w) = (ptr::null_mut(), ptr::null_mut());
        if unsafe { CreatePipe(&mut r, &mut w, &mut sa, 0) } == 0 {
            return Err(win_error("Nie można utworzyć kanału procesu"));
        }
        let (r, w) = (Handle(r), Handle(w));
        if unsafe { SetHandleInformation(if parent_reads { r.0 } else { w.0 }, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(win_error("Nie można zabezpieczyć kanału procesu"));
        }
        Ok((r, w))
    }
    let started = Instant::now();
    if cancel.load(Ordering::SeqCst) {
        return Ok(RunOutput { stdout: String::new(), stderr: String::new(), exit_code: None,
            status: "cancelled".into(), duration_ms: 0 });
    }
    let cwd = Path::new(cwd).canonicalize().map_err(|_| "Folder roboczy nie istnieje lub jest niedostępny.".to_string())?;
    if !cwd.is_dir() { return Err("Katalog roboczy musi być folderem.".into()); }

    // Resolve Windows' system directory through Win32, never through PATH.
    let mut system_buffer = vec![0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(system_buffer.as_mut_ptr(), system_buffer.len() as u32) } as usize;
    if n == 0 || n >= system_buffer.len() { return Err(win_error("Nie można ustalić folderu Windows")); }
    let system_dir = PathBuf::from(String::from_utf16_lossy(&system_buffer[..n]));
    let windows_dir = system_dir.parent().ok_or("Nieprawidłowy katalog Windows.")?;
    let legacy = system_dir.join("WindowsPowerShell/v1.0/powershell.exe");
    let program_files = std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:/Program Files"));
    let modern = program_files.join("PowerShell/7/pwsh.exe");
    let interpreter = match shell.to_lowercase().as_str() {
        "" | "auto" => if modern.is_file() { modern.clone() } else { legacy.clone() },
        "pwsh" | "pwsh.exe" | "7" => modern.clone(),
        "powershell" | "powershell.exe" | "5.1" => legacy.clone(),
        _ => {
            let candidate = Path::new(shell).canonicalize().map_err(|_| "Nieobsługiwany interpreter PowerShell.".to_string())?;
            let allowed = [modern.clone(), legacy.clone()].iter().any(|p|
                p.canonicalize().map(|v| v == candidate).unwrap_or(false));
            if !allowed { return Err("Interpreter musi pochodzić z systemowej instalacji PowerShell.".into()); }
            candidate
        }
    };
    if !interpreter.is_file() { return Err("[TOOL_UNAVAILABLE] Wybrany PowerShell nie jest zainstalowany. Wybierz Auto lub Windows PowerShell.".into()); }

    // Build a new environment instead of inheriting API keys or other process secrets.
    let mut env = BTreeMap::<String, String>::new();
    for name in ["TEMP", "TMP", "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA",
        "USERNAME", "USERDOMAIN", "ProgramData"] {
        if let Ok(value) = std::env::var(name) { env.insert(name.to_string(), value); }
    }
    env.insert("SystemRoot".into(), windows_dir.to_string_lossy().into_owned());
    env.insert("WINDIR".into(), windows_dir.to_string_lossy().into_owned());
    env.insert("COMSPEC".into(), system_dir.join("cmd.exe").to_string_lossy().into_owned());
    env.insert("ProgramFiles".into(), program_files.to_string_lossy().into_owned());
    env.insert("PATH".into(), format!("{};{};{};{}", system_dir.display(), system_dir.join("OpenSSH").display(), windows_dir.display(),
        interpreter.parent().unwrap().display()));
    // Windows PowerShell needs PATHEXT to capture native process output.
    env.insert("PATHEXT".into(), ".COM;.EXE;.BAT;.CMD".into());
    let mut environment = Vec::<u16>::new();
    for (key, value) in env { environment.extend(wide(format!("{}={}", key, value))); }
    environment.push(0);

    let (stdin_read, stdin_write) = pipe(false)?;
    let (stdout_read, stdout_write) = pipe(true)?;
    let (stderr_read, stderr_write) = pipe(true)?;

    let job = Handle(unsafe { CreateJobObjectW(ptr::null(), ptr::null()) });
    if job.0.is_null() { return Err(win_error("Nie można utworzyć grupy procesów")); }
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe { SetInformationJobObject(job.0, JobObjectExtendedLimitInformation,
        &limits as *const _ as *const _, size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) } == 0 {
        return Err(win_error("Nie można ustawić limitów grupy procesów"));
    }

    let mut attribute_size = 0usize;
    unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut attribute_size); }
    let mut attributes = vec![0usize; (attribute_size + size_of::<usize>() - 1) / size_of::<usize>()];
    let attribute_list = attributes.as_mut_ptr().cast();
    if unsafe { InitializeProcThreadAttributeList(attribute_list, 1, 0, &mut attribute_size) } == 0 {
        return Err(win_error("Nie można utworzyć listy uchwytów procesu"));
    }
    let inherited = [stdin_read.0, stdout_write.0, stderr_write.0];
    let update_ok = unsafe { UpdateProcThreadAttribute(attribute_list, 0,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, inherited.as_ptr().cast(),
        size_of::<[HANDLE; 3]>(), ptr::null_mut(), ptr::null()) };
    if update_ok == 0 {
        let error = win_error("Nie można ograniczyć dziedziczenia uchwytów");
        unsafe { DeleteProcThreadAttributeList(attribute_list); }
        return Err(error);
    }

    // The constant bootstrap reads UTF-8 user code from stdin. User code is never an argument.
    let mut command = wide(format!("\"{}\" -NoLogo -NoProfile -NonInteractive -Command \"{}\"", interpreter.display(), BOOTSTRAP));
    let application = wide(&interpreter);
    // canonicalize adds the extended Win32 prefix. For ordinary length paths,
    // pass the normal spelling so Windows PowerShell does not expose a
    // provider-qualified current location (FileSystem::\\?\C:\...). Keep the
    // extended form for long paths that require it.
    let cwd_value = cwd.to_string_lossy();
    let ordinary_cwd = if let Some(value) = cwd_value.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{value}")
    } else { cwd_value.strip_prefix("\\\\?\\").unwrap_or(&cwd_value).to_string() };
    let working_directory = if ordinary_cwd.encode_utf16().count() < 248 {
        wide(&ordinary_cwd)
    } else { wide(&cwd) };
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = stdin_read.0;
    startup.StartupInfo.hStdOutput = stdout_write.0;
    startup.StartupInfo.hStdError = stderr_write.0;
    startup.lpAttributeList = attribute_list;
    let mut process: PROCESS_INFORMATION = unsafe { zeroed() };
    let created = unsafe { CreateProcessW(application.as_ptr(), command.as_mut_ptr(), ptr::null(), ptr::null(), 1,
        CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
        environment.as_ptr().cast(), working_directory.as_ptr(), &startup.StartupInfo, &mut process) };
    let creation_error = if created == 0 { Some(win_error("Nie można uruchomić PowerShell")) } else { None };
    unsafe { DeleteProcThreadAttributeList(attribute_list); }
    if let Some(error) = creation_error { return Err(error); }
    let process_handle = Handle(process.hProcess);
    let thread_handle = Handle(process.hThread);
    if unsafe { AssignProcessToJobObject(job.0, process_handle.0) } == 0 {
        let error = win_error("Nie można zabezpieczyć drzewa procesów PowerShell");
        unsafe { TerminateProcess(process_handle.0, 1); }
        return Err(error);
    }
    // Parent copies of child endpoints must be closed to allow EOF propagation.
    drop(stdin_read); drop(stdout_write); drop(stderr_write);
    if unsafe { ResumeThread(thread_handle.0) } == u32::MAX {
        let error = win_error("Nie można wznowić procesu PowerShell");
        unsafe { TerminateJobObject(job.0, 1); }
        return Err(error);
    }
    drop(thread_handle);
    let stdout_file = stdout_read.into_file();
    let stderr_file = stderr_read.into_file();
    let mut stdin_file = stdin_write.into_file();
    let source = script.as_bytes().to_vec();
    let input = thread::spawn(move || stdin_file.write_all(&source));
    let stdout_output = output.clone();
    let stdout_bytes = bytes.clone();
    let out = thread::spawn(move || drain(stdout_file, "stdout", stdout_output, stdout_bytes));
    let err = thread::spawn(move || drain(stderr_file, "stderr", output, bytes));
    let mut terminal_status = None;
    loop {
        let wait = unsafe { WaitForSingleObject(process_handle.0, 50) };
        if wait == WAIT_OBJECT_0 { break; }
        if wait != WAIT_TIMEOUT {
            unsafe { TerminateJobObject(job.0, 1); }
            terminal_status = Some("error");
            break;
        }
        if cancel.load(Ordering::SeqCst) {
            unsafe { TerminateJobObject(job.0, 1); }
            terminal_status = Some("cancelled");
            break;
        }
        if started.elapsed() >= Duration::from_secs(timeout_secs) {
            unsafe { TerminateJobObject(job.0, 1); }
            terminal_status = Some("timeout");
            break;
        }
    }
    unsafe { WaitForSingleObject(process_handle.0, 5000); }
    let mut code = 0u32;
    let exit_code = if unsafe { GetExitCodeProcess(process_handle.0, &mut code) } != 0 && terminal_status.is_none() {
        Some(code as i32)
    } else { None };
    // Closing the job kills leftover descendants even after the main shell exited normally.
    drop(job);
    let input_result = input.join().map_err(|_| "Nie można przesłać polecenia do PowerShell.".to_string())?;
    if input_result.is_err() && terminal_status.is_none() {
        terminal_status = Some("error");
    }
    let stdout = out.join().map_err(|_| "Przerwano odczyt stdout.".to_string())??;
    let stderr = err.join().map_err(|_| "Przerwano odczyt stderr.".to_string())??;
    Ok(RunOutput { stdout, stderr, exit_code,
        status: terminal_status.unwrap_or(if exit_code == Some(0) { "success" } else { "error" }).into(),
        duration_ms: started.elapsed().as_millis() as u64 })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn syntax_and_missing_tools_are_distinct_and_never_retried() {
        let output=run("Write-Output 'MUST_NOT_RUN'; $t='table'; Write-Output \"$t: test\"",&cwd(),"auto",5,cancel()).await.unwrap();
        assert_eq!(output.status,"error");assert!(!output.stdout.contains("MUST_NOT_RUN"));assert!(output.stderr.contains("[TOOL_SYNTAX]"),"{}",output.stderr);
        let missing=run("& 'cpt_missing_tool_fixture_42'",&cwd(),"auto",5,cancel()).await.unwrap();
        assert_eq!(missing.status,"error");assert!(missing.stderr.contains("[TOOL_UNAVAILABLE]"),"{}",missing.stderr);
    }
    fn cancel() -> Arc<AtomicBool> { Arc::new(AtomicBool::new(false)) }
    fn cwd() -> String { std::env::temp_dir().to_string_lossy().into_owned() }

    #[tokio::test]
    async fn unicode_and_failure() {
        let output = run("Write-Output 'Zażółć gęślą jaźń'; Write-Output $env:CLAUDE_PROXY_KEY",
            &cwd(), "powershell", 15, cancel()).await.unwrap();
        assert_eq!(output.status, "success");
        assert!(output.stdout.contains("Zażółć gęślą jaźń"));
        let native = run("cmd.exe /d /c echo native-output; exit $LASTEXITCODE",
            &cwd(), "powershell", 15, cancel()).await.unwrap();
        assert_eq!(native.exit_code, Some(0));
        assert_eq!(native.stdout.trim(), "native-output");
        let failure = run("[Console]::Error.WriteLine('synthetic failure'); exit 7",
            &cwd(), "powershell", 15, cancel()).await.unwrap();
        assert_eq!(failure.exit_code, Some(7));
        assert_eq!(failure.status, "error");
        assert!(failure.stderr.contains("synthetic failure"));
    }

    #[tokio::test]
    async fn preview_arrives_while_process_is_running() {
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let emit = Arc::new(move |stream: &str, text: &str| {
            let _ = send.send((stream.to_owned(), text.to_owned()));
        });
        let flag = cancel();
        let task_flag = flag.clone();
        let task = tokio::spawn(async move {
            run_with_output("Write-Output 'live-probe'; Start-Sleep -Seconds 20",
                &cwd(), "powershell", 25, task_flag, Some(emit)).await.unwrap()
        });
        let (stream, text) = tokio::time::timeout(std::time::Duration::from_secs(10), receive.recv())
            .await.unwrap().unwrap();
        assert_eq!(stream, "stdout");
        assert!(text.contains("live-probe"));
        assert!(!task.is_finished());
        flag.store(true, Ordering::SeqCst);
        let output = task.await.unwrap();
        assert_eq!(output.status, "cancelled");
        assert!(output.stdout.contains("live-probe"));
    }

    #[tokio::test]
    async fn timeout_and_cancel() {
        let output = run("Start-Sleep -Seconds 30", &cwd(), "powershell", 1, cancel()).await.unwrap();
        assert_eq!(output.status, "timeout");
        let flag = cancel(); let signal = flag.clone();
        tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            signal.store(true, Ordering::SeqCst); });
        let output = run("Start-Sleep -Seconds 30", &cwd(), "powershell", 15, flag).await.unwrap();
        assert_eq!(output.status, "cancelled");
        assert!(output.duration_ms < 10_000);
    }

    #[tokio::test]
    async fn validates_shell_cwd_and_pre_cancel() {
        assert!(run("Write-Output ok", "Z:/unlikely-nonexistent-folder", "auto", 5, cancel()).await.is_err());
        assert!(run("Write-Output ok", &cwd(), "cmd.exe", 5, cancel()).await.is_err());
        let flag = cancel(); flag.store(true, Ordering::SeqCst);
        assert_eq!(run("throw 'should never execute'", &cwd(), "auto", 5, flag).await.unwrap().status, "cancelled");
    }

    #[tokio::test]
    async fn output_limits_do_not_deadlock() {
        let output = run("[Console]::Out.Write('x'*1200000); [Console]::Error.Write('y'*1200000)",
            &cwd(), "powershell", 20, cancel()).await.unwrap();
        assert_eq!(output.exit_code, Some(0));
        assert!(output.stdout.contains("Wyjście obcięte"));
        assert!(output.stderr.contains("Wyjście obcięte"));
        assert!(output.stdout.len() < 1_049_000);
        assert!(output.stderr.len() < 1_049_000);
    }

    #[tokio::test]
    async fn closes_job_and_terminates_descendants() {
        use windows_sys::Win32::{Foundation::{CloseHandle, STILL_ACTIVE},
            System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION}};
        let output = run("$p=Start-Process -FilePath ($PSHOME+'\\powershell.exe') -ArgumentList @('-NoProfile','-NonInteractive','-Command','Start-Sleep -Seconds 60') -WindowStyle Hidden -PassThru; Write-Output $p.Id; Start-Sleep -Milliseconds 300",
            &cwd(), "powershell", 15, cancel()).await.unwrap();
        assert_eq!(output.exit_code, Some(0), "child launch failed");
        let pid: u32 = output.stdout.trim().parse().unwrap();
        let mut still_alive = true;
        for _ in 0..40 {
            unsafe {
                let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if handle.is_null() { still_alive = false; break; }
                let mut exit_code = 0;
                let ok = GetExitCodeProcess(handle, &mut exit_code);
                CloseHandle(handle);
                if ok != 0 && exit_code != STILL_ACTIVE as u32 { still_alive = false; break; }
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!still_alive, "child process escaped the Job Object");
    }
}


#[cfg(all(test,windows))]
#[tokio::test]
async fn powershell_uses_the_calling_windows_account() {
    let windows = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let identity = std::process::Command::new(windows.join(r"System32\whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"]).output().unwrap();
    assert!(identity.status.success());
    let csv = String::from_utf8_lossy(&identity.stdout);
    let sid = csv.trim().rsplit(',').next().unwrap().trim().trim_matches('"');
    assert!(sid.starts_with("S-1-"));
    let result = run(
        "[System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value",
        &std::env::temp_dir().to_string_lossy(), "powershell", 15,
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    ).await.unwrap();
    assert_eq!(result.status,"success");
    assert!(result.stdout.trim()==sid,"Tożsamość uruchomionego PowerShell różni się od bieżącej");
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;
    fn cancel() -> Arc<AtomicBool> { Arc::new(AtomicBool::new(false)) }
    fn cwd() -> String { std::env::temp_dir().to_string_lossy().into_owned() }
    async fn run(script: &str, shell: &str, timeout: u64, flag: Arc<AtomicBool>) -> RunOutput {
        run_with_output(script, &cwd(), shell, timeout, flag, None).await.unwrap()
    }

    #[tokio::test]
    async fn unicode_exit_codes_and_clean_environment() {
        std::env::set_var("CLAUDE_PROXY_KEY", "must-not-leak");
        let output = run("Write-Output 'Zażółć gęślą jaźń'; Write-Output \"[$env:CLAUDE_PROXY_KEY]\"", "pwsh", 15, cancel()).await;
        assert_eq!(output.status, "success", "{}", output.stderr);
        assert!(output.stdout.contains("Zażółć gęślą jaźń"));
        assert!(output.stdout.contains("[]"));
        let failure = run("[Console]::Error.WriteLine('synthetic failure'); exit 7", "pwsh", 15, cancel()).await;
        assert_eq!(failure.exit_code, Some(7));
        assert_eq!(failure.status, "error");
        assert!(failure.stderr.contains("synthetic failure"));
        let native = run("/bin/echo native-output; exit $LASTEXITCODE", "pwsh", 15, cancel()).await;
        assert_eq!(native.stdout.trim(), "native-output");
    }

    #[tokio::test]
    async fn timeout_keeps_partial_output_and_cancel_stops() {
        let output = run("Write-Output 'PARTIAL'; Start-Sleep -Seconds 30", "pwsh", 6, cancel()).await;
        assert_eq!(output.status, "timeout");
        assert!(output.stdout.contains("PARTIAL"), "stdout={:?} stderr={:?}", output.stdout, output.stderr);
        let flag = cancel(); let signal = flag.clone();
        tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_millis(800)).await; signal.store(true, Ordering::SeqCst); });
        let output = run("Start-Sleep -Seconds 30", "pwsh", 15, flag).await;
        assert_eq!(output.status, "cancelled");
        assert!(output.duration_ms < 10_000);
    }

    #[tokio::test]
    async fn descendants_are_killed_with_the_group() {
        let marker = std::env::temp_dir().join(format!("cpt-runner-child-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let script = format!("Start-Process -FilePath /bin/sh -ArgumentList @('-c','sleep 2; touch {}'); Write-Output started", marker.display());
        let output = run(&script, "pwsh", 15, cancel()).await;
        assert_eq!(output.status, "success", "{}", output.stderr);
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(!marker.exists(), "proces potomny przeżył zakończenie grupy");
    }

    #[tokio::test]
    async fn validates_shell_cwd_and_pre_cancel() {
        assert!(run_with_output("Write-Output ok", "/unlikely-nonexistent-folder", "pwsh", 5, cancel(), None).await.is_err());
        assert!(run_with_output("Write-Output ok", &cwd(), "cmd", 5, cancel(), None).await.is_err());
        let flag = cancel(); flag.store(true, Ordering::SeqCst);
        assert_eq!(run("throw 'never'", "pwsh", 5, flag).await.status, "cancelled");
    }

    // Testy pwsh wymagają PowerShell 7 (np. snap). Testy bash poniżej działają na każdym Linuksie.
    #[tokio::test]
    async fn bash_is_the_default_with_unicode_exit_codes_and_clean_environment() {
        assert!(uses_bash("auto") && uses_bash("bash") && !uses_bash("pwsh"));
        std::env::set_var("CLAUDE_PROXY_KEY", "must-not-leak");
        let output = run("echo 'Zażółć gęślą jaźń'; echo \"[${CLAUDE_PROXY_KEY:-}]\"; read -t 1 x || echo no-stdin", "auto", 15, cancel()).await;
        assert_eq!(output.status, "success", "{}", output.stderr);
        assert!(output.stdout.contains("Zażółć gęślą jaźń"));
        assert!(output.stdout.contains("[]"));
        assert!(output.stdout.contains("no-stdin"), "skrypt nie może czytać własnego kodu ze stdin: {}", output.stdout);
        let failure = run("echo 'synthetic failure' >&2; exit 7", "bash", 15, cancel()).await;
        assert_eq!(failure.exit_code, Some(7));
        assert_eq!(failure.status, "error");
        assert!(failure.stderr.contains("synthetic failure"));
        let pipe = run("false | true", "bash", 15, cancel()).await;
        assert_eq!(pipe.exit_code, Some(1), "pipefail");
        let multi = run("A=1\nif [ \"$A\" = 1 ]; then\n  echo multi-line-ok\nfi", "bash", 15, cancel()).await;
        assert!(multi.stdout.contains("multi-line-ok"), "{}", multi.stderr);
    }

    #[tokio::test]
    async fn bash_timeout_keeps_partial_output_and_kills_descendants() {
        let output = run("echo PARTIAL; sleep 30", "bash", 3, cancel()).await;
        assert_eq!(output.status, "timeout");
        assert!(output.stdout.contains("PARTIAL"));
        let marker = std::env::temp_dir().join(format!("cpt-runner-bash-child-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let output = run(&format!("(sleep 2; touch '{}') & echo started", marker.display()), "bash", 15, cancel()).await;
        assert_eq!(output.status, "success", "{}", output.stderr);
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(!marker.exists(), "proces potomny przeżył zakończenie grupy");
    }

    #[test]
    fn bash_failures_get_hints_and_shell_values_are_platform_specific() {
        assert!(failure_hint("bash: line 1: syntax error near unexpected token `fi'").unwrap().starts_with("[TOOL_SYNTAX]"));
        assert!(failure_hint("bash: line 1: foo: command not found").unwrap().starts_with("[TOOL_UNAVAILABLE]"));
        assert!(failure_hint("cat: /root/x: Permission denied").unwrap().starts_with("[ACCESS_DENIED]"));
        assert!(valid_shell("bash") && valid_shell("auto") && valid_shell("pwsh") && !valid_shell("cmd"));
        assert_eq!(step_label("auto"), "polecenie bash");
        assert!(agent_note("auto").contains("bash"));
    }
}
