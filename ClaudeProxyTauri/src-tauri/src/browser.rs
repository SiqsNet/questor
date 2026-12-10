use crate::{runner::RunOutput, store::{id, redact, AppState}};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, process::Stdio, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use tauri::State;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Mutex,
};

#[derive(Default)]
pub struct BrowserSession {
    process: Mutex<Option<BrowserProcess>>,
    shared: std::sync::Mutex<Option<Grant>>,
}
impl BrowserSession {
    pub fn has_process(&self) -> bool { self.process.try_lock().map_or(true, |process| process.is_some()) }
}

struct Grant {
    conversation: String,
    token: String,
    origin: String,
    targets: Vec<BrowserTarget>,
}

#[derive(Clone, Deserialize, Serialize)]
struct BrowserTarget {
    id: String,
    label: String,
    destination: Option<String>,
    /// link, button, input, textarea, select, checkbox, radio, file albo password (wpisywać wolno tylko w input, textarea i select).
    #[serde(default)]
    kind: String,
    /// Bieżąca wartość pola (bez haseł i pól z tokenami).
    #[serde(default)]
    value: Option<String>,
}

struct BrowserProcess {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

#[derive(Deserialize, Serialize)]
pub struct BrowserSnapshot {
    title: String,
    url: String,
    text: String,
    truncated: bool,
    #[serde(default)]
    elements: Vec<BrowserTarget>,
    #[serde(default)]
    first_link_id: Option<String>,
}

impl BrowserProcess {
    fn start(profile: PathBuf) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|_| "Nie można ustalić folderu aplikacji.")?;
        let exe_dir = exe.parent().ok_or("Brak folderu aplikacji.")?;
        #[cfg(windows)]
        let (runtime, node) = { let runtime = exe_dir.join("browser-runtime"); let node = runtime.join("node.exe"); (runtime, node) };
        // Linux: pakiet .deb kładzie zasoby w /usr/lib/Quaestor; Node pochodzi z systemu (pakiet nodejs).
        #[cfg(not(windows))]
        let (runtime, node) = {
            let runtime = [exe_dir.join("browser-runtime"), exe_dir.join("../lib/Quaestor/browser-runtime")]
                .into_iter().find(|dir| dir.join("browser.cjs").is_file()).unwrap_or_else(|| exe_dir.join("browser-runtime"));
            let node = [runtime.join("node"), PathBuf::from("/usr/bin/node"), PathBuf::from("/usr/local/bin/node")]
                .into_iter().find(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("/usr/bin/node"));
            (runtime, node)
        };
        let script = runtime.join("browser.cjs");
        if !node.is_file() || !script.is_file() {
            return Err(if cfg!(windows) { "Brakuje folderu browser-runtime obok Quaestor.exe." }
                else { "Brakuje modułu przeglądarki lub Node.js (zainstaluj pakiet nodejs)." }.into());
        }
        let mut command = Command::new(node);
        command.arg(script).arg(profile)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .env_clear().kill_on_drop(true);
        for key in ["SystemRoot", "WINDIR", "USERPROFILE", "LOCALAPPDATA", "APPDATA",
            "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA", "TEMP", "TMP", "PATH",
            "HOME", "USER", "LANG", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
            if let Some(value) = std::env::var_os(key) { command.env(key, value); }
        }
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        let mut child = command.spawn().map_err(|_| "Nie można uruchomić modułu przeglądarki.")?;
        let input = child.stdin.take().ok_or("Brak kanału wejściowego przeglądarki.")?;
        let output = BufReader::new(child.stdout.take().ok_or("Brak kanału wyjściowego przeglądarki.")?);
        Ok(Self { child, input, output })
    }

    async fn request(&mut self, message: Value) -> Result<Value, String> {
        let mut line = message.to_string();
        line.push('\n');
        self.input.write_all(line.as_bytes()).await.map_err(|_| "Moduł przeglądarki jest niedostępny.")?;
        let mut reply = String::new();
        if self.output.read_line(&mut reply).await.map_err(|_| "Nie można odczytać odpowiedzi przeglądarki.")? == 0 {
            return Err("Moduł przeglądarki zakończył pracę.".into());
        }
        serde_json::from_str(&reply).map_err(|_| "Niepoprawna odpowiedź modułu przeglądarki.".into())
    }
}

