//! Tryb autonomiczny zadania: ustawienia, polityka zgód, budżet i pętla wykonania (spec 2026-11-21).

use crate::store::AppState;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum LearningMode { Off, #[default] Suggest, Auto }

/// Ustawienia trybu autonomicznego (klucz `settings.autonomy`). Brakujące pola przyjmują wartości domyślne,
/// więc baza zapisana przez starszą wersję wczytuje się bez błędu.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub default_enabled: bool,
    pub max_steps: u32,
    pub max_minutes: u32,
    /// 0 = bez limitu kosztu.
    pub max_cost_usd: f64,
    pub max_consecutive_failures: u32,
    pub duplicate_hints: u32,
    pub model_call_timeout_seconds: u32,
    pub auto_diagnostics: bool,
    pub auto_shell: bool,
    pub auto_ssh: bool,
    pub auto_browser: bool,
    pub confirm_destructive: bool,
    pub compress_enabled: bool,
    pub compress_at_percent: u32,
    /// Budżet roboczy kontekstu (tokeny): model dostaje najwyżej tyle wejścia, niezależnie od dużego okna modelu (domyślnie 32 768, zakres 16 384–65 536).
    /// Próg zwijania historii (`compress_at_percent`) liczy się od niego, a nie od okna modelu.
    pub working_tokens: u32,
    pub library_tokens: u32,
    pub library_percent: u32,
    /// Zero disables the bounded extension after an explicit library read in this turn.
    pub loaded_context_tokens: u32,
    pub no_progress_limit:u32,
    pub output_retry_tokens:u32,
    pub response_tokens:u32,
    /// Structured agent planning; model_default leaves provider defaults unchanged.
    pub agent_reasoning_effort:String,
    pub compress_keep_steps: u32,
    pub compress_model: String,
    pub learning_mode: LearningMode,
    pub learning_min_steps: u32,
    pub learning_max_lessons: u32,
    pub auto_resume: bool,
    pub auto_resume_max_age_minutes: u32,
    /// Historia kroków agenta (OpenAI/OpenRouter) jako wywołania funkcji i ich wyniki zamiast tekstowego transkryptu.
    pub native_history: bool,
    /// Ile razy pętla autonomiczna prosi model o poprawkę po odpowiedzi niezgodnej z kontraktem narzędzi, zanim przerwie zadanie.
    pub contract_retries: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_enabled: false, max_steps: 40, max_minutes: 30, max_cost_usd: 2.0,
            max_consecutive_failures: 3, duplicate_hints: 1, model_call_timeout_seconds: 180,
            auto_diagnostics: true, auto_shell: true, auto_ssh: false, auto_browser: false, confirm_destructive: true,
            compress_enabled: true, compress_at_percent: 75, working_tokens: 32_768, library_tokens:4096, library_percent:20, loaded_context_tokens:49_152, no_progress_limit:6, output_retry_tokens:8192, response_tokens:4096, agent_reasoning_effort:"low".into(), compress_keep_steps: 3, compress_model: String::new(),
            learning_mode: LearningMode::Suggest, learning_min_steps: 3, learning_max_lessons: 3,
            auto_resume: true, auto_resume_max_age_minutes: 120, native_history: false, contract_retries: 2,
        }
    }
}

fn within(name: &str, value: u32, min: u32, max: u32) -> Result<(), String> {
    if (min..=max).contains(&value) { Ok(()) } else { Err(format!("Ustawienie „{name}” musi mieścić się w zakresie {min}–{max}.")) }
}

impl Settings {
    pub fn validate(mut self) -> Result<Settings, String> {
        within("Maksymalna liczba kroków", self.max_steps, 1, 500)?;
        within("Maksymalny czas zadania (minuty)", self.max_minutes, 1, 720)?;
        if !self.max_cost_usd.is_finite() || !(0.0..=1000.0).contains(&self.max_cost_usd) {
            return Err("Ustawienie „Maksymalny koszt zadania (USD)” musi mieścić się w zakresie 0–1000 (0 = bez limitu).".into());
        }
        within("Kolejne błędy narzędzi przed zatrzymaniem", self.max_consecutive_failures, 1, 20)?;
        within("Ostrzeżenia o powtórzeniu akcji", self.duplicate_hints, 0, 5)?;
        within("Limit czasu wywołania modelu (s)", self.model_call_timeout_seconds, 30, 900)?;
        within("Próg kompresji kontekstu (%)", self.compress_at_percent, 30, 95)?;
        within("Budżet roboczy kontekstu (tokeny)", self.working_tokens, 16_384, 65_536)?;
        within("Limit biblioteki (tokeny)", self.library_tokens, 0, 16_384)?;
        within("Udział biblioteki (%)", self.library_percent, 0, 50)?;
        if self.loaded_context_tokens!=0 {within("Budżet po wczytaniu materiału",self.loaded_context_tokens,16_384,65_536)?;}
        if self.no_progress_limit!=0 {within("Limit wyników bez nowych danych",self.no_progress_limit,3,20)?;}
        within("Limit odpowiedzi modelu",self.response_tokens,256,32768)?;
        if !matches!(self.agent_reasoning_effort.as_str(),"model_default"|"low"|"medium"|"high"){return Err("Nieprawidłowy poziom rozumowania agenta.".into());}
        if self.output_retry_tokens!=0 {within("Limit ponowienia odpowiedzi",self.output_retry_tokens,4096,32768)?;}
        within("Kroki zostawiane bez kompresji", self.compress_keep_steps, 1, 20)?;
        self.compress_model = self.compress_model.trim().to_string();
        if self.compress_model.chars().count() > 100 { return Err("Nazwa modelu do kompresji ma najwyżej 100 znaków.".into()); }
        within("Minimalna liczba kroków do wniosków", self.learning_min_steps, 1, 50)?;
        within("Liczba wniosków z zadania", self.learning_max_lessons, 1, 10)?;
        within("Maksymalny wiek zadania do wznowienia (min)", self.auto_resume_max_age_minutes, 1, 1440)?;
        within("Poprawki odpowiedzi modelu po błędzie kontraktu", self.contract_retries, 0, 5)?;
        Ok(self)
    }
}

/// Początek komunikatu o uszkodzonych ustawieniach; po nim interfejs rozpoznaje stan i proponuje przywrócenie domyślnych.
pub const SETTINGS_CORRUPT: &str = "Uszkodzone ustawienia trybu autonomicznego";

