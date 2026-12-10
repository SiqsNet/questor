//! Sejf poświadczeń (22.11.2026): nazwane sekrety przypisane do jednej domeny, których model nigdy nie widzi.
//!
//! Użytkownik zapisuje w Ustawieniach login i hasło albo token (szyfrowane jak hasła SSH: `secrets::protect`). Agent widzi tylko nazwy, rodzaje, domeny i loginy
//! (`instructions`) i odwołuje się do sekretów w tekście: `{{secret:nazwa}}` (token albo hasło), `{{secret:nazwa.user}}`, `{{secret:nazwa.password}}`,
//! `{{secret:nazwa.basic}}` (base64 `login:hasło` do nagłówka Basic). Odwołanie podstawia aplikacja tuż przed wysłaniem zapytania HTTP (`http_tool`) albo wpisaniem
//! w pole na karcie (`browser`), **wyłącznie** gdy domena poświadczenia jest identyczna z domeną zapytania lub udostępnionej karty. W historii, kartach zgód i logach
//! zostaje samo odwołanie, a wyniki przechodzą przez `scrub`, który zastępuje wartości sekretów znacznikiem. Sejf nie wchodzi do eksportu konfiguracji ani do API/MCP.

use crate::store::{id, now, AppState};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};

const PLACEHOLDER_OPEN: &str = "{{secret:";
pub const SCRUBBED: &str = "[… z sejfu]";

pub fn install(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS credentials (
        id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, kind TEXT NOT NULL, origin TEXT NOT NULL, username TEXT NOT NULL DEFAULT '',
        secret BLOB NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, last_used_at TEXT);")
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Credential { pub id: String, pub name: String, pub kind: String, pub origin: String, pub username: String, pub created_at: String, pub updated_at: String, pub last_used_at: Option<String> }

/// Część poświadczenia wskazana w odwołaniu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part { Default, User, Password, Basic }

fn valid_name(name: &str) -> bool { (1..=40).contains(&name.len()) && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b)) }

/// Domena w postaci `schemat://host[:port]` (jak `origin` karty przeglądarki i adresu zapytania).
pub fn normalize_origin(raw: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "Podaj adres strony, np. https://grafana.example (schemat http:// albo https://).".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() { return Err("Dozwolone są tylko adresy http:// i https://.".into()); }
    if !url.username().is_empty() || url.password().is_some() { return Err("Adres bez danych logowania (user:hasło@).".into()); }
    Ok(url.origin().ascii_serialization())
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Credential> {
    Ok(Credential { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, origin: r.get(3)?, username: r.get(4)?, created_at: r.get(5)?, updated_at: r.get(6)?, last_used_at: r.get(7)? })
}

/// Lista bez wartości sekretów.
pub fn list(state: &AppState) -> Result<Vec<Credential>, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare("SELECT id,name,kind,origin,username,created_at,updated_at,last_used_at FROM credentials ORDER BY name")?;
        let rows = stmt.query_map([], row)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })
}

/// Zapis nowego poświadczenia (`id = None`) albo zmiana istniejącego; pusty `secret` przy zmianie zostawia dotychczasową wartość.
pub fn save(state: &AppState, id_in: Option<&str>, name: &str, kind: &str, origin: &str, username: &str, secret: &str) -> Result<Vec<Credential>, String> {
    let name = name.trim().to_lowercase();
    if !valid_name(&name) { return Err("Nazwa: 1–40 znaków, małe litery, cyfry, myślnik i podkreślenie (np. grafana-admin).".into()); }
    if !matches!(kind, "login" | "token") { return Err("Rodzaj poświadczenia: login (login i hasło) albo token.".into()); }
    let origin = normalize_origin(origin)?;
    let username = username.trim();
    if kind == "login" && (username.is_empty() || username.chars().count() > 120 || username.chars().any(char::is_control)) { return Err("Podaj login (do 120 znaków).".into()); }
    let username = if kind == "login" { username } else { "" };
    if secret.len() > 4000 || secret.contains(['\r', '\n', '\0']) { return Err("Hasło lub token: do 4000 bajtów, bez znaków nowej linii i NUL.".into()); }
    let existing = match id_in { Some(existing) => Some(state.with_read(|db| db.query_row("SELECT id FROM credentials WHERE id=?1", [existing], |r| r.get::<_, String>(0)).optional())?.ok_or("Nie ma takiego poświadczenia.")?), None => None };
    if existing.is_none() && secret.is_empty() { return Err(if kind == "login" { "Podaj hasło." } else { "Podaj token." }.into()); }
    let encrypted = if secret.is_empty() { None } else { Some(crate::secrets::protect(secret)?) };
    let time = now();
    let saved = state.with_db(|db| {
        let clash: Option<String> = db.query_row("SELECT id FROM credentials WHERE name=?1", [&name], |r| r.get(0)).optional()?;
        if clash.is_some() && clash != existing { return Err(rusqlite::Error::InvalidParameterName("Poświadczenie o tej nazwie już istnieje.".into())); }
        match (&existing, &encrypted) {
            (Some(existing), Some(blob)) => db.execute("UPDATE credentials SET name=?2,kind=?3,origin=?4,username=?5,secret=?6,updated_at=?7 WHERE id=?1", params![existing, name, kind, origin, username, blob, time])?,
            (Some(existing), None) => db.execute("UPDATE credentials SET name=?2,kind=?3,origin=?4,username=?5,updated_at=?6 WHERE id=?1", params![existing, name, kind, origin, username, time])?,
            (None, Some(blob)) => db.execute("INSERT INTO credentials(id,name,kind,origin,username,secret,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?7)", params![id(), name, kind, origin, username, blob, time])?,
            (None, None) => unreachable!(),
        };
        Ok(())
    });
    saved.map_err(|e| e.replace("SQLite: ", "").replace("Invalid parameter name: ", ""))?;
    let _ = state.log("info", "vault", "save", "success", None, json!({"name": name, "kind": kind, "origin": origin}), "Zapisano poświadczenie w sejfie (bez wartości)");
    list(state)
}