impl BrowserSession {
    async fn request(&self, profile: PathBuf, action: &str, message: Value) -> Result<Value, String> {
        let mut slot = self.process.lock().await;
        if slot.is_none() && action == "open" { *slot = Some(BrowserProcess::start(profile)?); }
        let process = slot.as_mut().ok_or("Najpierw otwórz przeglądarkę.")?;
        match tokio::time::timeout(Duration::from_secs(28), process.request(message)).await {
            Ok(Ok(reply)) if reply["ok"] == true => Ok(reply["result"].clone()),
            Ok(Ok(reply)) => Err(redact(reply["error"].as_str().unwrap_or("Operacja przeglądarki nie powiodła się."))),
            Ok(Err(error)) => { slot.take(); Err(error) }
            Err(_) => { slot.take(); Err("Moduł przeglądarki przekroczył limit czasu. Otwórz okno ponownie.".into()) }
        }
    }

    fn clear_share(&self) {
        if let Ok(mut grant)=self.shared.lock() { grant.take(); }
    }

    pub fn clear_conversation(&self,conversation:&str) {
        if let Ok(mut grant)=self.shared.lock() {if grant.as_ref().is_some_and(|g|g.conversation==conversation){grant.take();}}
    }

    fn token(&self, conversation: &str) -> Option<String> {
        self.shared.lock().ok()?.as_ref().filter(|grant| grant.conversation==conversation).map(|grant| grant.token.clone())
    }

    pub fn target(&self, conversation: &str, id: &str) -> Option<(String, String)> {
        let lock=self.shared.lock().ok()?;
        let grant=lock.as_ref().filter(|grant| grant.conversation==conversation)?;
        let target=grant.targets.iter().find(|target| target.id==id)?;
        let destination=target.destination.as_deref().unwrap_or(&grant.origin);
        Some((grant.token.clone(),format!("{} · {}",target.label,destination)))
    }

    pub async fn close(&self) {
        self.clear_share();
        let Some(mut process) = self.process.lock().await.take() else { return; };
        let _ = process.input.write_all(b"{\"action\":\"close\"}\n").await;
        drop(process.input);
        if tokio::time::timeout(Duration::from_secs(3), process.child.wait()).await.is_err() {
            let _ = process.child.kill().await;
        }
    }
}

fn profile(state: &AppState) -> Result<PathBuf, String> {
    Ok(std::path::Path::new(&state.db_path).parent().ok_or("Brak folderu danych aplikacji.")?.join("BrowserProfile"))
}

fn log(state: &AppState, action: &str, ok: bool) {
    let _ = state.log(if ok {"info"} else {"warn"}, "browser", action, if ok {"success"} else {"error"},
        None, json!({}), "Operacja w lokalnej przeglądarce");
}

type S<'a> = State<'a, Arc<AppState>>;

#[tauri::command]
pub async fn browser_open(state: S<'_>, url: String) -> Result<(), String> {
    if url.len() > 4096 { return Err("Adres strony jest zbyt długi.".into()); }
    state.browser.clear_share();
    state.emit("browser_revoked",json!(null));
    let result = state.browser.request(profile(&state)?, "open", json!({"action":"open","url":url.trim()})).await.map(|_| ());
    log(&state, "open", result.is_ok());
    result
}

#[tauri::command]
pub async fn browser_read(state: S<'_>) -> Result<BrowserSnapshot, String> {
    let result = state.browser.request(profile(&state)?, "read", json!({"action":"read"})).await.and_then(decode_snapshot).map(|snapshot| scrub_snapshot(&state, snapshot));
    log(&state, "read", result.is_ok());
    result
}

#[tauri::command]
pub async fn browser_close(state: S<'_>) -> Result<(), String> {
    state.browser.close().await;
    state.emit("browser_revoked",json!(null));
    log(&state, "close", true);
    Ok(())
}