/// Ustawienia trybu autonomicznego. Brak wpisu = wartości domyślne (pierwsze uruchomienie). Wpis, którego nie da się odczytać
/// albo który nie przechodzi walidacji, jest błędem: niczego nie ładujemy ani nie zgadujemy (domyślne zgody są bardziej
/// permisywne niż zapisane), a tryb autonomiczny nie startuje, dopóki użytkownik nie zapisze ustawień albo nie przywróci domyślnych.
pub fn settings(state: &AppState) -> Result<Settings, String> {
    let raw = state.with_read(|db| db.query_row("SELECT value FROM settings WHERE key='autonomy'", [], |r| r.get::<_, String>(0)).optional())?;
    let Some(text) = raw else { return Ok(Settings::default()) };
    let corrupt = |reason: String| format!("{SETTINGS_CORRUPT}: {reason}. Przywróć domyślne w Ustawienia → Tryb autonomiczny.");
    let value = serde_json::from_str::<serde_json::Value>(&text).map_err(|e| corrupt(format!("niepoprawny JSON ({e})")))?;
    // Pusta tablica też deserializuje się do struktury z `#[serde(default)]`, więc wymagamy obiektu.
    if !value.is_object() { return Err(corrupt("zapisana wartość nie jest obiektem JSON".into())); }
    let parsed = serde_json::from_value::<Settings>(value).map_err(|e| corrupt(format!("niepoprawne pola ({e})")))?;
    parsed.validate().map_err(|e| corrupt(e.trim_end_matches('.').to_string()))
}

/// Przywraca domyślne ustawienia trybu autonomicznego (świadoma decyzja użytkownika po wykryciu uszkodzenia).
pub fn reset_settings(state: &AppState) -> Result<Settings, String> {
    let value = Settings::default();
    let text = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    state.with_db(|db| db.execute("INSERT INTO settings(key,value) VALUES('autonomy',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [text]))?;
    let _ = state.log("warn", "settings", "autonomy", "reset", None, json!({}), "Przywrócono domyślne ustawienia trybu autonomicznego");
    crate::notices::dismiss_key(state, "autonomy_settings");
    state.changed();
    Ok(value)
}

pub fn save_settings(state: &AppState, value: Settings) -> Result<Settings, String> {
    let value = value.validate()?;
    let text = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    state.with_db(|db| db.execute("INSERT INTO settings(key,value) VALUES('autonomy',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [text]))?;
    let _ = state.log("info", "settings", "autonomy", "success", None, json!({"max_steps": value.max_steps, "max_minutes": value.max_minutes, "max_cost_usd": value.max_cost_usd,
        "learning_mode": value.learning_mode}), "Zapisano ustawienia trybu autonomicznego");
    state.changed();
    Ok(value)
}

/// Czy rozmowa działa w trybie autonomicznym: jawny wpis rozmowy, a bez niego `default_enabled`.
pub fn enabled(state: &AppState, conv: &str) -> Result<bool, String> {
    let entry = state.with_read(|db| db.query_row("SELECT value FROM settings WHERE key=?1", [format!("conversation_autonomy:{conv}")], |r| r.get::<_, String>(0)).optional())?;
    match entry.as_deref() {
        Some("1") => Ok(true),
        Some(_) => Ok(false),
        None => Ok(settings(state)?.default_enabled),
    }
}

pub fn set_enabled(state: &AppState, conv: &str, on: bool) -> Result<(), String> {
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=0)", [conv], |r| r.get(0))?;
        if !exists { return Err(rusqlite::Error::QueryReturnedNoRows); }
        tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![format!("conversation_autonomy:{conv}"), if on { "1" } else { "0" }])?;
        tx.commit()
    })?;
    let _ = state.log("info", "settings", "conversation_autonomy", "success", Some(conv), json!({"enabled": on}), "Zmieniono tryb autonomiczny rozmowy");
    state.changed();
    Ok(())
}

/// Jawne ustawienia trybu per rozmowa (do `bootstrap`): włączone `true`, wyłączone `false`; brak wpisu = `default_enabled`.
pub fn explicit_states(state: &AppState) -> Result<std::collections::HashMap<String, bool>, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare("SELECT c.id, s.value='1' FROM conversations c JOIN settings s ON s.key='conversation_autonomy:'||c.id WHERE c.archived=0")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?.collect();
        rows
    })
}

// ---- Polityka zgód ----