pub fn delete(state: &AppState, id_in: &str) -> Result<Vec<Credential>, String> {
    let removed = state.with_db(|db| db.execute("DELETE FROM credentials WHERE id=?1", [id_in]))?;
    if removed != 1 { return Err("Nie ma takiego poświadczenia.".into()); }
    let _ = state.log("info", "vault", "delete", "success", None, json!({}), "Usunięto poświadczenie z sejfu");
    list(state)
}

struct Stored { credential: Credential, secret: String }

fn load(state: &AppState, name: &str) -> Result<Stored, String> {
    let found = state.with_read(|db| db.query_row("SELECT id,name,kind,origin,username,created_at,updated_at,last_used_at,secret FROM credentials WHERE name=?1", [name],
        |r| Ok((row(r)?, r.get::<_, Vec<u8>>(8)?))).optional())?;
    let (credential, blob) = found.ok_or_else(|| format!("Nie ma poświadczenia „{name}” w sejfie."))?;
    Ok(Stored { credential, secret: crate::secrets::unprotect(&blob)? })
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

/// Odwołania w tekście: (początek, koniec, nazwa, część). Niepoprawna składnia (np. `{{secret:Nazwa Z Spacją}}`) to błąd, nie zwykły tekst.
fn references(text: &str) -> Result<Vec<(usize, usize, String, Part)>, String> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find(PLACEHOLDER_OPEN).map(|i| i + from) {
        let inner_start = start + PLACEHOLDER_OPEN.len();
        let end = text[inner_start..].find("}}").map(|i| i + inner_start).ok_or("Niedomknięte odwołanie do sejfu ({{secret:…}}).")?;
        let inner = &text[inner_start..end];
        let (name, part) = match inner.split_once('.') {
            Some((name, "user")) => (name, Part::User), Some((name, "password")) => (name, Part::Password), Some((name, "basic")) => (name, Part::Basic),
            Some(_) => return Err(format!("Nieznana część poświadczenia w {{{{secret:{inner}}}}} (dozwolone: .user, .password, .basic).")),
            None => (inner, Part::Default),
        };
        let name = name.trim().to_lowercase();
        if !valid_name(&name) { return Err(format!("Niepoprawna nazwa poświadczenia w {{{{secret:{inner}}}}}.")); }
        found.push((start, end + 2, name, part));
        from = end + 2;
    }
    Ok(found)
}

/// Czy cały tekst to jedno odwołanie do sejfu (bez dopisków): tylko wtedy wolno wpisać go w pole hasła.
pub fn is_single_reference(text: &str) -> bool {
    references(text).ok().is_some_and(|found| found.len() == 1 && found[0].0 == 0 && found[0].1 == text.len())
}

fn part_value(stored: &Stored, part: Part, name: &str) -> Result<String, String> {
    let login = stored.credential.kind == "login";
    match (part, login) {
        (Part::Default | Part::Password, _) => Ok(stored.secret.clone()),
        (Part::User, true) => Ok(stored.credential.username.clone()),
        (Part::Basic, true) => Ok(base64(format!("{}:{}", stored.credential.username, stored.secret).as_bytes())),
        _ => Err(format!("Poświadczenie „{name}” jest tokenem: użyj samego {{{{secret:{name}}}}}.")),
    }
}

