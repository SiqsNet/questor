//! Pseudonimy dla danych sieciowych i logowania wysyłanych do modeli (migracja 8 `pseudonyms`).
//!
//! Przed wysyłką do dostawcy (AI Proxy, OpenAI, OpenRouter, Claude Code) adresy IPv4/IPv6 oraz znane hosty
//! i loginy SSH (profile SSH, aktywne sesje, aliasy z pamięci projektu) są zamieniane na stałe zastępniki
//! `[IP-n]`, `[HOST-n]`, `[USER-n]`. Odpowiedź modelu przechodzi odwrotną zamianę, więc karty, polecenia
//! i zapisane wiadomości zawierają prawdziwe wartości, a model widzi tylko zastępniki. Mapowanie jest lokalne
//! (tabela `pseudonyms`) i globalne: ten sam adres ma ten sam zastępnik we wszystkich rozmowach.
//! Jawne zostają adresy bez informacji o maszynie: 127.x, 0.0.0.0, 255.x (maski), `::`, `::1`.
//! Wyłączenie: ustawienie `privacy_pseudonyms` = `0` (Ustawienia → Praca lokalna).
use crate::store::{now, AppState};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::HashMap;

pub fn install(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pseudonyms(real TEXT PRIMARY KEY, kind TEXT NOT NULL, alias TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL);")
}

/// Loginy systemowe bez wartości identyfikującej: nie maskujemy ich, żeby nie zaszumiać ścieżek i poleceń.
const GENERIC_USERS: &[&str] = &["root", "admin", "administrator", "ubuntu", "debian", "centos", "ec2-user", "pi", "user", "test", "guest"];

pub fn enabled(state: &AppState) -> bool {
    state.with_read(|db| db.query_row("SELECT value FROM settings WHERE key='privacy_pseudonyms'", [], |r| r.get::<_, String>(0)).optional())
        .ok().flatten().is_none_or(|v| v != "0")
}

pub fn set_enabled(state: &AppState, on: bool) -> Result<(), String> {
    state.with_db(|db| db.execute("INSERT INTO settings(key,value) VALUES('privacy_pseudonyms',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [if on { "1" } else { "0" }]))?;
    state.changed();
    Ok(())
}

fn ident_byte(b: u8) -> bool { b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.' }

/// Adresy IPv4 w tekście (pozycje bajtowe). Pomija wersje typu 1.2.3.4.5 i liczby > 255.
fn ipv4_spans(text: &str) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() || (i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'.' || b[i - 1] == b'_')) { i += 1; continue; }
        let (mut j, mut parts, mut ok) = (i, 0, true);
        loop {
            let start = j;
            while j < b.len() && b[j].is_ascii_digit() && j - start < 4 { j += 1; }
            let len = j - start;
            if len == 0 || len > 3 || text[start..j].parse::<u16>().map_or(true, |n| n > 255) || (len > 1 && b[start] == b'0') { ok = false; break; }
            parts += 1;
            if parts == 4 { break; }
            if j < b.len() && b[j] == b'.' && j + 1 < b.len() && b[j + 1].is_ascii_digit() { j += 1; } else { ok = false; break; }
        }
        let tail_ok = j >= b.len() || !(b[j].is_ascii_alphanumeric() || b[j] == b'_' || (b[j] == b'.' && j + 1 < b.len() && b[j + 1].is_ascii_digit()));
        if ok && parts == 4 && tail_ok { out.push((i, j)); i = j; } else { i += 1; }
    }
    out
}