/// Opis karty oczekującej na zgodę (`tool_runs.kind` i skrypt).
#[derive(Clone, Debug, PartialEq)]
pub struct CardInfo { pub kind: String, pub script: String }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision { Auto, Human(&'static str) }

/// Czy karta może zostać zatwierdzona bez człowieka. Karty delegowania, zgody Claude Code, konfiguracji i nieznane rodzaje
/// zawsze czekają na człowieka; polecenia destrukcyjne także (gdy `confirm_destructive`).
/// Odczyt skilla (`load_skill`, `read_skill_file`): tylko czyta snapshot z biblioteki użytkownika, więc nie wymaga zgody w żadnym trybie.
pub fn is_skill_read(card: &CardInfo) -> bool {
    card.kind == "diagnostics" && serde_json::from_str::<serde_json::Value>(&card.script).ok()
        .and_then(|value| value["kind"].as_str().map(|kind| matches!(kind, "load_skill" | "read_skill_file" | "search_library" | "read_reference"))).unwrap_or(false)
}

/// Operacje pamięci w karcie diagnostycznej. Odczyt (`memory_search`, `memory_read`) i zapis (`memory_save`: w pętli autonomicznej zawsze szkic do
/// zatwierdzenia w widoku Pamięć, więc niczego nie zmienia za plecami użytkownika) są automatyczne. Usunięcie (`memory_forget`) czeka na człowieka.
fn memory_decision(card: &CardInfo) -> Option<Decision> {
    if card.kind != "diagnostics" { return None; }
    let value = serde_json::from_str::<serde_json::Value>(&card.script).ok()?;
    match value["kind"].as_str()? {
        "memory_search" | "memory_read" | "memory_save" => Some(Decision::Auto),
        "memory_forget" => Some(Decision::Human("usunięcie wpisu pamięci wymaga zgody człowieka")),
        _ => None,
    }
}

pub fn decide(settings: &Settings, card: &CardInfo) -> Decision {
    const TOGGLE_OFF: &str = "ten rodzaj akcji nie jest zatwierdzany automatycznie";
    if is_skill_read(card) { return Decision::Auto; }
    // Odczyty z udostępnionej karty (HTML, konsola, czekanie, przewijanie) niczego nie zmieniają, więc nie wymagają zgody w żadnym trybie.
    if card.kind == "browser" && crate::browser::parse_card(&card.script).is_some_and(|spec| crate::browser::is_read_only(&spec.action)) { return Decision::Auto; }
    if let Some(decision) = memory_decision(card) { return decision; }
    // Zapytania HTTP: GET/HEAD bez poświadczeń są odczytem (zależnie od przełącznika diagnostyki), reszta czeka na człowieka.
    if card.kind == "diagnostics" {
        if let Some(spec) = serde_json::from_str::<crate::diagnostics::Operation>(&card.script).ok().and_then(|operation| operation.http_spec()) {
            if let Some(reason) = crate::http_tool::needs_approval(&spec) { return Decision::Human(reason); }
        }
    }
    let shell = card.kind == "powershell" || card.kind.starts_with("terminal:") || card.kind == "ssh";
    if shell && settings.confirm_destructive && is_destructive(&card.script) { return Decision::Human("polecenie destrukcyjne"); }
    // Wyciek jest groźniejszy od usunięcia, gdy model wykonuje treść z sieci albo z plików (prompt injection): wysyłanie danych poza maszynę,
    // pobieranie i uruchamianie kodu oraz odczyt kluczy i poświadczeń też czekają na człowieka. Odczyty diagnostyczne ścieżek wrażliwych także.
    if settings.confirm_destructive && (shell || card.kind == "diagnostics") {
        if let Some(reason) = egress_reason(&card.script, shell) { return Decision::Human(reason); }
    }
    match card.kind.as_str() {
        "diagnostics" => if settings.auto_diagnostics { Decision::Auto } else { Decision::Human(TOGGLE_OFF) },
        "powershell" => if settings.auto_shell { Decision::Auto } else { Decision::Human(TOGGLE_OFF) },
        kind if kind.starts_with("terminal:") => if settings.auto_shell { Decision::Auto } else { Decision::Human(TOGGLE_OFF) },
        "ssh" => if settings.auto_ssh { Decision::Auto } else { Decision::Human(TOGGLE_OFF) },
        "browser" => if settings.auto_browser { Decision::Auto } else { Decision::Human(TOGGLE_OFF) },
        _ => Decision::Human("wymaga zgody człowieka"),
    }
}

/// Result references must be resolved in this conversation before automatic approval.
pub fn decide_with_state(state:&AppState,conv:&str,settings:&Settings,card:&CardInfo)->Decision {
    if card.kind=="diagnostics" {
        if let Some(decision)=crate::results::read_decision(state,conv,&card.script) {return decision;}
    }
    decide(settings,card)
}

fn recursive_flag(arg: &str) -> bool {
    arg.starts_with("--recursive") || arg.starts_with("-rec")
        || (arg.len() <= 5 && arg.starts_with('-') && !arg.starts_with("--") && arg.contains('r'))
}

/// Heurystyka poleceń, które trudno cofnąć (usuwanie rekurencyjne, formatowanie, wymuszony push, DROP, wyłączenie maszyny, wykonanie
/// tekstu przez `Invoke-Expression`…). Tekst jest rozbijany na segmenty (`; | & {} () %`, cudzysłowy usuwane, więc ciała bloków skryptów
/// i polecenia w `bash -c "…"` są analizowane), a polecenie jest szukane na każdej pozycji segmentu (`sudo -u root rm`, `FOO=1 rm`,
/// `timeout 5 rm`, `xargs rm`). Zawęża autonomię, ale nie jest piaskownicą: ostatecznie decyduje użytkownik, który włączył tryb.
pub fn is_destructive(script: &str) -> bool {
    let lower = script.to_lowercase();
    for needle in ["drop table", "drop database", "drop schema", "truncate table", "> /dev/sd", ">/dev/sd", "> /dev/nvme", ">/dev/nvme", "::delete("] {
        if lower.contains(needle) { return true; }
    }
    let flattened: String = lower.chars().map(|c| match c { '"' | '\'' => ' ', '{' | '}' | '(' | ')' | '`' | '%' => ';', other => other }).collect();
    for segment in flattened.split(|c| matches!(c, ';' | '|' | '&' | '\n' | '\r')) {
        let tokens: Vec<&str> = segment.split_whitespace().collect();
        for (index, first) in tokens.iter().enumerate() {
            let command = first.rsplit(['/', '\\']).next().unwrap_or(first);
            let command = command.strip_suffix(".exe").unwrap_or(command);
            let args = &tokens[index + 1..];
            let has = |word: &str| args.contains(&word);
            let cmd_recursive = args.iter().any(|a| *a == "/s" || a.starts_with("/s/"));
            let hit = match command {
                "rm" | "remove-item" | "ri" => args.iter().any(|a| recursive_flag(a)),
                // W PowerShellu to aliasy Remove-Item (-Recurse), w cmd.exe flaga /s.
                "rd" | "rmdir" | "del" | "erase" => cmd_recursive || args.iter().any(|a| recursive_flag(a)),
                "format-volume" | "diskpart" | "clear-disk" | "initialize-disk" | "remove-partition" | "shutdown" | "restart-computer"
                    | "stop-computer" | "reboot" | "halt" | "poweroff" | "invoke-expression" | "iex" => true,
                c if c.starts_with("mkfs") => true,
                "format" => args.iter().any(|a| a.contains(':')),
                "dd" => args.iter().any(|a| a.starts_with("of=/dev/")),
                "find" => has("-delete"),
                "rsync" => args.iter().any(|a| a.starts_with("--delete")),
                "git" => (has("push") && args.iter().any(|a| *a == "--force" || *a == "-f" || a.starts_with("--force-with-lease") || (a.starts_with('+') && a.len() > 1)))
                    || (has("reset") && has("--hard"))
                    || (has("clean") && args.iter().any(|a| *a == "--force" || (a.starts_with('-') && !a.starts_with("--") && a.contains('f')))),
                "reg" => args.first() == Some(&"delete"),
                "chmod" | "chown" | "chgrp" => args.iter().any(|a| recursive_flag(a)) && args.iter().any(|a| *a == "/" || *a == "/*"),
                _ => false,
            };
            if hit { return true; }
        }
    }
    false
}

const DOWNLOADERS: [&str; 7] = ["curl", "wget", "invoke-webrequest", "invoke-restmethod", "iwr", "irm", "fetch"];
const SHELLS: [&str; 12] = ["sh", "bash", "zsh", "dash", "ksh", "fish", "source", "eval", "iex", "invoke-expression", "powershell", "pwsh"];
const INTERPRETERS: [&str; 6] = ["python", "python3", "perl", "ruby", "node", "php"];
const WRAPPERS: [&str; 10] = ["sudo", "doas", "env", "nohup", "exec", "command", "time", "nice", "setsid", "stdbuf"];
/// Fragmenty tekstu świadczące o wysyłaniu danych (gniazda, SMTP, `requests.post`, klasy .NET), niezależnie od polecenia.
const EGRESS_NEEDLES: [&str; 11] = ["/dev/tcp/", "/dev/udp/", "requests.post", "requests.put", "smtplib", "socket.socket(", ".sendall(", "uploadfile(", "uploadstring(", "uploaddata(", "net.sockets.tcpclient"];

fn basename(token: &str) -> &str {
    let name = token.rsplit(['/', '\\']).next().unwrap_or(token);
    name.strip_suffix(".exe").unwrap_or(name)
}

/// Tekst z cudzysłowami zamienionymi na spacje i nawiasami, odwrotnym apostrofem oraz `%` jako separatorami (jak w `is_destructive`), z zachowaniem wielkości liter
/// (`curl -F` to wysyłanie formularza, `-f` to tylko „zawiedź cicho”).
fn flatten_keep_case(script: &str) -> String {
    script.chars().map(|c| match c { '"' | '\'' => ' ', '{' | '}' | '(' | ')' | '`' | '%' => ';', other => other }).collect::<String>().replace("||", ";")
}

/// Polecenie etapu potoku: pierwszy token po przypisaniach (`FOO=1`), opakowaniach (`sudo`, `env`, `timeout 5`) i ich flagach.
fn stage_command<'a>(tokens: &[&'a str]) -> Option<(&'a str, Vec<&'a str>)> {
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i];
        let lower = basename(token).to_lowercase();
        if token.contains('=') && !token.starts_with('-') && !token.contains('/') { i += 1; continue; }
        if WRAPPERS.contains(&lower.as_str()) {
            i += 1;
            while i < tokens.len() && tokens[i].starts_with('-') {
                let takes_value = matches!(tokens[i], "-u" | "-g" | "-h" | "-p" | "-r" | "-t" | "-C" | "-D" | "-U") && matches!(lower.as_str(), "sudo" | "doas");
                i += if takes_value { 2 } else { 1 };
            }
            continue;
        }
        if lower == "timeout" { i += 2; continue; }
        return Some((basename(token), tokens[i + 1..].to_vec()));
    }
    None
}

