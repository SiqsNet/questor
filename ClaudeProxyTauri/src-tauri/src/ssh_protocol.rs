use std::sync::mpsc::Sender;

const OUTPUT_CAP: usize = 24 * 1024;

pub fn shell_quote(command: &str) -> String {
    format!("'{}'", command.replace('\'', "'\"'\"'"))
}

/// Najdłuższe polecenie wpisywane do terminala wprost (jedna linia, bez znaków sterujących).
pub const MAX_LINE_BYTES: usize = 1800;
/// Najdłuższy skrypt przesyłany do sesji jako plik (wieloliniowy albo dłuższy niż jedna linia).
pub const MAX_SCRIPT_BYTES: usize = 32 * 1024;
/// Rozmiar jednego kawałka skryptu (znaki base64) wpisywanego do terminala; po opakowaniu w ramkę linia mieści się w limicie 3800 bajtów.
const CHUNK_CHARS: usize = 2400;

pub fn validate_command(command: &str) -> Result<(), String> {
    if command.trim().is_empty() || command.len() > MAX_LINE_BYTES || command.chars().any(char::is_control) {
        return Err("Polecenie terminala musi mieć jedną linię i maksymalnie 1800 bajtów.".into());
    }
    Ok(())
}

/// Czy polecenie można wpisać do terminala wprost (jedna linia do 1800 bajtów bez znaków sterujących).
pub fn is_single_line(command: &str) -> bool { validate_command(command).is_ok() }

/// Polecenie albo skrypt do udostępnionej sesji: do 32 KB, wiele linii dozwolone (nowy wiersz, powrót karetki i tabulator), inne znaki
/// sterujące (NUL, Esc, Ctrl+C…) nie. Skrypt wieloliniowy lub dłuższy niż 1800 bajtów jest wysyłany jako plik (`script_plan`).
pub fn validate_script(command: &str) -> Result<(), String> {
    if command.trim().is_empty() || command.len() > MAX_SCRIPT_BYTES {
        return Err("Skrypt terminala nie może być pusty ani dłuższy niż 32 KB.".into());
    }
    if command.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err("Polecenie terminala zawiera niedozwolone znaki sterujące (dozwolone: nowy wiersz i tabulator).".into());
    }
    Ok(())
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Kroki wykonania skryptu w sesji: kawałki do pliku tymczasowego (`upload`, każdy to osobne, jednolinijkowe polecenie), uruchomienie
/// w osobnym procesie powłoki z usunięciem plików (`run`) i awaryjne sprzątanie (`cleanup`). Skrypt działa w podprocesie, więc `cd`, zmienne
/// i `exit` w skrypcie nie zmieniają sesji; kod wyjścia skryptu jest kodem wyjścia kroku.
pub struct ScriptPlan { pub upload: Vec<String>, pub run: String, pub cleanup: String }

pub fn script_plan(shell: Shell, script: &str, nonce: &str) -> ScriptPlan {
    match shell {
        Shell::Posix => {
            let base = format!("/tmp/.quaestor-{nonce}");
            let encoded = base64(script.as_bytes());
            let upload = encoded.as_bytes().chunks(CHUNK_CHARS).enumerate().map(|(i, part)| {
                let part = std::str::from_utf8(part).unwrap_or_default();
                if i == 0 { format!("(umask 077; printf %s '{part}' > {base}.b64)") } else { format!("printf %s '{part}' >> {base}.b64") }
            }).collect();
            // Brak bash na zdalnej maszynie: zwykłe sh. Wynik skryptu to kod wyjścia całego kroku.
            let run = format!("( umask 077; base64 -d {base}.b64 > {base}.sh; if command -v bash >/dev/null 2>&1; then bash {base}.sh; else sh {base}.sh; fi; rc=$?; rm -f {base}.b64 {base}.sh; exit $rc )");
            ScriptPlan { upload, run, cleanup: format!("rm -f {base}.b64 {base}.sh") }
        }
        Shell::PowerShell => {
            // Windows PowerShell 5.1 czyta plik bez BOM jako ANSI, więc dodajemy BOM UTF-8 (pwsh 7 go toleruje).
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(script.as_bytes());
            let encoded = base64(&bytes);
            let temp = format!("(Join-Path ([IO.Path]::GetTempPath()) '.quaestor-{nonce}')");
            let upload = encoded.as_bytes().chunks(CHUNK_CHARS).enumerate().map(|(i, part)| {
                let part = std::str::from_utf8(part).unwrap_or_default();
                let method = if i == 0 { "WriteAllText" } else { "AppendAllText" };
                format!("[IO.File]::{method}(({temp} + '.b64'),'{part}')")
            }).collect();
            let policy = if cfg!(windows) { " -ExecutionPolicy Bypass" } else { "" };
            let run = format!("$__cpt_q={temp}; [IO.File]::WriteAllBytes(($__cpt_q + '.ps1'),[Convert]::FromBase64String([IO.File]::ReadAllText($__cpt_q + '.b64'))); \
& (Get-Process -Id $PID).Path -NoProfile{policy} -File ($__cpt_q + '.ps1'); \
Remove-Item ($__cpt_q + '.b64'),($__cpt_q + '.ps1') -Force -ErrorAction SilentlyContinue");
            ScriptPlan { upload, run, cleanup: format!("Remove-Item ({temp} + '.b64'),({temp} + '.ps1') -Force -ErrorAction SilentlyContinue") }
        }
    }
}