fn decode_snapshot(value: Value) -> Result<BrowserSnapshot, String> {
    let mut snapshot: BrowserSnapshot = serde_json::from_value(value).map_err(|_| "Brak treści strony.")?;
    snapshot.title = redact(&snapshot.title);
    snapshot.url = redact(&snapshot.url);
    snapshot.text = redact(&snapshot.text);
    for target in &mut snapshot.elements { target.label = redact(&target.label); target.value = target.value.as_deref().map(redact); }
    if snapshot.text.trim().is_empty() && snapshot.elements.is_empty() {
        return Err("Na karcie nie znaleziono widocznej treści.".into());
    }
    Ok(snapshot)
}

/// Wartości sekretów z sejfu nie mogą wrócić do modelu ani do interfejsu w odczycie karty (pole z wpisanym tokenem, strona odbijająca dane).
fn scrub_snapshot(state: &AppState, mut snapshot: BrowserSnapshot) -> BrowserSnapshot {
    snapshot.text = crate::vault::scrub(state, &snapshot.text);
    snapshot.title = crate::vault::scrub(state, &snapshot.title);
    for target in &mut snapshot.elements {
        target.label = crate::vault::scrub(state, &target.label);
        target.value = target.value.as_deref().map(|value| crate::vault::scrub(state, value));
    }
    snapshot
}

#[tauri::command]
pub async fn browser_share(state: S<'_>, conversation_id: Option<String>) -> Result<(), String> {
    if state.active.lock().map_err(|_| "Blokada zadania")?.is_some() {
        return Err("Poczekaj na zakończenie bieżącej tury lub użyj Stop.".into());
    }
    if let Some(conversation) = conversation_id {
        let valid=state.with_db(|db|db.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=0)",
            [&conversation],|row|row.get::<_,bool>(0)))?;
        if !valid { return Err("Wybierz aktywną rozmowę.".into()); }
        let token=id();
        let scope=state.browser.request(profile(&state)?, "share", json!({"action":"share","token":token})).await?;
        let origin=scope["origin"].as_str().ok_or("Brak domeny udostępnionej karty.")?.to_string();
        *state.browser.shared.lock().map_err(|_| "Blokada udostępnienia karty")? =
            Some(Grant { conversation, token, origin, targets: Vec::new() });
        log(&state,"share",true);
    } else {
        state.browser.clear_share();
        let _=state.browser.request(profile(&state)?, "revoke", json!({"action":"revoke"})).await;
        state.emit("browser_revoked",json!(null));
    }
    Ok(())
}

pub fn shared(state: &AppState, conversation: &str) -> bool {
    state.browser.token(conversation).is_some()
}

pub async fn context(state: &AppState, conversation: &str) -> Result<Option<String>,String> {
    let Some(token)=state.browser.token(conversation) else { return Ok(None); };
    let result=state.browser.request(profile(state)?, "read", json!({"action":"read","token":token})).await
        .and_then(decode_snapshot).map(|snapshot| scrub_snapshot(state, snapshot));
    log(state,"agent_read",result.is_ok());
    match result {
        Ok(snapshot) => {
            let mut lock=state.browser.shared.lock().map_err(|_| "Blokada udostępnienia karty")?;
            if let Some(grant)=lock.as_mut().filter(|grant|grant.token==token) {
                grant.targets=snapshot.elements.clone();
                return Ok(Some(serde_json::to_string(&snapshot).map_err(|_| "Nie można zapisać odczytu karty.")?));
            }
            Ok(None)
        }
        Err(error) => {
            state.browser.clear_share();
            let _=state.browser.request(profile(state)?, "revoke", json!({"action":"revoke"})).await;
            state.emit("browser_revoked",json!(null));
            Err(error)
        }
    }
}

/// Akcje poza kliknięciem, wykonywane w udostępnionej karcie. Pola, które nie są używane przez daną akcję, zostają puste (schemat narzędzia jest ścisły).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct ActionSpec {
    pub action: String,
    #[serde(default)] pub element_id: String,
    #[serde(default)] pub text: String,
    #[serde(default)] pub key: String,
    #[serde(default)] pub url: String,
    #[serde(default)] pub selector: String,
    #[serde(default)] pub amount: i64,
}