/// Pobranie z sieci i wykonanie: `curl … | sh`, `wget -O- … | bash`, `iwr … | iex`, `bash <(curl …)`, `eval "$(curl …)"`, `sh -c "$(wget …)"`.
fn downloads_and_runs(script: &str) -> bool {
    let flat = flatten_keep_case(script);
    for command in flat.split([';', '&', '\n', '\r']) {
        let stages: Vec<&str> = command.split('|').collect();
        let parsed: Vec<Option<(String, Vec<String>)>> = stages.iter().map(|stage| {
            let tokens: Vec<&str> = stage.split_whitespace().collect();
            stage_command(&tokens).map(|(c, a)| (c.to_lowercase(), a.iter().map(|s| s.to_lowercase()).collect()))
        }).collect();
        for (i, first) in parsed.iter().enumerate() {
            let Some((cmd, _)) = first else { continue };
            if !DOWNLOADERS.contains(&cmd.as_str()) { continue; }
            for later in parsed.iter().skip(i + 1).flatten() {
                let (runner, args) = later;
                let shell = SHELLS.contains(&runner.as_str());
                // Interpreter czytający skrypt ze standardowego wejścia (`python3`, `python3 -`) wykonuje pobrany tekst; `python -m json.tool` nie.
                let stdin_interpreter = INTERPRETERS.iter().any(|name| runner == name || runner.strip_prefix(name).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.')))
                    && args.iter().all(|a| a == "-");
                if shell || stdin_interpreter { return true; }
            }
        }
    }
    // Podstawienie procesu albo polecenia z pobraniem jako argument powłoki: `bash <(curl …)`, `eval "$(curl …)"`.
    let lower = script.to_lowercase();
    for opener in ["$(", "<(", "`"] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(opener) {
            let at = from + pos + opener.len();
            from = at;
            let after = lower[at..].trim_start();
            if !DOWNLOADERS.iter().any(|d| after.starts_with(d) && after[d.len()..].starts_with([' ', '\t'])) { continue; }
            let before: String = lower[..at - opener.len()].chars().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
            let words: Vec<&str> = before.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_').filter(|w| !w.is_empty()).collect();
            if words.iter().any(|w| SHELLS.contains(w) || INTERPRETERS.contains(w)) { return true; }
        }
    }
    false
}

/// Ścieżka (po zamianie `\` na `/`) wskazuje klucze, poświadczenia albo dane Quaestora.
fn sensitive_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|p| !p.is_empty()).collect();
    let Some(name) = parts.last().copied() else { return false };
    // Klucz publiczny (`id_rsa.pub`) jest do odczytu; reszta katalogów z kluczami i tokenami nie.
    if name.ends_with(".pub") { return false; }
    if parts.iter().any(|p| matches!(*p, ".ssh" | ".gnupg" | ".aws" | ".kube" | ".azure" | ".password-store")) { return true; }
    if parts.windows(2).any(|w| w == [".config", "gcloud"] || w == [".docker", "config.json"]) { return true; }
    if matches!(name, ".netrc" | "_netrc" | ".git-credentials" | ".npmrc" | ".pypirc" | "secret.key" | "credentials.json" | "ntds.dit")
        || (name == "shadow" && parts.contains(&"etc")) { return true; }
    if ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|key| name == *key || (name.starts_with(&format!("{key}.")) && !name.ends_with(".pub"))) { return true; }
    if [".pem", ".pfx", ".p12", ".ppk", ".key"].iter().any(|ext| name.ends_with(ext)) { return true; }
    if name == ".env" || (name.starts_with(".env.") && !matches!(name, ".env.example" | ".env.sample" | ".env.template" | ".env.dist")) { return true; }
    name.ends_with(".sqlite3") && (name.contains("quaestor") || name.contains("claudeproxytauri"))
}

fn touches_secrets(script: &str) -> bool {
    let normalized = script.replace('\\', "/");
    if normalized.to_lowercase().contains("-----begin") && normalized.to_lowercase().contains("private key") { return true; }
    normalized.split(|c: char| c.is_whitespace() || "\"'=;|&()<>,`:[]{}".contains(c)).any(sensitive_path)
}