/// Składnia powłoki w sesji terminala: POSIX (ssh, lokalny bash) albo PowerShell (pwsh 7, Windows PowerShell 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell { Posix, PowerShell }

impl Shell {
    /// Polecenie sondy przed właściwym krokiem agenta (nic nie robi, sprawdza gotowość powłoki).
    pub fn probe(self) -> &'static str { match self { Self::Posix => ":", Self::PowerShell => "$null" } }
    /// Znak czyszczący niedokończoną linię przed sondą: Ctrl+U (bash, PSReadLine w trybie Emacs), Esc (PSReadLine w trybie Windows).
    pub fn clear_line(self) -> char { if self == Self::PowerShell && cfg!(windows) { '\x1b' } else { '\x15' } }
}

/// Literał PowerShell w apostrofach. PowerShell traktuje jako apostrof także ‘ ’ ‚ ‛, więc każdy z nich jest podwajany.
pub fn ps_quote(command: &str) -> String {
    let mut quoted = String::with_capacity(command.len() + 2);
    quoted.push('\'');
    for c in command.chars() {
        quoted.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') { quoted.push(c); }
    }
    quoted.push('\'');
    quoted
}

/// Ramka poleceń agenta w PowerShellu, definiowana raz przy starcie powłoki. Wywołanie `. $__cpt '<polecenie>' '<nonce>'`
/// (dot-sourcing) działa w zasięgu globalnym, więc zmienne i katalog zostają między krokami. Linia wpisywana w terminal
/// jest krótka. Polecenie działa jako blok `. ([scriptblock]::Create(...)) 2>&1` (Invoke-Expression nie przechwytuje błędów
/// przy przypisaniu); porażka = rekord błędu PowerShell w wyniku (stderr programów rozstrzyga $LASTEXITCODE). Wynik jest buforowany do końca polecenia (formatowanie tabel
/// opóźnia wyjście i mogłoby przeskoczyć znacznik końca), a kod wyjścia to $LASTEXITCODE programu albo 1 przy błędzie PowerShell.
const PS_FRAME: &str = "$global:__cpt = { param([string]$__cpt_c, [string]$__cpt_n) Write-Host (\"`n\" + 'CPT_BEGIN_' + $__cpt_n); $global:LASTEXITCODE = 0; try { $__cpt_out = . ([scriptblock]::Create($__cpt_c)) 2>&1; $__cpt_fail = @($__cpt_out | Where-Object { $_ -is [System.Management.Automation.ErrorRecord] -and $_.FullyQualifiedErrorId -notlike 'NativeCommandError*' }).Count -gt 0 } catch { $__cpt_out = $_; $__cpt_fail = $true }; $__cpt_out | Out-String -Stream -Width 250 | ForEach-Object { Write-Host $_ }; $__cpt_code = if ($global:LASTEXITCODE) { $global:LASTEXITCODE } elseif ($__cpt_fail) { 1 } else { 0 }; Write-Host (\"`n\" + 'CPT_END_' + $__cpt_n + ':' + $__cpt_code) }";

/// Start lokalnego PowerShella: ramka `$__cpt`, znacznik READY (składany z części) i wyłączony PSReadLine:
/// przy liniach wpisywanych z góry pyta terminal o pozycję kursora po każdym znaku i gubi wejście (zostaje podstawowa edycja linii).
pub fn powershell_bootstrap(nonce: &str) -> String {
    format!("{PS_FRAME}; Remove-Module PSReadLine -ErrorAction SilentlyContinue; Write-Host ('CPT_READY_' + '{nonce}')")
}