/// Adresy IPv6: co najmniej `::` albo 7 dwukropków, grupy szesnastkowe do 4 znaków. Godziny (12:30:45) i MAC pomija.
fn ipv6_spans(text: &str) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let hexish = |c: u8| c.is_ascii_hexdigit() || c == b':';
        if !hexish(b[i]) || (i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b':' || b[i - 1] == b'_' || b[i - 1] == b'.')) { i += 1; continue; }
        let mut j = i;
        while j < b.len() && hexish(b[j]) { j += 1; }
        // Końcowa część IPv4 (::ffff:10.0.0.1) albo litera po adresie przerywa dopasowanie.
        let candidate = &text[i..j];
        let colons = candidate.matches(':').count();
        let groups_ok = candidate.split(':').all(|g| g.len() <= 4);
        let next_ok = j >= b.len() || !(b[j].is_ascii_alphanumeric() || b[j] == b'_' || (b[j] == b'.' && j + 1 < b.len() && b[j + 1].is_ascii_alphanumeric()));
        let double = candidate.contains("::");
        if next_ok && groups_ok && colons >= 2 && (double || colons == 7) && !candidate.contains(":::") && candidate.parse::<std::net::Ipv6Addr>().is_ok() {
            out.push((i, j));
            i = j;
        } else { i = j.max(i + 1); }
    }
    out
}

fn public_ip(value: &str) -> bool {
    match value.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v)) => !(v.is_loopback() || v.is_unspecified() || v.octets()[0] == 255),
        Ok(std::net::IpAddr::V6(v)) => !(v.is_loopback() || v.is_unspecified()),
        Err(_) => false,
    }
}

/// Całe wystąpienia nazwy (host, login) jako osobnego tokenu: bez liter, cyfr, `_`, `-` i `.` z obu stron.
fn word_spans(text: &str, word: &str) -> Vec<(usize, usize)> {
    let (b, mut out, mut from) = (text.as_bytes(), Vec::new(), 0);
    while let Some(pos) = text[from..].find(word).map(|p| p + from) {
        let end = pos + word.len();
        let before = pos == 0 || !ident_byte(b[pos - 1]);
        // Kropka na końcu zdania nie łączy tokenu.
        let after = end >= b.len() || !ident_byte(b[end]) || (b[end] == b'.' && (end + 1 >= b.len() || !b[end + 1].is_ascii_alphanumeric()));
        if before && after { out.push((pos, end)); }
        from = end;
    }
    out
}

/// Znane nazwy do maskowania: (rodzaj, wartość). Hosty z profili, sesji i aliasów, loginy z profili i sesji.
fn known_names(state: &AppState) -> Vec<(&'static str, String)> {
    let mut names: Vec<(&'static str, String)> = Vec::new();
    let mut push = |kind: &'static str, value: &str| {
        let value = value.trim();
        if value.len() < 3 || public_ip(value) || value.parse::<std::net::IpAddr>().is_ok() { return; }
        if kind == "user" && GENERIC_USERS.contains(&value.to_ascii_lowercase().as_str()) { return; }
        if !names.iter().any(|(_, v)| v == value) { names.push((kind, value.to_string())); }
    };
    let rows: Vec<(String, String)> = state.with_read(|db| {
        let mut out = Vec::new();
        if let Ok(mut stmt) = db.prepare("SELECT target,username FROM ssh_profiles") {
            out.extend(stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.filter_map(Result::ok));
        }
        if let Ok(mut stmt) = db.prepare("SELECT title,'' FROM project_memory WHERE kind='ssh'") {
            out.extend(stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.filter_map(Result::ok));
        }
        Ok(out)
    }).unwrap_or_default();
    for (target, user) in rows {
        let (login, host) = target.rsplit_once('@').map(|(u, h)| (u.to_string(), h.to_string())).unwrap_or((String::new(), target));
        push("host", &host);
        push("user", &login);
        push("user", &user);
    }
    for target in state.ssh_terminal.remote_targets() {
        let (login, host) = target.rsplit_once('@').map(|(u, h)| (u.to_string(), h.to_string())).unwrap_or((String::new(), target));
        push("host", &host);
        push("user", &login);
    }
    // Dłuższe nazwy najpierw: „db-prod-01.firma” przed „db-prod-01”.
    names.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    names
}