/// Czy argument to zdalny cel kopiowania: `user@host:/ścieżka`, `host:ścieżka` (nie litera dysku) albo adres `ssh://`, `scp://`, `sftp://`, `rsync://`.
fn remote_target(arg: &str) -> bool {
    let lower = arg.to_lowercase();
    if ["ssh://", "scp://", "sftp://", "rsync://", "ftp://", "ftps://"].iter().any(|scheme| lower.starts_with(scheme)) { return true; }
    if arg.starts_with('-') { return false; }
    match arg.find(':') { Some(colon) => colon > 1 && !arg[..colon].contains(['/', '\\']), None => arg.contains('@') }
}

/// Polecenie, które wysyła dane poza maszynę (HTTP z treścią, `scp`, `nc`, poczta, `rclone`, publikacja paczek…).
fn uploads(script: &str) -> bool {
    let lower = script.to_lowercase();
    if EGRESS_NEEDLES.iter().any(|needle| lower.contains(needle)) { return true; }
    let flat = flatten_keep_case(script);
    for segment in flat.split([';', '&', '|', '\n', '\r']) {
        let tokens: Vec<&str> = segment.split_whitespace().collect();
        for (index, first) in tokens.iter().enumerate() {
            let command = basename(first).to_lowercase();
            let args = &tokens[index + 1..];
            let low: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
            let method_writes = |flag: &str| low.iter().enumerate().any(|(i, a)| {
                let value = if a == flag { low.get(i + 1).map(String::as_str) } else { a.strip_prefix(&format!("{flag}=")).or_else(|| a.strip_prefix(&format!("{flag}:"))).or_else(|| a.strip_prefix(flag).filter(|_| flag.len() == 2)) };
                value.is_some_and(|v| matches!(v, "post" | "put" | "patch" | "delete"))
            });
            let hit = match command.as_str() {
                "curl" => args.iter().any(|a| matches!(*a, "-d" | "-F" | "-T" | "--json" | "--upload-file" | "--form" | "--form-string")
                        || a.starts_with("--data") || a.starts_with("--form")
                        || (a.starts_with('-') && !a.starts_with("--") && a.len() <= 5 && a.chars().skip(1).any(|c| matches!(c, 'd' | 'F' | 'T'))))
                    || method_writes("-x") || method_writes("--request"),
                "wget" => low.iter().any(|a| a.starts_with("--post-") || a.starts_with("--body-")) || method_writes("--method"),
                "invoke-restmethod" | "invoke-webrequest" | "irm" | "iwr" => low.iter().any(|a| a == "-body" || a == "-infile" || a.starts_with("-body:")) || method_writes("-method"),
                "http" | "https" | "xh" => low.iter().any(|a| matches!(a.as_str(), "post" | "put" | "patch" | "delete")) || args.iter().any(|a| !a.starts_with('-') && !a.contains("://") && (a.contains('=') || a.contains(":=") || a.contains("@"))),
                "scp" | "rsync" => args.iter().any(|a| remote_target(a)),
                "nc" | "ncat" | "netcat" | "socat" | "telnet" | "ftp" | "tftp" | "sftp" | "sendmail" | "mail" | "mailx" | "mutt" | "msmtp" | "swaks" | "send-mailmessage" | "rclone" => true,
                "gsutil" => low.iter().any(|a| matches!(a.as_str(), "cp" | "rsync" | "mv")),
                "aws" => low.iter().any(|a| a == "s3") && low.iter().any(|a| matches!(a.as_str(), "cp" | "mv" | "sync")) && low.last().is_some_and(|a| a.starts_with("s3://")),
                "az" => low.windows(2).any(|w| w[0] == "blob" && w[1].starts_with("upload")),
                "docker" | "podman" => low.first().map(String::as_str) == Some("push"),
                "npm" | "pnpm" | "yarn" | "cargo" => low.first().map(String::as_str) == Some("publish"),
                "twine" => low.first().map(String::as_str) == Some("upload"),
                _ => false,
            };
            if hit { return true; }
        }
    }
    false
}

/// Powód, dla którego polecenie (`shell`) albo odczyt diagnostyczny wymaga człowieka mimo włączonej autonomii: pobiera i wykonuje kod z sieci,
/// czyta klucze i poświadczenia albo wysyła dane poza maszynę. `None`, gdy nic takiego nie widać. To heurystyka (nie piaskownica): nie wyłapie
/// ukrytych obejść, np. kodu z pliku pobranego w osobnym kroku, ale zamyka typowe drogi wycieku po wstrzykniętym prompcie.
pub fn egress_reason(script: &str, shell: bool) -> Option<&'static str> {
    if touches_secrets(script) { return Some("odczyt kluczy lub poświadczeń wymaga zgody człowieka"); }
    if !shell { return None; }
    if downloads_and_runs(script) { return Some("pobranie i uruchomienie kodu z sieci wymaga zgody człowieka"); }
    if uploads(script) { return Some("wysyłanie danych poza maszynę wymaga zgody człowieka"); }
    None
}

// ---- Budżet zadania ----

#[derive(Clone, Debug, PartialEq)]
pub enum Stop { Steps(u32), Minutes(u32), Cost(f64) }

/// Budżet jednego przebiegu pętli: liczony od chwili `start` (kroki = karty wykonane po starcie, koszt z `api_usage`).
#[derive(Clone)]
pub struct Budget { started: std::time::Instant, started_at: String, first_rowid: i64 }

pub const BUDGET_PREFIX: &str = "[BUDGET_EXHAUSTED]";