/// Start lokalnej powłoki POSIX (`<program> -c …`): znacznik READY, potem interaktywna powłoka z profilem użytkownika.
pub fn posix_bootstrap(program: &str, nonce: &str) -> String {
    format!("{}; exec {} -i", print_marker("READY", nonce, false), shell_quote(program))
}

/// Ramka polecenia agenta dla danej powłoki (PowerShell: wywołanie ramki `$__cpt` z `powershell_bootstrap`).
pub fn framed_command_for(shell: Shell, command: &str, nonce: &str) -> String {
    match shell {
        Shell::Posix => framed_command(command, nonce),
        Shell::PowerShell => format!(". $__cpt {} '{nonce}'\r", ps_quote(command)),
    }
}

pub fn marker(label: &str, nonce: &str) -> String { format!("CPT_{label}_{nonce}") }

fn print_marker(label: &str, nonce: &str, exit_code: bool) -> String {
    // Split the marker in the command so terminal echo cannot satisfy the parser.
    let format = if exit_code { r"\n%s%s:%s\n" } else { r"\n%s%s\n" };
    let suffix = if exit_code { " \"$?\"" } else { "" };
    format!("command printf '{format}' 'CPT_{label}_' '{nonce}'{suffix}")
}

pub fn remote_shell(nonce: &str) -> String {
    let bootstrap = format!("{}; exec /bin/sh -i", print_marker("READY", nonce, false));
    format!("/bin/sh -c {}", shell_quote(&bootstrap))
}

pub fn framed_command(command: &str, nonce: &str) -> String {
    format!("{}; eval {} </dev/null; {}\r",
        print_marker("BEGIN", nonce, false), shell_quote(command), print_marker("END", nonce, true))
}

pub struct Capture {
    begin: Vec<u8>,
    end: Vec<u8>,
    pending: Vec<u8>,
    output: Vec<u8>,
    begun: bool,
    truncated: bool,
    pub done: Sender<(String, i32)>,
}

fn find(bytes: &[u8], pattern: &[u8]) -> Option<usize> {
    bytes.windows(pattern.len()).position(|window| window == pattern)
}

impl Capture {
    pub fn new(nonce: &str, done: Sender<(String, i32)>) -> Self {
        Self { begin: marker("BEGIN", nonce).into_bytes(), end: format!("{}:", marker("END", nonce)).into_bytes(),
            pending: Vec::new(), output: Vec::new(), begun: false, truncated: false, done }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Option<(String, i32)> {
        self.pending.extend_from_slice(bytes);
        if !self.begun {
            if let Some(index) = find(&self.pending, &self.begin) {
                self.pending.drain(..index + self.begin.len());
                self.begun = true;
            } else {
                let discard = self.pending.len().saturating_sub(self.begin.len());
                self.pending.drain(..discard);
                return None;
            }
        }

        if let Some(index) = find(&self.pending, &self.end) {
            let code = &self.pending[index + self.end.len()..];
            // Kod wyjścia może być ujemny (Windows: wyjątki procesu jako -1073741819).
            let sign = usize::from(code.first() == Some(&b'-'));
            if let Some(end) = code.iter().skip(sign).position(|byte| !byte.is_ascii_digit()).map(|end| end + sign).filter(|end| *end > sign) {
                if let Ok(code) = String::from_utf8_lossy(&code[..end]).parse::<i32>() {
                    self.keep(index);
                    let mut text = terminal_text(&self.output).trim().to_string();
                    if self.truncated { text.push_str("\n[Wynik SSH obcięty.]"); }
                    return Some((text, code));
                }
            } else if code.len() <= 3 {
                self.keep(index);
                return None;
            }
        }
        let discard = self.pending.len().saturating_sub(self.end.len() + 8);
        self.keep(discard);
        None
    }

    pub fn partial(&self)->String {
        if !self.begun {return String::new();}
        let mut bytes=self.output.clone();
        let pending=&self.pending[..find(&self.pending,&self.end).unwrap_or(self.pending.len())];
        bytes.extend_from_slice(&pending[..pending.len().min(OUTPUT_CAP.saturating_sub(bytes.len()))]);
        let mut text=terminal_text(&bytes).trim().to_string();
        if self.truncated || bytes.len()>=OUTPUT_CAP {text.push_str("\n[Wynik SSH obcięty.]");}text
    }

    fn keep(&mut self, count: usize) {
        let room = OUTPUT_CAP.saturating_sub(self.output.len());
        self.output.extend_from_slice(&self.pending[..count.min(room)]);
        self.pending.drain(..count);
        self.truncated |= count > room;
    }
}

pub fn terminal_text(bytes: &[u8]) -> String {
    let mut clean = Vec::with_capacity(bytes.len());
    let mut bytes = bytes.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        match byte {
            27 => match bytes.next() {
                Some(b'[') => { while bytes.next().is_some_and(|b| !(0x40..=0x7e).contains(&b)) {} }
                Some(b']' | b'P' | b'_' | b'^') => {
                    while let Some(b) = bytes.next() {
                        if b == 7 { break; }
                        if b == 27 && bytes.next_if_eq(&b'\\').is_some() { break; }
                    }
                }
                _ => {}
            },
            b'\n' | b'\t' | 32..=255 => clean.push(byte),
            _ => {}
        }
    }
    String::from_utf8_lossy(&clean).into_owned()
}