/// Mapowanie wartość → zastępnik; brakujące zastępniki są tworzone i zapisywane.
fn alias_for(state: &AppState, cache: &mut HashMap<String, String>, kind: &str, real: &str) -> String {
    if let Some(alias) = cache.get(real) { return alias.clone(); }
    let label = match kind { "ip" => "IP", "user" => "USER", _ => "HOST" };
    let alias = state.with_db(|db| {
        if let Some(alias) = db.query_row("SELECT alias FROM pseudonyms WHERE real=?1", [real], |r| r.get::<_, String>(0)).optional()? { return Ok(alias); }
        let n: i64 = db.query_row("SELECT count(*)+1 FROM pseudonyms WHERE kind=?1", [kind], |r| r.get(0))?;
        let alias = format!("[{label}-{n}]");
        db.execute("INSERT INTO pseudonyms(real,kind,alias,created_at) VALUES(?1,?2,?3,?4)", params![real, kind, alias, now()])?;
        Ok(alias)
    }).unwrap_or_else(|_| format!("[{label}-?]"));
    cache.insert(real.to_string(), alias.clone());
    alias
}

fn replace_spans(text: &str, spans: &[(usize, usize, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (start, end, alias) in spans { out.push_str(&text[last..*start]); out.push_str(alias); last = *end; }
    out.push_str(&text[last..]);
    out
}

/// Maskuje jeden tekst. `names` z `known_names`.
fn mask_text(state: &AppState, cache: &mut HashMap<String, String>, names: &[(&'static str, String)], text: &str) -> String {
    if text.is_empty() { return String::new(); }
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    let taken = |spans: &mut Vec<(usize, usize, String)>, s: usize, e: usize, alias: String| {
        if spans.iter().all(|(a, b, _)| e <= *a || s >= *b) { spans.push((s, e, alias)); }
    };
    for (kind, name) in names {
        for (s, e) in word_spans(text, name) { let alias = alias_for(state, cache, kind, name); taken(&mut spans, s, e, alias); }
    }
    for (s, e) in ipv4_spans(text).into_iter().chain(ipv6_spans(text)) {
        let value = &text[s..e];
        if public_ip(value) { let alias = alias_for(state, cache, "ip", value); taken(&mut spans, s, e, alias); }
    }
    if spans.is_empty() { return text.to_string(); }
    spans.sort_by_key(|(s, _, _)| *s);
    replace_spans(text, &spans)
}

fn walk(value: &mut Value, f: &mut dyn FnMut(&str) -> String) {
    match value {
        Value::String(s) => { let next = f(s); if next != *s { *s = next; } }
        Value::Array(items) => items.iter_mut().for_each(|item| walk(item, f)),
        Value::Object(map) => map.iter_mut().for_each(|(_, item)| walk(item, f)),
        _ => {}
    }
}

/// Maskuje wszystkie napisy w treści żądania do dostawcy (bez kluczy obiektów).
pub fn mask_value(state: &AppState, value: &mut Value) {
    if !enabled(state) { return; }
    let names = known_names(state);
    let mut cache = HashMap::new();
    walk(value, &mut |text| mask_text(state, &mut cache, &names, text));
}

#[cfg(test)]
pub fn mask(state: &AppState, text: &str) -> String {
    if !enabled(state) { return text.to_string(); }
    let names = known_names(state);
    mask_text(state, &mut HashMap::new(), &names, text)
}

/// Przywraca prawdziwe wartości w tekście od modelu. Nieznane zastępniki zostają bez zmian.
pub fn unmask(state: &AppState, text: &str) -> String {
    if !text.contains('[') { return text.to_string(); }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut map: Option<HashMap<String, String>> = None;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find(']').filter(|e| *e <= 12);
        let token = end.map(|e| &tail[..=e]);
        let real = token.filter(|t| ["[IP-", "[HOST-", "[USER-"].iter().any(|p| t.starts_with(p)) && t[1..t.len() - 1].rsplit('-').next().is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty()))
            .and_then(|t| {
                let map = map.get_or_insert_with(|| state.with_read(|db| {
                    let mut stmt = db.prepare("SELECT alias,real FROM pseudonyms")?;
                    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<HashMap<_, _>>>()?;
                    Ok(rows)
                }).unwrap_or_default());
                map.get(t).cloned()
            });
        match (token, real) {
            (Some(t), Some(real)) => { out.push_str(&real); rest = &tail[t.len()..]; }
            _ => { out.push('['); rest = &tail[1..]; }
        }
    }
    out.push_str(rest);
    out
}

pub fn unmask_value(state: &AppState, value: &mut Value) {
    walk(value, &mut |text| unmask(state, text));
}

#[tauri::command]
pub fn privacy_pseudonyms(state: tauri::State<'_, std::sync::Arc<AppState>>) -> bool { enabled(&state) }
#[tauri::command]
pub fn set_privacy_pseudonyms(state: tauri::State<'_, std::sync::Arc<AppState>>, enabled: bool) -> Result<(), String> { set_enabled(&state, enabled) }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("t.sqlite3")).unwrap();
        (dir, state)
    }

    #[test]
    fn ip_detection_skips_versions_times_and_macs() {
        let spans = |t: &str| ipv4_spans(t).into_iter().chain(ipv6_spans(t)).map(|(s, e)| t[s..e].to_string()).collect::<Vec<_>>();
        assert_eq!(spans("inet 10.0.0.5/24 brd 10.0.0.255 scope global"), vec!["10.0.0.5", "10.0.0.255"]);
        assert_eq!(spans("wersja 1.2.3.4.5 oraz 10.0.26100.0 i 256.1.1.1"), Vec::<String>::new());
        assert_eq!(spans("o 12:30:45, MAC aa:bb:cc:dd:ee:ff"), Vec::<String>::new());
        assert_eq!(spans("inet6 fe80::a00:27ff:fe4e:66a1/64 i 2001:db8:0:0:0:0:0:1."), vec!["fe80::a00:27ff:fe4e:66a1", "2001:db8:0:0:0:0:0:1"]);
        assert_eq!(spans("http://192.168.1.10:8080/x"), vec!["192.168.1.10"]);
    }

    #[test]
    fn mask_and_unmask_roundtrip_with_known_ssh_names() {
        let (_d, state) = state();
        state.with_db(|db| db.execute("INSERT INTO ssh_profiles(id,name,group_name,target,password,username,port,host_key) VALUES('p','Prod','g','db-prod-01.example',0,'fixtureuser',22,'')", [])).unwrap();
        let names = known_names(&state);
        assert!(names.iter().any(|(k, v)| *k == "host" && v == "db-prod-01.example"), "{names:?}");
        let out = "fixtureuser@db-prod-01.example:~$ ip a\ninet 10.20.30.40/24 i lo 127.0.0.1, root ma dostęp; db-prod-01.example.";
        let masked = mask(&state, out);
        assert!(!masked.contains("10.20.30.40") && !masked.contains("fixtureuser") && !masked.contains("db-prod-01"), "{masked}");
        assert!(masked.contains("127.0.0.1") && masked.contains("root"), "{masked}");
        assert!(masked.contains("[IP-1]") && masked.contains("[HOST-1]") && masked.contains("[USER-1]"), "{masked}");
        // Stałe zastępniki i powrót do prawdziwych wartości (także w JSON odpowiedzi modelu).
        assert_eq!(mask(&state, "10.20.30.40"), "[IP-1]");
        assert_eq!(unmask(&state, &masked), out);
        let mut reply = json!({"proposal": {"command": "ping -c1 [IP-1] && ssh [USER-1]@[HOST-1] [IP-99] [nie]"}});
        unmask_value(&state, &mut reply);
        assert_eq!(reply["proposal"]["command"], "ping -c1 10.20.30.40 && ssh fixtureuser@db-prod-01.example [IP-99] [nie]");
        // Wyłączenie.
        set_enabled(&state, false).unwrap();
        assert_eq!(mask(&state, "10.20.30.40"), "10.20.30.40");
        let mut body = json!({"messages": [{"content": "10.20.30.40"}]});
        mask_value(&state, &mut body);
        assert_eq!(body["messages"][0]["content"], "10.20.30.40");
    }
}