impl Budget {
    pub fn start(state: &AppState, conv: &str) -> Result<Budget, String> {
        let newest = state.with_read(|db| db.query_row("SELECT coalesce(max(rowid),0) FROM messages WHERE conversation_id=?1", [conv], |r| r.get::<_, i64>(0)))?;
        // Karty oczekujące w chwili startu (reszta wsadu po ręcznej zgodzie) należą do tego przebiegu i liczą się do budżetu.
        let oldest_pending: Option<i64> = state.with_read(|db| db.query_row("SELECT min(m.rowid) FROM tool_runs t JOIN messages m ON m.id=t.message_id WHERE t.conversation_id=?1 AND t.status='pending_approval'",
            [conv], |r| r.get(0)))?;
        let first_rowid = oldest_pending.map_or(newest, |rowid| (rowid - 1).min(newest));
        Ok(Budget { started: std::time::Instant::now(), started_at: crate::store::now(), first_rowid })
    }
    /// Kroki to karty wykonane (lub zakończone błędem) po starcie budżetu. Karta tylko zapisana ze wsadu (`pending_approval`) nie jest
    /// krokiem: inaczej wsad dłuższy niż limit wyczerpywał budżet przed wykonaniem i każde „kontynuuj” zatrzymywało się w tym samym miejscu.
    pub fn steps(&self, state: &AppState, conv: &str) -> Result<u32, String> {
        state.with_read(|db| db.query_row("SELECT count(*) FROM tool_runs t JOIN messages m ON m.id=t.message_id WHERE t.conversation_id=?1 AND m.rowid>?2 AND t.status NOT IN ('pending_approval','rejected')",
            params![conv, self.first_rowid], |r| r.get::<_, u32>(0)))
    }
    pub fn cost(&self, state: &AppState, conv: &str) -> Result<f64, String> {
        state.with_read(|db| db.query_row("SELECT coalesce(sum(cost_usd),0.0) FROM api_usage WHERE conversation_id=?1 AND started_at>=?2",
            params![conv, self.started_at], |r| r.get::<_, f64>(0)))
    }
    pub fn elapsed(&self) -> std::time::Duration { self.started.elapsed() }
    pub fn has_estimates(&self,state:&AppState,conv:&str)->Result<bool,String> {
        state.with_read(|db|db.query_row("SELECT EXISTS(SELECT 1 FROM api_usage WHERE conversation_id=?1 AND started_at>=?2 AND cost_source='estimated_openai' AND cost_usd IS NOT NULL)",params![conv,self.started_at],|r|r.get(0)))
    }
    /// Kolejność sprawdzania: kroki, minuty, koszt.
    pub fn check(&self, state: &AppState, conv: &str, settings: &Settings) -> Result<Option<Stop>, String> {
        if self.steps(state, conv)? >= settings.max_steps { return Ok(Some(Stop::Steps(settings.max_steps))); }
        if self.elapsed() >= std::time::Duration::from_secs(settings.max_minutes as u64 * 60) { return Ok(Some(Stop::Minutes(settings.max_minutes))); }
        if settings.max_cost_usd > 0.0 && self.cost(state, conv)? >= settings.max_cost_usd { return Ok(Some(Stop::Cost(settings.max_cost_usd))); }
        Ok(None)
    }
}

pub fn budget_message(stop: &Stop, progress: Option<String>) -> String {
    let reason = match stop {
        Stop::Steps(n) => format!("wykonano limit {n} kroków zadania"),
        Stop::Minutes(m) => format!("upłynął limit {m} min pracy nad zadaniem"),
        Stop::Cost(c) => format!("koszt zadania osiągnął limit {c:.2} USD"),
    };
    format!("{BUDGET_PREFIX} Zatrzymano pracę: {reason}. {}Napisz „kontynuuj”, aby otworzyć nowy budżet i dokończyć zadanie od tego miejsca (wyniki pozostają w historii).",
        progress.map(|p| format!("{p} ")).unwrap_or_default())
}

// ---- Podsumowanie zadania ----

fn end_name(end: &End) -> &'static str {
    match end { End::Final => "final", End::WaitingApproval(_) => "waiting_approval", End::Budget(_) => "budget", End::Stopped => "stopped", End::Cancelled => "cancelled" }
}

/// Wpis `technical_logs` (`autonomy`/`task_summary`) po zadaniu: do porównań historii tekstowej i natywnej oraz kosztów (kroki, tokeny
/// wejścia/wyjścia/cache, koszt, błędy narzędzi, powtórzenia, czas). Sumy z `api_usage` i kart od startu budżetu.
pub(crate) fn task_summary(state: &AppState, conv: &str, budget: &Budget, driven: &Driven) -> Result<(), String> {
    let (input, output, cache, cost): (i64, i64, i64, f64) = state.with_read(|db| db.query_row(
        "SELECT coalesce(sum(input_tokens),0),coalesce(sum(output_tokens),0),coalesce(sum(cache_read_tokens),0),coalesce(sum(cost_usd),0.0) FROM api_usage WHERE conversation_id=?1 AND started_at>=?2",
        params![conv, budget.started_at], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))))?;
    let errors: i64 = state.with_read(|db| db.query_row("SELECT count(*) FROM tool_runs t JOIN messages m ON m.id=t.message_id WHERE t.conversation_id=?1 AND m.rowid>?2 AND t.status='error'",
        params![conv, budget.first_rowid], |r| r.get(0)))?;
    let duplicates: i64 = state.with_read(|db| db.query_row("SELECT count(*) FROM messages WHERE conversation_id=?1 AND rowid>?2 AND role='system' AND content LIKE '[DUPLICATE_ACTION]%'",
        params![conv, budget.first_rowid], |r| r.get(0)))?;
    let format = if settings(state)?.native_history { "native" } else { "text" };
    state.log("info", "autonomy", "task_summary", end_name(&driven.end), Some(conv), json!({"history_format": format, "steps": driven.steps, "end": end_name(&driven.end),
        "input_tokens": input, "output_tokens": output, "cache_read_tokens": cache, "cost_usd": cost, "tool_errors": errors, "duplicates": duplicates, "elapsed_s": budget.elapsed().as_secs()}),
        "Podsumowanie zadania autonomicznego")
}

// ---- Poprawki odpowiedzi modelu ----

/// Wywołuje krok modelu; gdy odpowiedź narusza kontrakt narzędzi (`[INVALID_AGENT_RESPONSE]`, np. argument poza limitem), dopisuje modelowi
/// komunikat z powodem i ponawia, najwyżej `retries` razy. Pozostałe błędy (w tym anulowanie) wracają od razu.
pub(crate) async fn with_contract_retries<F, Fut>(state: &AppState, conv: &str, retries: u32, mut call: F) -> Result<(), String>
where F: FnMut() -> Fut, Fut: std::future::Future<Output = Result<(), String>> {
    let mut attempt = 0;
    loop {
        match call().await {
            Err(error) if error.starts_with("[INVALID_AGENT_RESPONSE]") && attempt < retries => {
                attempt += 1;
                let reason = error.split("kontraktu agenta (").nth(1).and_then(|rest| rest.split("). ").next()).unwrap_or("brak szczegółów");
                state.append(conv, "system", &format!("[BŁĄD ODPOWIEDZI] Twoja poprzednia odpowiedź nie spełniała kontraktu narzędzi ({reason}). Nic nie wykonano. Wywołaj dostępne narzędzie z kompletnymi, poprawnymi argumentami (zgodnie z limitami z opisu błędu) albo odpowiedz zwykłym tekstem. Nie łącz odpowiedzi końcowej (cpt_final) z innymi wywołaniami."), "success")?;
                let _ = state.log("warning", "agent", "contract_retry", "retry", Some(conv), json!({"attempt": attempt, "retries": retries}), "Poproszono model o poprawkę odpowiedzi");
            }
            result => return result,
        }
    }
}