/// Sprawdza odwołania bez ujawniania wartości: poświadczenie istnieje, część pasuje do rodzaju, a domena jest identyczna z `origin`.
pub fn check(state: &AppState, text: &str, origin: &str) -> Result<(), String> {
    for (_, _, name, part) in references(text)? {
        let stored = load(state, &name)?;
        if stored.credential.origin != origin { return Err(format!("Poświadczenie „{name}” jest przypisane do {}, a to jest {origin}. Sejf działa tylko na własnej domenie.", stored.credential.origin)); }
        part_value(&stored, part, &name)?;
    }
    Ok(())
}

/// Wynik podstawienia: tekst z wartościami i lista sekretów do późniejszego ukrycia w wynikach.
pub struct Resolved { pub text: String, pub secrets: Vec<String> }

/// Podstawia odwołania wartościami (tylko dla domeny `origin`) i zapisuje czas użycia.
pub fn resolve(state: &AppState, text: &str, origin: &str) -> Result<Resolved, String> {
    let found = references(text)?;
    if found.is_empty() { return Ok(Resolved { text: text.to_string(), secrets: vec![] }); }
    let (mut out, mut last, mut secrets) = (String::new(), 0, Vec::new());
    for (start, end, name, part) in found {
        let stored = load(state, &name)?;
        if stored.credential.origin != origin { return Err(format!("Poświadczenie „{name}” jest przypisane do {}, a to jest {origin}. Sejf działa tylko na własnej domenie.", stored.credential.origin)); }
        let value = part_value(&stored, part, &name)?;
        out.push_str(&text[last..start]); out.push_str(&value); last = end;
        secrets.push(value);
        if part == Part::Basic { secrets.push(stored.secret.clone()); }
        let _ = state.with_db(|db| db.execute("UPDATE credentials SET last_used_at=?2 WHERE id=?1", params![stored.credential.id, now()]));
    }
    out.push_str(&text[last..]);
    Ok(Resolved { text: out, secrets })
}

fn all_secrets(state: &AppState) -> Vec<String> {
    let rows: Vec<(String, String, Vec<u8>)> = state.with_read(|db| {
        let mut stmt = db.prepare("SELECT kind,username,secret FROM credentials")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    }).unwrap_or_default();
    let mut values = Vec::new();
    for (kind, username, blob) in rows {
        if let Ok(secret) = crate::secrets::unprotect(&blob) {
            if kind == "login" { values.push(base64(format!("{username}:{secret}").as_bytes())); }
            values.push(secret);
        }
    }
    values.retain(|value| value.len() >= 4);
    values.sort_by_key(|value| std::cmp::Reverse(value.len()));
    values
}

/// Zastępuje w tekście wartości wszystkich sekretów z sejfu znacznikiem (wynik zapytania lub strona mogą je odbijać, np. nagłówek Basic w odpowiedzi API).
pub fn scrub(state: &AppState, text: &str) -> String {
    let mut out = text.to_string();
    for value in all_secrets(state) { if out.contains(&value) { out = out.replace(&value, SCRUBBED); } }
    out
}

/// To samo dla całej wartości JSON (wszystkie teksty, także w kluczach obiektów nie zmieniamy).
pub fn scrub_json(state: &AppState, value: &mut Value) {
    let secrets = all_secrets(state);
    if secrets.is_empty() { return; }
    fn walk(value: &mut Value, secrets: &[String]) {
        match value {
            Value::String(text) => for secret in secrets { if text.contains(secret.as_str()) { *text = text.replace(secret.as_str(), SCRUBBED); } },
            Value::Array(items) => items.iter_mut().for_each(|item| walk(item, secrets)),
            Value::Object(map) => map.values_mut().for_each(|item| walk(item, secrets)),
            _ => {}
        }
    }
    walk(value, &secrets);
}