/// Tekst widoczny w terminalu z surowych bajtów PTY: usuwa sekwencje sterujące (kolory, tytuły okna), odtwarza powrót karetki (`\r` nadpisuje
/// linię, jak paski postępu), cofanie (`\b`), tabulator i kasowanie linii (`ESC[K`). To uproszczony emulator jednej kolumny wyjścia, nie pełny ekran
/// (programy pełnoekranowe jak `vim` i `top` dadzą nieczytelny wynik); logi, `tail -f`, `journalctl -f` i wyniki poleceń odtwarza poprawnie.
pub fn render_screen(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<Vec<char>> = vec![Vec::new()];
    let mut col = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    let mut last = None;
                    for n in chars.by_ref() { if ('\x40'..='\x7e').contains(&n) { last = Some(n); break; } params.push(n); }
                    if last == Some('K') {
                        let line = lines.last_mut().expect("linia");
                        match params.as_str() { "2" => line.clear(), "1" => {}, _ => line.truncate(col) }
                    }
                }
                Some(']' | 'P' | '_' | '^') => {
                    while let Some(n) = chars.next() {
                        if n == '\x07' { break; }
                        if n == '\x1b' { chars.next(); break; }
                    }
                }
                _ => {}
            },
            '\r' => col = 0,
            '\n' => { lines.push(Vec::new()); col = 0; }
            '\x08' => col = col.saturating_sub(1),
            '\t' => {
                let line = lines.last_mut().expect("linia");
                for _ in 0..(8 - col % 8) { if col < line.len() { line[col] = ' '; } else { line.push(' '); } col += 1; }
            }
            c if c.is_control() => {}
            c => {
                let line = lines.last_mut().expect("linia");
                while line.len() < col { line.push(' '); }
                if col < line.len() { line[col] = c; } else { line.push(c); }
                col += 1;
            }
        }
    }
    lines.into_iter().map(|line| line.into_iter().collect::<String>().trim_end().to_string()).collect()
}

/// Linie, które aplikacja dopisuje sama (ramka poleceń agenta, znaczniki): nie są treścią dla modelu.
pub fn is_internal_line(line: &str) -> bool { line.contains("CPT_") || line.contains("$__cpt") }

#[cfg(test)]
mod tests {
    #[test]
    fn screen_rendering_strips_escapes_and_replays_cr_backspace_and_erase() {
        let screen = |text: &str| render_screen(text.as_bytes());
        assert_eq!(screen("\x1b[31mBŁĄD\x1b[0m: nie działa\r\nkolejna linia\r\n"), vec!["BŁĄD: nie działa", "kolejna linia", ""]);
        assert_eq!(screen("postęp 10%\rpostęp 99%\r\n"), vec!["postęp 99%", ""], "powrót karetki nadpisuje linię");
        assert_eq!(screen("abcd\x08\x08XY\n"), vec!["abXY", ""]);
        assert_eq!(screen("a\tb\n")[0], "a       b");
        assert_eq!(screen("stare\x1b[2Knowe\n")[0], "     nowe", "ESC[2K czyści linię, kursor zostaje");
        assert_eq!(screen("abcdef\r\x1b[Kx\n")[0], "x", "ESC[K kasuje od kursora");
        assert_eq!(screen("\x1b]0;tytuł okna\x07tekst\n")[0], "tekst", "sekwencja OSC znika");
        assert!(is_internal_line("command printf '\\n%s%s\\n' 'CPT_BEGIN_' 'abc'") && is_internal_line(". $__cpt 'ls' 'n'") && !is_internal_line("zwykły log"));
    }