// ---- Pętla autonomiczna ----

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum End { Final, WaitingApproval(String), Budget(Stop), Stopped, Cancelled }

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Driven { pub steps: u32, pub end: End }

/// Parametry kolejnego wywołania modelu w pętli (jak po ręcznym zatwierdzeniu karty).
pub(crate) struct ModelCall { pub step: i64, pub provider: Option<crate::openrouter::Provider>, pub cwd: String }

/// Rozmowa prowadzona przez lokalnego agenta (Claude Code, Codex) ma własną pętlę i zgody; tryb autonomiczny Quaestora jej nie dotyczy.
fn local_agent_conversation(state: &AppState, conv: &str) -> bool { state.provider(conv).map(|p| matches!(p.as_str(), "claude_code" | "codex")).unwrap_or(false) }

pub(crate) fn should_drive(state: &AppState, conv: &str, local: bool) -> bool { local && !local_agent_conversation(state, conv) && enabled(state, conv).unwrap_or(false) }

/// Najstarsza karta oczekująca na zgodę: polecenie, diagnostyka, SSH, przeglądarka, zlecenie albo zmiana konfiguracji.
pub(crate) fn pending_card(state: &AppState, conv: &str) -> Result<Option<(String, CardInfo)>, String> {
    let tool = state.with_read(|db| db.query_row("SELECT id,kind,script FROM tool_runs WHERE conversation_id=?1 AND status='pending_approval' ORDER BY created_at,rowid LIMIT 1",
        [conv], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).optional())?;
    // Polityka zgód ocenia to, co faktycznie się wykona: oryginał z pamięci (`redaction::stash_original`), a nie wersję zamaskowaną z bazy.
    // Bez oryginału (po restarcie) zostaje wersja z bazy; taka karta i tak nie wykona się ze znacznikiem [… UKRYTY] (core::execute_card).
    if let Some((id, kind, script)) = tool { let script = crate::redaction::peek_original(&id).unwrap_or(script); return Ok(Some((id, CardInfo { kind, script }))); }
    let app = state.with_read(|db| db.query_row("SELECT id FROM app_actions WHERE conversation_id=?1 AND status='pending_approval' LIMIT 1", [conv], |r| r.get::<_, String>(0)).optional())?;
    Ok(app.map(|id| (id, CardInfo { kind: "app_config".into(), script: String::new() })))
}

/// Pętla: wykonuje oczekującą kartę (jeśli polityka pozwala), pyta model o następny krok i powtarza, aż model da odpowiedź
/// końcową, skończy się budżet, karta będzie wymagała człowieka, narzędzia zawiodą `max_consecutive_failures` razy albo użytkownik
/// kliknie Zatrzymaj. Pierwszy krok modelu wykonał wywołujący (`core::continue_turn`), więc pętla zaczyna od jego propozycji.
pub(crate) async fn drive_with<F, Fut>(state: Arc<AppState>, conv: &str, cancel: Arc<AtomicBool>, budget: Budget, mut model_step: F) -> Result<Driven, String>
where F: FnMut(ModelCall) -> Fut, Fut: std::future::Future<Output = Result<(), String>> {
    let settings = settings(&state)?;
    let done = |state: &AppState, end: End| -> Result<Driven, String> { Ok(Driven { steps: budget.steps(state, conv)?, end }) };
    loop {
        if cancel.load(Ordering::SeqCst) { return done(&state, End::Cancelled); }
        let Some((card_id, info)) = pending_card(&state, conv)? else { return done(&state, End::Final) };
        if let Decision::Human(reason) = decide_with_state(&state,conv,&settings,&info) { return done(&state, End::WaitingApproval(reason.to_string())); }
        let proposed_by: Option<String> = state.with_read(|db| db.query_row("SELECT mp.provider FROM tool_runs t LEFT JOIN message_provider mp ON mp.message_id=t.message_id WHERE t.id=?1", [&card_id], |r| r.get(0)).optional())?.flatten();
        let remaining=std::time::Duration::from_secs(settings.max_minutes as u64*60).saturating_sub(budget.elapsed());
        let call = match crate::process_watch::TASK_TIME_LEFT.scope(remaining,crate::core::execute_card(&state, &card_id, &cancel)).await {
            Ok(crate::core::StepOutcome::Stop) => {
                if crate::stage_plan::pending(&state,conv)? && !cancel.load(Ordering::SeqCst) {
                    if let Some(stop)=budget.check(&state,conv,&settings)? {crate::stage_plan::stop_conversation(&state,conv,"Wyczerpano budżet zadania.")?;return done(&state,End::Budget(stop));}
                    continue;
                }
                return done(&state, End::Stopped);
            },
            Ok(crate::core::StepOutcome::Continue { provider, cwd, step, .. }) => ModelCall { step, provider, cwd },
            Err(error) => {
                // Błąd narzędzia (np. odczyt nieistniejącego folderu) wraca do modelu i liczy się do limitu; inne błędy kończą pętlę.
                let (status, step, cwd): (String, i64, String) = state.with_read(|db| db.query_row("SELECT status,step,working_directory FROM tool_runs WHERE id=?1", [&card_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))))?;
                if status != "error" { return Err(error); }
                let failures = crate::core::consecutive_failures(&state, conv)?;
                let limit = crate::core::failed_steps_limit(&state);
                if failures >= limit {
                    state.append(conv, "system", &crate::core::tool_failed_text(&state, conv, failures)?, "error")?;
                    let _ = state.log("warning", "agent", "execution", "stopped", Some(conv), json!({"consecutive_failures": failures}), "Zatrzymano pracę po kolejnych błędach narzędzia");
                    return done(&state, End::Stopped);
                }
                let detail: String = crate::store::redact(&error).chars().take(400).collect();
                state.append(conv, "system", &format!("{} Szczegóły błędu: {detail}", crate::core::tool_error_notice(None, failures, limit)), "success")?;
                ModelCall { step, provider: crate::core::continuation_provider(&state, conv, proposed_by.as_deref())?, cwd }
            }
        };
        let steps = budget.steps(&state, conv)?;
        let _ = crate::task_events::publish(&state, &crate::reliability::task_id(), Some(conv), "autonomy.step", "running",
            json!({"step": steps, "max_steps": settings.max_steps, "max_minutes": settings.max_minutes, "elapsed_s": budget.elapsed().as_secs(),
                "cost_usd": budget.cost(&state, conv).unwrap_or(0.0), "cost_estimated":budget.has_estimates(&state,conv).unwrap_or(false), "max_cost_usd": settings.max_cost_usd}));
        if cancel.load(Ordering::SeqCst) { return done(&state, End::Cancelled); }
        if let Some(stop) = budget.check(&state, conv, &settings)? {
            state.append(conv, "system", &budget_message(&stop, crate::core::turn_progress(&state, conv)?), "error")?;
            let _ = state.log("warning", "agent", "autonomy", "budget_exhausted", Some(conv), json!({"steps": steps}), "Wyczerpano budżet zadania");
            return done(&state, End::Budget(stop));
        }
        // Kilka kart z jednej odpowiedzi modelu: najpierw cały wsad, dopiero potem następny krok modelu.
        if pending_card(&state, conv)?.is_some() { continue; }
        model_step(call).await?;
    }
}