/// Opis dla modelu: nazwy, rodzaje, domeny i loginy (bez wartości) oraz sposób użycia. Pusty tekst, gdy sejf jest pusty.
pub fn instructions(state: &AppState) -> String {
    let Ok(list) = list(state) else { return String::new() };
    if list.is_empty() { return String::new(); }
    let items: Vec<String> = list.iter().map(|c| if c.kind == "login" { format!("{} (login i hasło, {}, login: {})", c.name, c.origin, c.username) } else { format!("{} (token, {})", c.name, c.origin) }).collect();
    format!("SEJF POŚWIADCZEŃ: użytkownik zapisał poświadczenia (wartości są ukryte, nigdy ich nie zobaczysz ani nie zgadujesz): {}. Używaj ich przez odwołania w tekście: w http_request w nagłówkach i treści, np. \"Authorization: Bearer {{{{secret:nazwa}}}}\" (token), \"Authorization: Basic {{{{secret:nazwa.basic}}}}\" (login i hasło) albo w treści logowania {{{{secret:nazwa.user}}}} i {{{{secret:nazwa.password}}}}; w akcji przeglądarki type wpisz w text samo odwołanie, np. {{{{secret:nazwa.user}}}} w polu loginu i {{{{secret:nazwa.password}}}} w polu hasła (do pól hasła wpisujesz wyłącznie odwołanie). Poświadczenie działa tylko na swojej domenie (zapytanie albo udostępniona karta muszą mieć dokładnie ten adres). Nie proś użytkownika o hasło ani token w rozmowie, jeśli jest odpowiedni wpis w sejfie.", items.join("; "))
}

// ---- komendy Tauri (Ustawienia → Sejf poświadczeń); frontend nigdy nie dostaje wartości sekretów ----
type S<'a> = tauri::State<'a, std::sync::Arc<AppState>>;

