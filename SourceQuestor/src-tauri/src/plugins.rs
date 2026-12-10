//! Wtyczki Quaestor (migracja 11 `plugins`): jeden plik JSON importowany do SQLite.
//! Typy: `theme` (tokeny kolorów dla palety jasnej i ciemnej) i `language` (słownik `klucz → tekst`).
//! `code` jest zarezerwowany na przyszłe wtyczki z kodem. Specyfikacja: docs/superpowers/specs/2026-11-16-wtyczki-motyw-jezyk-design.md.
use crate::store::{now, AppState};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Map, Value};

/// Największy przyjmowany plik wtyczki (2 MB).
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Tokeny kolorów, które wtyczka motywu może nadpisać (te same dla palety `light` i `dark`).
pub const THEME_TOKENS: [&str; 21] = ["--bg", "--sidebar", "--surface", "--surface-hover", "--surface-active", "--text", "--muted", "--faint",
    "--border", "--border-subtle", "--accent", "--accent-hover", "--accent-bg", "--accent-text", "--success", "--success-bg", "--error",
    "--error-bg", "--warning", "--warning-bg", "--code"];

#[derive(Debug, Clone, Serialize)]
pub struct Plugin {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub enabled: bool,
    pub payload: Value,
    pub installed_at: String,
    pub updated_at: String,
}

pub fn install(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS plugins(id TEXT PRIMARY KEY, type TEXT NOT NULL, name TEXT NOT NULL, version TEXT NOT NULL,
        author TEXT NOT NULL DEFAULT '', enabled INTEGER NOT NULL DEFAULT 1, payload TEXT NOT NULL, installed_at TEXT NOT NULL, updated_at TEXT NOT NULL);")
}

fn semver(version: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) { return None; }
    Some((parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?))
}