// ---- Zapytanie tekstowe do modelu (kompresja kontekstu, wnioski) ----

/// Jedno zapytanie bez historii i narzędzi do dostawcy rozmowy: OpenAI/OpenRouter (`model` nadpisuje model z ustawień) albo AI Proxy (`provider=None`).
pub(crate) async fn ask_plain(state: &AppState, conv: &str, provider: Option<crate::openrouter::Provider>, cancel: Arc<AtomicBool>, request: crate::openrouter::TextRequest<'_>) -> Result<String, String> {
    let crate::openrouter::TextRequest { purpose, system, prompt, .. } = request;
    match provider {
        Some(provider) => crate::openrouter::ask_text_as(state, conv, provider, cancel, request).await.map(|(text, _)| text),
        None => {
            let data = crate::core::request(state, "/ask", json!({"prompt": prompt, "system": system, "tools": [], "max_turns": 1, "timeout_ms": 60000, "label": "Quaestor-autonomy"}),
                Some(conv), cancel, purpose, None).await?;
            data["text"].as_str().filter(|text| !text.trim().is_empty()).map(str::to_string).ok_or_else(|| "AI Proxy nie zwrócił tekstu.".to_string())
        }
    }
}

// ---- Wznawianie po restarcie ----

/// Zadania do wznowienia: przerwane w trakcie pracy (znacznik z `task_runtime::recover`), w rozmowie lokalnej z włączonym trybem
/// autonomicznym, nie starsze niż `auto_resume_max_age_minutes`. Znaczniki są czyszczone zawsze, więc zadanie wznawia się najwyżej raz.
pub(crate) fn take_resume_candidates(state: &AppState) -> Result<Vec<(String, String)>, String> {
    let settings = settings(state)?;
    let rows: Vec<(String, String, String, String)> = state.with_read(|db| {
        let mut stmt = db.prepare("SELECT t.id,t.conversation_id,t.resume_from,c.mode FROM runtime_tasks t JOIN conversations c ON c.id=t.conversation_id
            WHERE t.resume_from IS NOT NULL AND t.mode='foreground' ORDER BY t.resume_from")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect();
        rows
    })?;
    state.with_db(|db| db.execute("UPDATE runtime_tasks SET resume_from=NULL WHERE resume_from IS NOT NULL", []))?;
    if !settings.auto_resume { return Ok(Vec::new()); }
    let cutoff = (chrono::Utc::now() - chrono::Duration::minutes(settings.auto_resume_max_age_minutes as i64)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut result: Vec<(String, String)> = Vec::new();
    for (task, conv, since, mode) in rows {
        if mode != "local" || since < cutoff || local_agent_conversation(state, &conv) || !enabled(state, &conv)? { continue; }
        result.retain(|(_, existing)| *existing != conv);
        result.push((task, conv));
    }
    Ok(result)
}

/// Wiadomość systemowa dla modelu po wznowieniu: co było zrobione i czego nie powtarzać.
pub(crate) fn resume_note(state: &AppState, conv: &str) -> Result<String, String> {
    let progress = crate::core::turn_progress(state, conv)?.unwrap_or_default();
    Ok(format!("[WZNOWIENIE PO RESTARCIE] Aplikacja została uruchomiona ponownie w trakcie pracy nad zadaniem. Kontynuuj od miejsca przerwania i nie powtarzaj kroków już wykonanych (ich wyniki są w historii). \
        Karty o statusie „interrupted” przerwano w trakcie wykonania: sprawdź ich skutek, zanim je ponowisz. {progress}").trim().to_string())
}

pub(crate) async fn resume_interrupted_with<F, Fut>(state: Arc<AppState>, run: F)
where F: Fn(Arc<AppState>, String) -> Fut, Fut: std::future::Future<Output = Result<(), String>> {
    let candidates = match take_resume_candidates(&state) { Ok(list) => list, Err(error) => { let _ = state.log("warning", "agent", "resume", "error", None, json!({}), &error); return; } };
    for (task, conv) in candidates {
        let result = run(state.clone(), conv.clone()).await;
        let (status, message) = match &result { Ok(()) => ("success", "Wznowiono zadanie po restarcie".to_string()), Err(error) => ("error", error.clone()) };
        let _ = state.log(if result.is_ok() { "info" } else { "warning" }, "agent", "resume", status, Some(&conv), json!({"task_id": task}), &message);
    }
}

/// Wywoływane po starcie aplikacji.
pub(crate) async fn resume_interrupted(state: Arc<AppState>) {
    resume_interrupted_with(state, |state, conv| async move { crate::core::resume_after_restart(state, &conv).await }).await;
}

#[tauri::command]
pub fn reset_autonomy_settings(state: tauri::State<'_, std::sync::Arc<AppState>>) -> Result<Settings, String> { reset_settings(&state) }
#[tauri::command]
pub fn autonomy_settings(state: tauri::State<'_, std::sync::Arc<AppState>>) -> Result<Settings, String> { settings(&state) }
#[tauri::command]
pub fn save_autonomy_settings(state: tauri::State<'_, std::sync::Arc<AppState>>, settings: Settings) -> Result<Settings, String> { save_settings(&state, settings) }
#[tauri::command]
pub fn set_conversation_autonomy(state: tauri::State<'_, std::sync::Arc<AppState>>, id: String, enabled: bool) -> Result<(), String> { set_enabled(&state, &id, enabled) }

#[cfg(test)]
mod tests;