#[tauri::command]
pub fn vault_list(state: S<'_>) -> Result<Vec<Credential>, String> { list(&state) }

#[tauri::command]
#[allow(clippy::too_many_arguments)] // parametry odzwierciedlają obiekt wywołania IPC z frontendu
pub fn vault_save(state: S<'_>, id: Option<String>, name: String, kind: String, origin: String, username: String, secret: String) -> Result<Vec<Credential>, String> {
    let result = save(&state, id.as_deref(), &name, &kind, &origin, &username, &secret);
    state.changed();
    result
}

#[tauri::command]
pub fn vault_delete(state: S<'_>, id: String) -> Result<Vec<Credential>, String> { let result = delete(&state, &id); state.changed(); result }

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (AppState, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("cpt-vault-{}.sqlite3", id()));
        (AppState::open(&path).unwrap(), path)
    }

    #[test]
    fn credentials_are_validated_stored_encrypted_and_listed_without_secrets() {
        let (state, path) = state();
        let list = save(&state, None, "Grafana-Admin", "login", "https://grafana.example/some/path?x=1", "admin", "Sup3rTajne!").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].name.as_str(), list[0].origin.as_str(), list[0].username.as_str()), ("grafana-admin", "https://grafana.example", "admin"), "nazwa małymi literami, domena bez ścieżki");
        assert!(!serde_json::to_string(&list).unwrap().contains("Sup3rTajne"), "lista nie niesie sekretu");
        let blob: Vec<u8> = state.with_read(|db| db.query_row("SELECT secret FROM credentials", [], |r| r.get(0))).unwrap();
        assert!(!String::from_utf8_lossy(&blob).contains("Sup3rTajne"), "sekret w bazie jest zaszyfrowany");
        // Walidacja.
        for (name, kind, origin, user, secret) in [("", "token", "https://x.example", "", "t"), ("Zła Nazwa", "token", "https://x.example", "", "t"), ("a", "inny", "https://x.example", "", "t"),
            ("a", "token", "ftp://x.example", "", "t"), ("a", "token", "nie adres", "", "t"), ("a", "token", "https://u:p@x.example", "", "t"), ("a", "login", "https://x.example", "", "p"),
            ("a", "token", "https://x.example", "", ""), ("a", "token", "https://x.example", "", "t\nu"), ("grafana-admin", "token", "https://x.example", "", "t")] {
            assert!(save(&state, None, name, kind, origin, user, secret).is_err(), "{name} {kind} {origin}");
        }
        // Zmiana bez nowego sekretu zachowuje wartość; zmiana domeny działa.
        let id_in = list[0].id.clone();
        save(&state, Some(&id_in), "grafana-admin", "login", "https://grafana.example:3000", "admin2", "").unwrap();
        let resolved = resolve(&state, "{{secret:grafana-admin.password}}/{{secret:grafana-admin.user}}", "https://grafana.example:3000").unwrap();
        assert_eq!(resolved.text, "Sup3rTajne!/admin2");
        assert_eq!(delete(&state, &id_in).unwrap().len(), 0);
        assert!(delete(&state, &id_in).is_err());
        drop(state); let _ = std::fs::remove_file(path);
    }

    #[test]
    fn references_resolve_only_for_the_assigned_origin_and_the_right_kind() {
        let (state, path) = state();
        save(&state, None, "grafana", "login", "https://grafana.example", "admin", "Haslo-123").unwrap();
        save(&state, None, "api", "token", "https://api.example:8443", "", "tok-abcdef").unwrap();
        let ok = |text: &str, origin: &str| resolve(&state, text, origin).map(|r| r.text);
        assert_eq!(ok("Bearer {{secret:api}}", "https://api.example:8443").unwrap(), "Bearer tok-abcdef");
        assert_eq!(ok("{{SECRET:api}}", "https://api.example:8443").unwrap(), "{{SECRET:api}}", "przedrostek rozpoznajemy tylko małymi literami, reszta to zwykły tekst");
        assert_eq!(ok("{{secret:grafana}}", "https://grafana.example").unwrap(), "Haslo-123", "samo imię login-poświadczenia to hasło");
        assert_eq!(ok("{{secret:grafana.user}}:{{secret:grafana.password}}", "https://grafana.example").unwrap(), "admin:Haslo-123");
        assert_eq!(ok("Basic {{secret:grafana.basic}}", "https://grafana.example").unwrap(), "Basic YWRtaW46SGFzbG8tMTIz");
        // Inna domena (także inny port albo schemat) jest odrzucana, a wartość nie wycieka w komunikacie.
        for origin in ["https://evil.example", "https://grafana.example:8443", "http://grafana.example", "https://grafana.example.evil.example"] {
            let error = ok("{{secret:grafana.password}}", origin).unwrap_err();
            assert!(error.contains("przypisane do https://grafana.example") && !error.contains("Haslo-123"), "{origin}: {error}");
        }
        assert!(ok("{{secret:nie-ma}}", "https://x.example").unwrap_err().contains("Nie ma poświadczenia"));
        assert!(ok("{{secret:api.user}}", "https://api.example:8443").unwrap_err().contains("jest tokenem"));
        assert!(ok("{{secret:grafana.pin}}", "https://grafana.example").is_err() && ok("{{secret:Zła Nazwa}}", "https://x.example").is_err() && ok("{{secret:api", "https://x.example").is_err());
        assert!(check(&state, "{{secret:grafana.user}}", "https://grafana.example").is_ok() && check(&state, "{{secret:grafana.user}}", "https://evil.example").is_err());
        assert_eq!(ok("zwykły tekst bez odwołań", "https://x.example").unwrap(), "zwykły tekst bez odwołań");
        assert!(is_single_reference("{{secret:grafana.password}}") && !is_single_reference("x{{secret:grafana.password}}") && !is_single_reference("{{secret:a}}{{secret:b}}") && !is_single_reference("tekst"));
        let used: Option<String> = state.with_read(|db| db.query_row("SELECT last_used_at FROM credentials WHERE name='grafana'", [], |r| r.get(0))).unwrap();
        assert!(used.is_some(), "zapisano czas użycia");
        drop(state); let _ = std::fs::remove_file(path);
    }

    #[test]
    fn scrub_hides_stored_secrets_including_basic_encoding_and_instructions_show_only_names() {
        let (state, path) = state();
        save(&state, None, "grafana", "login", "https://grafana.example", "admin", "Haslo-123").unwrap();
        save(&state, None, "api", "token", "https://api.example", "", "tok-abcdef-XYZ").unwrap();
        let echoed = "Odpowiedź: Basic YWRtaW46SGFzbG8tMTIz, token tok-abcdef-XYZ, hasło Haslo-123, login admin";
        let clean = scrub(&state, echoed);
        assert!(!clean.contains("YWRtaW46SGFzbG8tMTIz") && !clean.contains("tok-abcdef-XYZ") && !clean.contains("Haslo-123") && clean.contains("login admin"), "{clean}");
        let mut value = json!({"body": "x tok-abcdef-XYZ y", "headers": {"authorization": "Basic YWRtaW46SGFzbG8tMTIz"}, "list": ["Haslo-123", 5]});
        scrub_json(&state, &mut value);
        assert!(!value.to_string().contains("tok-abcdef") && !value.to_string().contains("Haslo-123") && !value.to_string().contains("YWRtaW46"), "{value}");
        let text = instructions(&state);
        assert!(text.contains("grafana (login i hasło, https://grafana.example, login: admin)") && text.contains("api (token, https://api.example)") && text.contains("{{secret:nazwa.basic}}"), "{text}");
        assert!(!text.contains("Haslo-123") && !text.contains("tok-abcdef"), "{text}");
        let (empty, empty_path) = self::tests::state();
        assert_eq!(instructions(&empty), "");
        drop(empty); let _ = std::fs::remove_file(empty_path); drop(state); let _ = std::fs::remove_file(path);
    }
}