    #[test]
    fn scripts_are_validated_encoded_and_planned_as_single_line_steps() {
        assert!(validate_script("echo 1\n\tif true; then\r\n  echo 2\nfi\n").is_ok());
        assert!(validate_script("").is_err() && validate_script("   \n ").is_err());
        assert!(validate_script("echo\u{0}x").is_err() && validate_script("echo \u{1b}[31m").is_err() && validate_script("echo \u{3}").is_err());
        assert!(validate_script(&"a".repeat(MAX_SCRIPT_BYTES)).is_ok() && validate_script(&"a".repeat(MAX_SCRIPT_BYTES + 1)).is_err());
        assert!(is_single_line("uptime") && !is_single_line("a\nb") && !is_single_line(&"a".repeat(1801)));
        assert!(validate_command("a\nb").is_err(), "zwykłe polecenie nadal jest jedną linią");
        for (plain, encoded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("zażółć", "emHFvMOzxYLEhw==")] { assert_eq!(base64(plain.as_bytes()), encoded); }
        let script = "echo 'cudzysłów'\n".repeat(600);
        for shell in [Shell::Posix, Shell::PowerShell] {
            let plan = script_plan(shell, &script, "abc123");
            assert!(plan.upload.len() > 1, "długi skrypt idzie w kilku kawałkach");
            for step in plan.upload.iter().chain([&plan.run, &plan.cleanup]) {
                assert!(!step.chars().any(char::is_control), "krok planu musi być jedną linią: {step}");
                assert!(framed_command_for(shell, step, "abc123").len() <= 3800);
            }
            assert!(plan.run.contains("abc123") && plan.cleanup.contains("abc123"));
        }
        let posix = script_plan(Shell::Posix, "echo hi", "n1");
        assert!(posix.upload[0].starts_with("(umask 077; printf %s '") && posix.run.contains("umask 077") && posix.run.contains("rm -f"));
    }

    use super::*;
    #[test]
    fn powershell_frame_hides_markers_quotes_command_and_parses_negative_codes() {
        let line = framed_command_for(Shell::PowerShell, "Write-Output 'it’s'; dir", "0123");
        assert!(!line.contains("CPT_BEGIN_0123") && !line.contains("CPT_END_0123"), "{line}");
        assert_eq!(line, ". $__cpt 'Write-Output ''it’’s''; dir' '0123'\r");
        assert!(line.ends_with('\r'));
        assert_eq!(ps_quote("a'b"), "'a''b'");
        let (tx, _) = std::sync::mpsc::channel();
        let mut capture = Capture::new("0123", tx);
        assert!(capture.feed(b"\r\nCPT_BEGIN_0123\r\nboom\r\n").is_none());
        let (text, code) = capture.feed(b"\r\nCPT_END_0123:-1073741819\r\nPS> ").unwrap();
        assert_eq!((text.as_str(), code), ("boom", -1073741819));
        assert_eq!(Shell::PowerShell.probe(), "$null");
        assert!(!powershell_bootstrap("0123").contains("CPT_READY_0123"));
    }
    #[test]
    fn captures_only_framed_output_and_survives_split_and_large_chunks() {
        let (tx, _) = std::sync::mpsc::channel();
        let mut capture = Capture::new("0123", tx);
        let line = framed_command("printf '%s' test", "0123");
        assert!(!line.contains("CPT_BEGIN_0123"));
        assert!(capture.feed(line.as_bytes()).is_none());
        assert!(capture.feed(b"manual output\r\nCPT_BEG").is_none());
        assert!(capture.feed(b"IN_0123\r\n\x1b[31mresult\x1b[0m\r\nCPT_END_0123:").is_none());
        let (text, code) = capture.feed(b"7\r\n$ ").unwrap();
        assert_eq!(text, "result");
        assert_eq!(code, 7);
        let (tx, _) = std::sync::mpsc::channel();
        let mut capture = Capture::new("0123", tx);
        let mut output = b"CPT_BEGIN_0123\n".to_vec();
        output.extend(vec![b'x'; OUTPUT_CAP + 10_000]);
        output.extend_from_slice(b"\nCPT_END_0123:0\n");
        let (text, code) = capture.feed(&output).unwrap();
        assert_eq!(code, 0);
        assert!(text.ends_with("[Wynik SSH obcięty.]"));
    }
}