/// Kod języka BCP 47 w uproszczeniu: 2–3 litery i opcjonalne podtagi 2–8 znaków alfanumerycznych (np. `en`, `de-DE`, `zh-Hant-TW`).
fn valid_locale(locale: &str) -> bool {
    if locale.len() > 35 { return false; }
    let mut parts = locale.split('-');
    let primary = parts.next().unwrap_or("");
    (2..=3).contains(&primary.len()) && primary.chars().all(|c| c.is_ascii_alphabetic())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn valid_id(id: &str) -> bool { (3..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') }

fn valid_color(value: &str) -> bool {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') { return [3, 4, 6, 8].contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit()); }
    let Some(open) = value.find('(') else { return false; };
    let (func, rest) = value.split_at(open);
    if !["rgb", "rgba", "hsl", "hsla"].contains(&func) || !rest.ends_with(')') { return false; }
    // Jednostki kąta w hsl() (deg, turn, rad, grad) — poza nimi tylko cyfry i separatory.
    let inner = rest[1..rest.len() - 1].replace("grad", "").replace("deg", "").replace("turn", "").replace("rad", "");
    inner.chars().all(|c| c.is_ascii_digit() || " .,%/".contains(c))
}

fn text_field(manifest: &Value, field: &str, label: &str, allow_empty: bool) -> Result<String, String> {
    let value = manifest.get(field).and_then(Value::as_str).ok_or(format!("Brak pola „{field}” ({label})."))?.trim().to_string();
    if (!allow_empty && value.is_empty()) || value.chars().count() > 100 { return Err(format!("Pole „{field}” ({label}): od {} do 100 znaków.", if allow_empty { 0 } else { 1 })); }
    Ok(value)
}

fn check_theme(data: &Value) -> Result<(), String> {
    let data = data.as_object().ok_or("Motyw: pole „data” musi być obiektem z paletami „light” i „dark”.")?;
    for (palette, tokens) in data {
        if palette != "light" && palette != "dark" { return Err(format!("Motyw: nieznana paleta „{palette}” (dozwolone: light, dark).")); }
        let tokens = tokens.as_object().ok_or(format!("Motyw: paleta „{palette}” musi być obiektem token → kolor."))?;
        for (token, color) in tokens {
            if !THEME_TOKENS.contains(&token.as_str()) { return Err(format!("Motyw: nieznany token koloru {token}.")); }
            let color = color.as_str().unwrap_or("");
            if !valid_color(color) { return Err(format!("Motyw: niepoprawny kolor tokenu {token} w palecie „{palette}”: {color}")); }
        }
    }
    Ok(())
}

fn check_language(data: &Value) -> Result<Vec<String>, String> {
    let locale = data.get("locale").and_then(Value::as_str).unwrap_or("").trim();
    if !valid_locale(locale) { return Err(format!("Język: pole „locale” musi być kodem języka BCP 47, np. „en” albo „de-DE” (jest: „{locale}”).")); }
    let strings = data.get("strings").and_then(Value::as_object).ok_or("Język: pole „strings” musi być obiektem klucz → tekst.")?;
    if let Some((key, _)) = strings.iter().find(|(_, v)| !v.is_string()) { return Err(format!("Język: wartość klucza „{key}” w „strings” musi być tekstem.")); }
    Ok(unknown_keys(strings))
}

/// Słownik bazowy interfejsu (płaskie klucze z kropkami).
const BASE_STRINGS: &str = include_str!("../../src/i18n/pl.json");
const PLURAL_SUFFIXES: [&str; 6] = ["_zero", "_one", "_two", "_few", "_many", "_other"];

fn plural_base(key: &str) -> &str { PLURAL_SUFFIXES.iter().find_map(|s| key.strip_suffix(s)).unwrap_or(key) }

/// Klucze spoza słownika bazowego jako ostrzeżenie (najwyżej 20 nazw). Formy liczby mnogiej porównywane po rdzeniu.
fn unknown_keys(strings: &Map<String, Value>) -> Vec<String> {
    let base: Map<String, Value> = serde_json::from_str(BASE_STRINGS).unwrap_or_default();
    let bases: std::collections::HashSet<&str> = base.keys().map(|k| plural_base(k)).collect();
    let unknown: Vec<&String> = strings.keys().filter(|k| !base.contains_key(*k) && !bases.contains(plural_base(k))).collect();
    if unknown.is_empty() { return Vec::new(); }
    let shown: Vec<&str> = unknown.iter().take(20).map(|k| k.as_str()).collect();
    let more = if unknown.len() > 20 { format!(" …i {} innych", unknown.len() - 20) } else { String::new() };
    vec![format!("Klucze nieużywane przez tę wersję aplikacji ({}): {}{more}", unknown.len(), shown.join(", "))]
}

/// Walidacja pliku wtyczki. Zwraca manifest (bez pól bazy) i ostrzeżenia.
pub fn parse(text: &str) -> Result<(Value, Vec<String>), String> {
    if text.len() > MAX_BYTES { return Err("Plik wtyczki jest większy niż 2 MB.".into()); }
    let text = text.trim_start_matches('\u{feff}');
    let manifest: Value = serde_json::from_str(text).map_err(|e| format!("Plik wtyczki nie jest poprawnym JSON: {e}"))?;
    if !manifest.is_object() { return Err("Plik wtyczki musi być obiektem JSON.".into()); }
    if manifest.get("format").and_then(Value::as_i64) != Some(1) { return Err("Nieobsługiwany format wtyczki (oczekiwano „format”: 1).".into()); }
    let id = manifest.get("id").and_then(Value::as_str).ok_or("Brak pola „id”.")?;
    if !valid_id(id) { return Err("Pole „id”: 3–64 znaki, tylko małe litery, cyfry i myślnik.".into()); }
    let kind = manifest.get("type").and_then(Value::as_str).unwrap_or("");
    let version = manifest.get("version").and_then(Value::as_str).unwrap_or("");
    if semver(version).is_none() { return Err(format!("Pole „version”: wersja w formacie X.Y.Z (jest: „{version}”).")); }
    text_field(&manifest, "name", "nazwa", false)?;
    if manifest.get("author").is_some() { text_field(&manifest, "author", "autor", true)?; }
    let data = manifest.get("data").ok_or("Brak pola „data”.")?;
    let warnings = match kind {
        "theme" => { check_theme(data)?; Vec::new() }
        "language" => check_language(data)?,
        "code" => return Err("Wtyczki z kodem nie są jeszcze obsługiwane.".into()),
        other => return Err(format!("Nieznany typ wtyczki „{other}” (dozwolone: theme, language).")),
    };
    Ok((manifest, warnings))
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Plugin> {
    let payload: String = r.get(6)?;
    Ok(Plugin { id: r.get(0)?, kind: r.get(1)?, name: r.get(2)?, version: r.get(3)?, author: r.get(4)?, enabled: r.get(5)?,
        payload: serde_json::from_str(&payload).unwrap_or(Value::Null), installed_at: r.get(7)?, updated_at: r.get(8)? })
}
const COLUMNS: &str = "id,type,name,version,author,enabled,payload,installed_at,updated_at";

pub fn list(state: &AppState) -> Result<Vec<Plugin>, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare(&format!("SELECT {COLUMNS} FROM plugins ORDER BY type,name COLLATE NOCASE"))?;
        let rows = stmt.query_map([], row)?;
        rows.collect()
    })
}

fn get(state: &AppState, id: &str) -> Result<Plugin, String> {
    state.with_read(|db| db.query_row(&format!("SELECT {COLUMNS} FROM plugins WHERE id=?1"), [id], row).optional())?.ok_or("Wtyczka nie istnieje.".into())
}

/// Import albo aktualizacja (ten sam `id`). Starsza wersja wymaga `allow_downgrade` (błąd `DOWNGRADE:<zainstalowana>:<nowa>`).
pub fn import(state: &AppState, text: &str, allow_downgrade: bool) -> Result<Value, String> {
    let (manifest, warnings) = parse(text)?;
    let id = manifest["id"].as_str().unwrap_or_default().to_string();
    let version = manifest["version"].as_str().unwrap_or_default().to_string();
    let existing = get(state, &id).ok();
    if let Some(old) = &existing {
        let kind = manifest["type"].as_str().unwrap_or_default();
        if old.kind != kind { return Err(format!("Nie można zmienić typu wtyczki „{id}” ({} → {kind}). Usuń ją i zainstaluj ponownie.", old.kind)); }
        if !allow_downgrade && semver(&version) < semver(&old.version) { return Err(format!("DOWNGRADE:{}:{}", old.version, version)); }
    }
    let author = manifest.get("author").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let stamp = now();
    state.with_db(|db| db.execute("INSERT INTO plugins(id,type,name,version,author,enabled,payload,installed_at,updated_at) VALUES(?1,?2,?3,?4,?5,1,?6,?7,?7)
        ON CONFLICT(id) DO UPDATE SET type=excluded.type,name=excluded.name,version=excluded.version,author=excluded.author,payload=excluded.payload,updated_at=excluded.updated_at",
        params![id, manifest["type"].as_str(), manifest["name"].as_str().map(str::trim), version, author, manifest.to_string(), stamp]))?;
    Ok(json!({"plugin": get(state, &id)?, "action": if existing.is_some() { "updated" } else { "installed" }, "warnings": warnings}))
}

fn write_settings(state: &AppState, settings: &crate::store::Settings) -> Result<(), String> {
    let text = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    state.with_db(|db| db.execute("INSERT INTO settings(key,value) VALUES('config',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [text]))?;
    state.changed();
    Ok(())
}

/// Gdy wtyczka jest wskazana w ustawieniach wyglądu, przywraca wartość domyślną. Zwraca, czy coś zmieniono.
fn reset_if_active(state: &AppState, id: &str) -> Result<bool, String> {
    let _settings = crate::store::settings_guard();
    let mut settings = state.settings()?;
    let mut changed = false;
    if settings.color_theme == id { settings.color_theme = "default".into(); changed = true; }
    if settings.language == id { settings.language = "pl".into(); changed = true; }
    if changed { write_settings(state, &settings)?; }
    Ok(changed)
}

fn enabled_of_kind(state: &AppState, id: &str, kind: &str) -> Result<bool, String> {
    state.with_read(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM plugins WHERE id=?1 AND type=?2 AND enabled=1)", params![id, kind], |r| r.get(0)))
}

/// Wybór motywu kolorów i języka z pakietu konfiguracji (po imporcie wtyczek). Nieznane albo wyłączone → zostaje bieżący wybór, z ostrzeżeniem.
pub fn apply_imported_appearance(state: &AppState, color_theme: Option<&str>, language: Option<&str>) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    let current = state.settings()?;
    let mut color = current.color_theme.clone();
    let mut lang = current.language.clone();
    if let Some(id) = color_theme {
        if id == "default" || enabled_of_kind(state, id, "theme")? { color = id.into(); } else { warnings.push(format!("Pominięto motyw kolorów „{id}”: brak takiej włączonej wtyczki.")); }
    }
    if let Some(id) = language {
        if id == "pl" || enabled_of_kind(state, id, "language")? { lang = id.into(); } else { warnings.push(format!("Pominięto język „{id}”: brak takiej włączonej wtyczki.")); }
    }
    if color != current.color_theme || lang != current.language { save_appearance(state, &current.theme, &color, &lang)?; }
    Ok(warnings)
}

/// Tryb, motyw kolorów i język. Zapisuje się także w trakcie aktywnego zadania (to tylko wygląd).
pub fn save_appearance(state: &AppState, theme: &str, color_theme: &str, language: &str) -> Result<crate::store::Settings, String> {
    if !["light", "dark", "system"].contains(&theme) { return Err("Nieznany tryb wyglądu.".into()); }
    if color_theme != "default" && !enabled_of_kind(state, color_theme, "theme")? { return Err(format!("Motyw „{color_theme}” nie jest zainstalowany albo jest wyłączony.")); }
    if language != "pl" && !enabled_of_kind(state, language, "language")? { return Err(format!("Język „{language}” nie jest zainstalowany albo jest wyłączony.")); }
    let _settings = crate::store::settings_guard();
    let mut settings = state.settings()?;
    settings.theme = theme.into();
    settings.color_theme = color_theme.into();
    settings.language = language.into();
    write_settings(state, &settings)?;
    state.settings()
}

pub fn set_enabled(state: &AppState, id: &str, enabled: bool) -> Result<Value, String> {
    let changed = state.with_db(|db| db.execute("UPDATE plugins SET enabled=?2 WHERE id=?1", params![id, enabled]))?;
    if changed == 0 { return Err("Wtyczka nie istnieje.".into()); }
    let reset = if enabled { false } else { reset_if_active(state, id)? };
    Ok(json!({"appearance_reset": reset}))
}

pub fn delete(state: &AppState, id: &str) -> Result<Value, String> {
    let changed = state.with_db(|db| db.execute("DELETE FROM plugins WHERE id=?1", [id]))?;
    if changed == 0 { return Err("Wtyczka nie istnieje.".into()); }
    Ok(json!({"appearance_reset": reset_if_active(state, id)?}))
}

/// Plik wtyczki do zapisania na dysku (manifest bez pól bazy).
pub fn export_text(state: &AppState, id: &str) -> Result<String, String> {
    serde_json::to_string_pretty(&get(state, id)?.payload).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- komendy Tauri

type S<'a> = tauri::State<'a, std::sync::Arc<AppState>>;

#[tauri::command]
pub fn plugins_list(state: S<'_>) -> Result<Value, String> { Ok(json!({"plugins": list(&state)?, "theme_tokens": THEME_TOKENS})) }

#[tauri::command]
pub async fn plugin_import_pick(window: tauri::WebviewWindow, state: S<'_>) -> Result<Option<Value>, String> {
    let chosen = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Wybierz wtyczkę Quaestor").add_filter("Wtyczka Quaestor", &["json"]).pick_file().await;
    let Some(file) = chosen else { return Ok(None); };
    let path = file.path().to_path_buf();
    let size = std::fs::metadata(&path).map_err(|e| format!("Nie można odczytać pliku: {e}"))?.len();
    if size as usize > MAX_BYTES { return Err("Plik wtyczki jest większy niż 2 MB.".into()); }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Nie można odczytać pliku: {e}"))?;
    import(&state, &text, false).map(Some)
}

#[tauri::command]
pub fn plugin_import_text(state: S<'_>, text: String, allow_downgrade: Option<bool>) -> Result<Value, String> { import(&state, &text, allow_downgrade.unwrap_or(false)) }

#[tauri::command]
pub fn plugin_set_enabled(state: S<'_>, id: String, enabled: bool) -> Result<Value, String> { set_enabled(&state, &id, enabled) }

#[tauri::command]
pub fn plugin_delete(state: S<'_>, id: String) -> Result<Value, String> { delete(&state, &id) }

#[tauri::command]
pub async fn plugin_export(window: tauri::WebviewWindow, state: S<'_>, id: String) -> Result<Option<Value>, String> {
    let text = export_text(&state, &id)?;
    let target = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Eksportuj wtyczkę").add_filter("Wtyczka Quaestor", &["json"])
        .set_file_name(format!("{id}.quaestor.json")).save_file().await;
    let Some(target) = target else { return Ok(None); };
    std::fs::write(target.path(), text).map_err(|e| format!("Nie można zapisać pliku: {e}"))?;
    Ok(Some(json!({"path": target.path().to_string_lossy()})))
}

#[tauri::command]
pub fn save_appearance_cmd(state: S<'_>, theme: String, color_theme: String, language: String) -> Result<crate::store::Settings, String> {
    save_appearance(&state, &theme, &color_theme, &language)
}

/// Włączone wtyczki do `bootstrap` (motyw i język działają od pierwszej klatki).
pub fn enabled(state: &AppState) -> Result<Vec<Plugin>, String> { Ok(list(state)?.into_iter().filter(|p| p.enabled).collect()) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::AppState;

    fn state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("t.sqlite3")).unwrap();
        (dir, state)
    }
    fn theme(version: &str) -> String {
        format!(r##"{{"format":1,"id":"theme-x","type":"theme","name":"X","version":"{version}","author":"A","data":{{"light":{{"--accent":"#ED1C24"}},"dark":{{"--bg":"rgb(1,2,3)"}}}}}}"##)
    }
    const LANG: &str = r#"{"format":1,"id":"lang-en","type":"language","name":"English","version":"1.0.0","author":"A","data":{"locale":"en","strings":{"a.b":"X"}}}"#;

    #[test]
    fn valid_theme_and_language_import() {
        let (_d, state) = state();
        let result = import(&state, &theme("1.0.0"), false).unwrap();
        assert_eq!(result["action"], "installed");
        let list = list(&state).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].enabled);
        assert_eq!(list[0].kind, "theme");
        import(&state, LANG, false).unwrap();
        assert_eq!(super::list(&state).unwrap().len(), 2);
    }

    #[test]
    fn reimport_updates_and_keeps_enabled() {
        let (_d, state) = state();
        import(&state, &theme("1.0.0"), false).unwrap();
        set_enabled(&state, "theme-x", false).unwrap();
        let result = import(&state, &theme("1.1.0"), false).unwrap();
        assert_eq!(result["action"], "updated");
        let plugin = &list(&state).unwrap()[0];
        assert!(!plugin.enabled);
        assert_eq!(plugin.version, "1.1.0");
    }

    #[test]
    fn downgrade_needs_confirmation() {
        let (_d, state) = state();
        import(&state, &theme("1.1.0"), false).unwrap();
        let error = import(&state, &theme("1.0.0"), false).unwrap_err();
        assert!(error.starts_with("DOWNGRADE:1.1.0:1.0.0"), "{error}");
        import(&state, &theme("1.0.0"), true).unwrap();
        assert_eq!(list(&state).unwrap()[0].version, "1.0.0");
    }

    #[test]
    fn invalid_plugins_are_rejected() {
        let base = |patch: &dyn Fn(&mut serde_json::Value)| { let mut v: serde_json::Value = serde_json::from_str(&theme("1.0.0")).unwrap(); patch(&mut v); v.to_string() };
        let lang = |patch: &dyn Fn(&mut serde_json::Value)| { let mut v: serde_json::Value = serde_json::from_str(LANG).unwrap(); patch(&mut v); v.to_string() };
        let cases: Vec<(String, &str)> = vec![
            ("{".into(), "JSON"),
            (base(&|v| v["format"] = 2.into()), "format"),
            (base(&|v| { v.as_object_mut().unwrap().remove("id"); }), "id"),
            (base(&|v| v["id"] = "../x".into()), "id"),
            (base(&|v| v["type"] = "code".into()), "z kodem"),
            (base(&|v| v["type"] = "widget".into()), "typ"),
            (base(&|v| v["version"] = "1.0".into()), "wersja"),
            (base(&|v| v["data"]["light"]["--foo"] = "#fff".into()), "--foo"),
            (base(&|v| v["data"]["dark"]["--shadow"] = "#fff".into()), "--shadow"),
            (base(&|v| v["data"]["dark"]["--bg"] = "url(x)".into()), "kolor"),
            (lang(&|v| { v["data"].as_object_mut().unwrap().remove("locale"); }), "locale"),
            (lang(&|v| v["data"]["locale"] = "en_US".into()), "locale"),
            (lang(&|v| v["data"]["locale"] = "x".into()), "locale"),
            (lang(&|v| v["data"]["strings"]["a.b"] = 5.into()), "strings"),
            (format!("{}{}", LANG, " ".repeat(MAX_BYTES)), "2 MB"),
        ];
        for (text, fragment) in cases {
            let (_d, state) = state();
            let error = import(&state, &text, false).expect_err(fragment);
            assert!(error.contains(fragment), "oczekiwano „{fragment}” w: {error}");
            assert!(list(&state).unwrap().is_empty());
        }
        let (_d, state) = state();
        import(&state, &format!("\u{feff}{LANG}"), false).unwrap();
    }

    #[test]
    fn appearance_saves_during_active_task() {
        let (_d, state) = state();
        *state.active.lock().unwrap() = Some(crate::store::Active { conversation_id: "c".into(), cancel: Default::default() });
        save_appearance(&state, "dark", "default", "pl").unwrap();
        assert_eq!(state.settings().unwrap().theme, "dark");
    }

    #[test]
    fn appearance_rejects_unknown_or_disabled() {
        let (_d, state) = state();
        assert!(save_appearance(&state, "dark", "theme-x", "pl").unwrap_err().contains("theme-x"));
        assert!(save_appearance(&state, "sepia", "default", "pl").is_err());
        import(&state, &theme("1.0.0"), false).unwrap();
        set_enabled(&state, "theme-x", false).unwrap();
        assert!(save_appearance(&state, "dark", "theme-x", "pl").is_err());
        set_enabled(&state, "theme-x", true).unwrap();
        let settings = save_appearance(&state, "light", "theme-x", "pl").unwrap();
        assert_eq!((settings.theme.as_str(), settings.color_theme.as_str()), ("light", "theme-x"));
        assert!(save_appearance(&state, "light", "default", "theme-x").is_err(), "motyw nie jest językiem");
    }

    #[test]
    fn deleting_active_plugin_resets_appearance() {
        let (_d, state) = state();
        import(&state, LANG, false).unwrap();
        import(&state, &theme("1.0.0"), false).unwrap();
        save_appearance(&state, "dark", "theme-x", "lang-en").unwrap();
        assert_eq!(delete(&state, "lang-en").unwrap()["appearance_reset"], true);
        assert_eq!(state.settings().unwrap().language, "pl");
        assert_eq!(set_enabled(&state, "theme-x", false).unwrap()["appearance_reset"], true);
        assert_eq!(state.settings().unwrap().color_theme, "default");
        assert_eq!(state.settings().unwrap().theme, "dark");
        assert_eq!(set_enabled(&state, "theme-x", true).unwrap()["appearance_reset"], false);
    }

    #[test]
    fn old_config_gets_default_appearance() {
        let (_d, state) = state();
        state.with_db(|db| db.execute("INSERT INTO settings(key,value) VALUES('config',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [r#"{"proxy_url":"","theme":"light","shell":"auto","timeout_seconds":60,"retention_days":30}"#])).unwrap();
        let settings = state.settings().unwrap();
        assert_eq!((settings.theme.as_str(), settings.color_theme.as_str(), settings.language.as_str()), ("light", "default", "pl"));
    }

    #[test]
    fn language_unknown_keys_warn() {
        let (_d, state) = state();
        let text = r#"{"format":1,"id":"lang-t","type":"language","name":"T","version":"1.0.0","data":{"locale":"en","strings":{"nie.ma.takiego":"X","settings.section.ai.title":"AI"}}}"#;
        let result = import(&state, text, false).unwrap();
        let warnings: Vec<String> = serde_json::from_value(result["warnings"].clone()).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("nie.ma.takiego"));
        assert!(!warnings[0].contains("settings.section.ai.title"));
    }

    #[test]
    fn reimport_cannot_change_type() {
        let (_d, state) = state();
        import(&state, &theme("1.0.0"), false).unwrap();
        let as_language = r#"{"format":1,"id":"theme-x","type":"language","name":"X","version":"1.1.0","data":{"locale":"en","strings":{}}}"#;
        let error = import(&state, as_language, false).unwrap_err();
        assert!(error.contains("typ"), "{error}");
        assert_eq!(list(&state).unwrap()[0].kind, "theme");
    }

    #[test]
    fn colors_accept_hsl_units_and_reject_urls() {
        for ok in ["hsl(120deg 50% 50%)", "hsla(0.5turn, 50%, 40%, .5)", "#abc", "rgb(1 2 3 / 50%)"] { assert!(valid_color(ok), "{ok}"); }
        for bad in ["url(x)", "red", "rgb(1,2,3);", "expression(x)", "hsl(120deg 50% 50%) url(x)"] { assert!(!valid_color(bad), "{bad}"); }
    }

    #[test]
    fn concurrent_settings_and_appearance_keep_both_changes() {
        let dir = tempfile::tempdir().unwrap();
        let state = std::sync::Arc::new(AppState::open(&dir.path().join("t.sqlite3")).unwrap());
        import(&state, &theme("1.0.0"), false).unwrap();
        let a = { let state = state.clone(); std::thread::spawn(move || for i in 0..600 { save_appearance(&state, "system", if i % 2 == 0 { "default" } else { "theme-x" }, "pl").unwrap(); }) };
        let b = { let state = state.clone(); std::thread::spawn(move || for i in 0..150 { crate::core::save_settings(&state, String::new(), "system".into(), "auto".into(), 10 + i, 30, None).unwrap(); }) };
        a.join().unwrap(); b.join().unwrap();
        let settings = state.settings().unwrap();
        assert_eq!(settings.timeout_seconds, 159, "zapis ustawień zgubiony");
        // save_settings nie dotyka motywu kolorów — ostatni zapis wyglądu: i=149 → theme-x.
        assert_eq!(settings.color_theme, "theme-x", "zapis wyglądu zgubiony"); // i=599 → theme-x
    }

    #[test]
    fn delete_and_export() {
        let (_d, state) = state();
        import(&state, &theme("1.2.3"), false).unwrap();
        let exported = export_text(&state, "theme-x").unwrap();
        let (manifest, _) = parse(&exported).unwrap();
        assert_eq!(manifest["id"], "theme-x");
        assert_eq!(manifest["version"], "1.2.3");
        assert_eq!(manifest["data"]["light"]["--accent"], "#ED1C24");
        assert!(manifest.get("enabled").is_none());
        delete(&state, "theme-x").unwrap();
        assert!(list(&state).unwrap().is_empty());
        assert_eq!(delete(&state, "theme-x").unwrap_err(), "Wtyczka nie istnieje.");
    }
}