const ACTIONS: [&str; 7] = ["type", "press", "scroll", "goto", "wait", "read_html", "console"];
const KEYS: [&str; 22] = ["Enter", "Tab", "Escape", "Backspace", "Delete", "Space", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "PageUp", "PageDown", "Home", "End",
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8"];

/// Odczyty bez zmian na stronie: wykonują się bez karty zgody w obrębie udostępnionej karty (polityka zgód: `autonomy::decide`).
pub fn is_read_only(action: &str) -> bool { matches!(action, "read_html" | "console" | "wait" | "scroll") }

/// Czy pierwsza linia skryptu karty to akcja przeglądarki (JSON), a nie identyfikator elementu do kliknięcia.
pub fn parse_card(script: &str) -> Option<ActionSpec> {
    let first = script.lines().next()?;
    if !first.starts_with('{') { return None; }
    serde_json::from_str(first).ok()
}

/// Sprawdza akcję względem udostępnionej karty rozmowy i zwraca (token udostępnienia, skrypt karty: linia JSON, potem opis dla człowieka).
pub fn plan(state: &AppState, conversation: &str, spec: &ActionSpec) -> Result<(String, String), String> {
    if !ACTIONS.contains(&spec.action.as_str()) { return Err("Nieznana akcja przeglądarki.".into()); }
    let lock = state.browser.shared.lock().map_err(|_| "Blokada udostępnienia karty")?;
    let grant = lock.as_ref().filter(|grant| grant.conversation == conversation).ok_or("Udostępnienie karty wygasło.")?;
    let target = if spec.element_id.trim().is_empty() { None } else {
        Some(grant.targets.iter().find(|target| target.id == spec.element_id).ok_or("Element karty jest nieaktualny. Odczytaj kartę ponownie.")?)
    };
    let label = match spec.action.as_str() {
        "type" => {
            let target = target.ok_or("Wpisywanie wymaga elementu z bieżącego odczytu (element_id).")?;
            // Sejf poświadczeń: odwołanie {{secret:nazwa…}} musi dotyczyć domeny udostępnionej karty; do pola hasła wolno wpisać wyłącznie takie odwołanie.
            if spec.text.contains("{{secret:") { crate::vault::check(state, &spec.text, &grant.origin)?; }
            if target.kind == "password" && !crate::vault::is_single_reference(&spec.text) {
                return Err("To pole hasła. Wpisz w nim wyłącznie odwołanie do sejfu poświadczeń, np. {{secret:nazwa.password}}; haseł podanych wprost model nie wpisuje (zapisz poświadczenie w Ustawienia → Sejf poświadczeń albo zaloguj się sam).".into());
            }
            if !matches!(target.kind.as_str(), "input" | "textarea" | "select" | "password") { return Err("Do tego elementu użyj kliknięcia, nie wpisywania.".into()); }
            if spec.text.chars().count() > 2000 { return Err("Tekst do wpisania ma najwyżej 2000 znaków.".into()); }
            let shown: String = spec.text.chars().take(80).collect();
            format!("Wpisz tekst „{shown}” w polu „{}”", target.label)
        }
        "press" => {
            if !KEYS.contains(&spec.key.as_str()) { return Err("Niedozwolony klawisz (dozwolone: Enter, Tab, Escape, strzałki, PageUp/Down, Home, End, Backspace, Delete, Space, F1–F8).".into()); }
            match target { Some(target) => format!("Naciśnij {} w polu „{}”", spec.key, target.label), None => format!("Naciśnij klawisz {}", spec.key) }
        }
        "scroll" => {
            if !matches!(spec.text.as_str(), "up" | "down" | "top" | "bottom") { return Err("Przewijanie: podaj text = up, down, top albo bottom.".into()); }
            if !(0..=5000).contains(&spec.amount) { return Err("Przewijanie: amount to 0–5000 pikseli.".into()); }
            format!("Przewiń: {}", spec.text)
        }
        "goto" => {
            if spec.url.len() > 2000 { return Err("Adres jest zbyt długi.".into()); }
            let url = reqwest::Url::parse(&spec.url).map_err(|_| "Podaj pełny adres HTTP lub HTTPS.")?;
            if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() { return Err("Podaj adres HTTP lub HTTPS bez danych logowania.".into()); }
            if url.origin().ascii_serialization() != grant.origin { return Err("Adres jest poza udostępnioną domeną. Użytkownik musi najpierw otworzyć i udostępnić kartę tej domeny.".into()); }
            format!("Otwórz {}", spec.url)
        }
        "wait" => {
            if spec.selector.len() > 200 || spec.text.len() > 200 { return Err("Selektor i tekst oczekiwania mają najwyżej 200 znaków.".into()); }
            if !(0..=15000).contains(&spec.amount) { return Err("Oczekiwanie: amount to 0–15000 ms.".into()); }
            if spec.selector.is_empty() && spec.text.is_empty() && spec.amount == 0 { return Err("Podaj selector, text albo amount (ms).".into()); }
            let what = if !spec.selector.is_empty() { spec.selector.clone() } else if !spec.text.is_empty() { format!("tekst „{}”", spec.text) } else { format!("{} ms", spec.amount) };
            format!("Poczekaj na: {what}")
        }
        "read_html" => {
            if spec.selector.len() > 200 { return Err("Selektor ma najwyżej 200 znaków.".into()); }
            format!("Odczytaj HTML: {}", if spec.selector.is_empty() { "cała strona" } else { spec.selector.as_str() })
        }
        _ => "Odczytaj konsolę przeglądarki".to_string(),
    };
    let mut object = serde_json::to_value(spec).map_err(|e| e.to_string())?;
    if let Some(map) = object.as_object_mut() { map.retain(|_, value| !(value.as_str().is_some_and(str::is_empty) || value.as_i64() == Some(0))); }
    Ok((grant.token.clone(), format!("{object}\n{label}")))
}

/// Wykonanie zatwierdzonej karty przeglądarki: akcja (JSON w pierwszej linii) albo kliknięcie elementu (identyfikator w pierwszej linii).
pub async fn run_card(state: &AppState, conversation: &str, token: &str, script: &str, cancel: &AtomicBool) -> Result<RunOutput, String> {
    match parse_card(script) {
        Some(spec) => act(state, conversation, token, &spec, cancel).await,
        None => click(state, conversation, token, script.lines().next().unwrap_or_default(), cancel).await,
    }
}

pub async fn act(state: &AppState, conversation: &str, token: &str, spec: &ActionSpec, cancel: &AtomicBool) -> Result<RunOutput, String> {
    if cancel.load(Ordering::SeqCst) { return Err("Anulowano akcję przeglądarki.".into()); }
    {
        let lock = state.browser.shared.lock().map_err(|_| "Blokada udostępnienia karty")?;
        lock.as_ref().filter(|grant| grant.conversation == conversation && grant.token == token).ok_or("Udostępnienie karty wygasło.")?;
    }
    let started = Instant::now();
    // Odwołania do sejfu podstawiamy dopiero tutaj (domena musi być identyczna z domeną udostępnionej karty); do modułu przeglądarki idzie wartość i znacznik `secret`.
    let origin = state.browser.shared.lock().map_err(|_| "Blokada udostępnienia karty")?.as_ref().map(|grant| grant.origin.clone()).unwrap_or_default();
    let resolved = if spec.action == "type" { crate::vault::resolve(state, &spec.text, &origin)? } else { crate::vault::Resolved { text: spec.text.clone(), secrets: vec![] } };
    let message = json!({"action":"act","token":token,"kind":spec.action,"id":if spec.element_id.is_empty() { Value::Null } else { json!(spec.element_id) },
        "text":resolved.text,"secret":!resolved.secrets.is_empty(),"key":spec.key,"url":spec.url,"selector":spec.selector,"amount":spec.amount});
    let result = state.browser.request(profile(state)?, "act", message).await?;
    let mut text = crate::vault::scrub(state, &redact(result["message"].as_str().unwrap_or("Wykonano.")));
    if text.len() > 24_000 { text = text.chars().take(24_000).collect::<String>() + "\n[… obcięto]"; }
    log(state, "act", true);
    Ok(RunOutput { stdout: text, stderr: String::new(), exit_code: Some(0), status: "success".into(), duration_ms: started.elapsed().as_millis() as u64 })
}

pub async fn click(state: &AppState, conversation: &str, token: &str, id: &str, cancel: &AtomicBool) -> Result<RunOutput,String> {
    if cancel.load(Ordering::SeqCst) { return Err("Anulowano kliknięcie.".into()); }
    let external={
        let lock=state.browser.shared.lock().map_err(|_| "Blokada udostępnienia karty")?;
        let grant=lock.as_ref().filter(|grant|grant.conversation==conversation && grant.token==token)
            .ok_or("Udostępnienie karty wygasło.")?;
        let target=grant.targets.iter().find(|target|target.id==id).ok_or("Element karty wygasł.")?;
        target.destination.as_deref().is_some_and(|origin|origin!=grant.origin)
    };
    let started=Instant::now();
    let result=state.browser.request(profile(state)?, "click", json!({"action":"click","token":token,"id":id})).await;
    if external {
        state.browser.clear_share();
        state.emit("browser_revoked",json!(null));
    }
    let result=result?;
    let message=if result["external"]==true {
        "Kliknięto zatwierdzony link. Udostępnij kartę ponownie, jeśli chcesz odczytać stronę w innej domenie."
    } else { "Kliknięto zatwierdzony element." };
    Ok(RunOutput { stdout:message.into(), stderr:String::new(), exit_code:Some(0),
        status:"success".into(), duration_ms:started.elapsed().as_millis() as u64 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, label: &str, kind: &str) -> BrowserTarget { BrowserTarget { id: id.into(), label: label.into(), destination: None, kind: kind.into(), value: None } }

    fn shared_state() -> (AppState, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("cpt-browser-{}.sqlite3", id()));
        let state = AppState::open(&path).unwrap();
        *state.browser.shared.lock().unwrap() = Some(Grant { conversation: "C1".into(), token: "tok".into(), origin: "https://grafana.example".into(),
            targets: vec![target("u", "Login", "input"), target("p", "Hasło", "password"), target("s", "Rola", "select"), target("b", "Zaloguj", "button"), target("c", "Zapamiętaj", "checkbox")] });
        (state, path)
    }

    fn spec(action: &str) -> ActionSpec { ActionSpec { action: action.into(), ..Default::default() } }

    #[test]
    fn actions_are_validated_against_the_shared_card_and_planned_as_cards() {
        let (state, path) = shared_state();
        let plan = |spec: ActionSpec| plan(&state, "C1", &spec);
        // Wpisywanie: tylko pola tekstowe i listy, nigdy hasła ani przyciski.
        let (token, script) = plan(ActionSpec { element_id: "u".into(), text: "admin".into(), ..spec("type") }).unwrap();
        assert_eq!(token, "tok");
        let parsed = parse_card(&script).unwrap();
        assert_eq!((parsed.action.as_str(), parsed.element_id.as_str(), parsed.text.as_str()), ("type", "u", "admin"));
        assert!(script.lines().nth(1).unwrap().contains("Login"), "opis dla człowieka w drugiej linii: {script}");
        assert!(plan(ActionSpec { element_id: "s".into(), text: "Admin".into(), ..spec("type") }).is_ok());
        assert!(plan(ActionSpec { element_id: "p".into(), text: "x".into(), ..spec("type") }).unwrap_err().contains("pole hasła"));
        assert!(plan(ActionSpec { element_id: "b".into(), text: "x".into(), ..spec("type") }).unwrap_err().contains("użyj kliknięcia"));
        assert!(plan(ActionSpec { element_id: "c".into(), text: "x".into(), ..spec("type") }).is_err());
        assert!(plan(ActionSpec { element_id: "zły".into(), text: "x".into(), ..spec("type") }).unwrap_err().contains("nieaktualny"));
        assert!(plan(spec("type")).is_err(), "wpisywanie wymaga elementu");
        assert!(plan(ActionSpec { element_id: "u".into(), text: "x".repeat(2001), ..spec("type") }).is_err());
        // Klawisze z listy, inne nie.
        assert!(plan(ActionSpec { key: "Enter".into(), ..spec("press") }).is_ok() && plan(ActionSpec { key: "Control+Alt+Delete".into(), ..spec("press") }).is_err());
        // Przewijanie, czekanie, odczyty.
        assert!(plan(ActionSpec { text: "bottom".into(), ..spec("scroll") }).is_ok() && plan(ActionSpec { text: "w bok".into(), ..spec("scroll") }).is_err());
        assert!(plan(ActionSpec { selector: "#panel".into(), ..spec("wait") }).is_ok() && plan(spec("wait")).is_err() && plan(ActionSpec { amount: 20000, ..spec("wait") }).is_err());
        assert!(plan(spec("read_html")).is_ok() && plan(spec("console")).is_ok() && plan(spec("evaluate")).unwrap_err().contains("Nieznana akcja"));
        // Nawigacja tylko w obrębie udostępnionej domeny, bez danych logowania.
        assert!(plan(ActionSpec { url: "https://grafana.example/d/abc?x=1".into(), ..spec("goto") }).is_ok());
        assert!(plan(ActionSpec { url: "https://inna.example/".into(), ..spec("goto") }).unwrap_err().contains("poza udostępnioną domeną"));
        assert!(plan(ActionSpec { url: "https://u:p@grafana.example/".into(), ..spec("goto") }).is_err());
        assert!(plan(ActionSpec { url: "javascript:alert(1)".into(), ..spec("goto") }).is_err() && plan(ActionSpec { url: "file:///etc/passwd".into(), ..spec("goto") }).is_err());
        // Inna rozmowa nie korzysta z cudzego udostępnienia.
        assert!(super::plan(&state, "INNA", &spec("console")).unwrap_err().contains("wygasło"));
        // Puste pola nie trafiają do JSON-a karty (karta jest krótka i czytelna).
        assert_eq!(script.lines().next().unwrap(), r#"{"action":"type","element_id":"u","text":"admin"}"#);
        drop(state); let _ = std::fs::remove_file(path);
    }

    #[test]
    fn password_fields_accept_only_vault_references_for_the_shared_origin() {
        let (state, path) = shared_state();
        crate::vault::save(&state, None, "grafana", "login", "https://grafana.example", "admin", "Haslo-123").unwrap();
        crate::vault::save(&state, None, "obca", "login", "https://obca.example", "u", "Obce-123").unwrap();
        let plan = |element: &str, text: &str| plan(&state, "C1", &ActionSpec { action: "type".into(), element_id: element.into(), text: text.into(), ..Default::default() });
        // Hasło wprost i hasło z dopiskiem odrzucone; samo odwołanie do poświadczenia tej domeny przechodzi.
        assert!(plan("p", "Haslo-123").unwrap_err().contains("pole hasła"));
        assert!(plan("p", "x{{secret:grafana.password}}").unwrap_err().contains("pole hasła"));
        let (_, script) = plan("p", "{{secret:grafana.password}}").unwrap();
        assert!(script.contains("{{secret:grafana.password}}") && !script.contains("Haslo-123"), "karta zawiera odwołanie, nie wartość: {script}");
        // Login w zwykłym polu przez odwołanie; inna domena, nieznana nazwa i zła część odrzucone.
        assert!(plan("u", "{{secret:grafana.user}}").is_ok());
        assert!(plan("p", "{{secret:obca.password}}").unwrap_err().contains("przypisane do https://obca.example"));
        assert!(plan("u", "{{secret:nie-ma.user}}").unwrap_err().contains("Nie ma poświadczenia"));
        assert!(plan("u", "{{secret:grafana.pin}}").is_err());
        drop(state); let _ = std::fs::remove_file(path);
    }

    #[test]
    fn only_page_reads_skip_approval_and_cards_round_trip() {
        for action in ["read_html", "console", "wait", "scroll"] { assert!(is_read_only(action), "{action}"); }
        for action in ["type", "press", "goto"] { assert!(!is_read_only(action), "{action}"); }
        assert!(parse_card("e12\nPrzycisk").is_none(), "kliknięcie ma w pierwszej linii identyfikator, nie JSON");
        assert!(parse_card("{zepsuty json\nopis").is_none());
    }
}
