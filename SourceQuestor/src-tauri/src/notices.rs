//! Powiadomienia aplikacji pokazywane w prawym górnym rogu okna (jak systemowe).
//!
//! Polityka (22.11.2026): każde powiadomienie ma klucz (`job:<id>`, `autonomy_settings`…), a nowe z tym samym kluczem zastępuje stare,
//! więc ten sam problem nie mnoży kart. Poziomy `error` i `warning` zostają widoczne, dopóki użytkownik ich nie zamknie albo problem
//! nie zniknie (zapis naprawionego zadania zdejmuje powiadomienie); `info` interfejs sam chowa po kilkunastu sekundach. Powiadomienia
//! czekają w pamięci procesu, więc te z przeglądu po starcie trafiają do okna, które otworzy się później (`notices_list`).
//! Każde jest też wpisem w dzienniku aplikacji (kategoria `notice`).

use crate::store::{now, AppState};
use serde::Serialize;
use serde_json::json;
use std::sync::{Arc, Mutex};

const MAX_NOTICES: usize = 50;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Notice { pub key: String, pub level: String, pub source: String, pub title: String, pub text: String, pub created_at: String }

#[derive(Default)]
pub struct Notices(Mutex<Vec<Notice>>);

fn normalize(level: &str) -> &'static str { match level { "error" => "error", "warning" | "warn" => "warning", _ => "info" } }

/// Dodaje albo zastępuje powiadomienie o danym kluczu, wysyła je do okna i zapisuje w dzienniku.
pub fn push(state: &AppState, level: &str, source: &str, key: &str, title: &str, text: &str) {
    let level = normalize(level);
    let notice = Notice { key: key.into(), level: level.into(), source: source.into(), title: title.into(), text: text.into(), created_at: now() };
    {
        let mut list = state.notices.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        list.retain(|n| n.key != key);
        list.push(notice.clone());
        if list.len() > MAX_NOTICES { let excess = list.len() - MAX_NOTICES; list.drain(..excess); }
    }
    let _ = state.log(if level == "info" { "info" } else if level == "warning" { "warn" } else { "error" }, "notice", source, level, None,
        json!({"key": key, "title": title}), text);
    state.emit("app_notice", json!(notice));
}

/// Zdejmuje powiadomienie o danym kluczu (np. po naprawie zadania) i informuje okno.
pub fn dismiss_key(state: &AppState, key: &str) {
    let removed = {
        let mut list = state.notices.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = list.len();
        list.retain(|n| n.key != key);
        before != list.len()
    };
    if removed { state.emit("app_notice_dismissed", json!({"key": key})); }
}

pub fn list(state: &AppState) -> Vec<Notice> { state.notices.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone() }

/// Przegląd po starcie aplikacji: uszkodzone ustawienia autonomii oraz stan zadań harmonogramu i crona.
pub fn startup_review(state: &AppState) {
    if let Err(error) = crate::autonomy::settings(state) {
        if error.starts_with(crate::autonomy::SETTINGS_CORRUPT) {
            push(state, "error", "settings", "autonomy_settings", "Uszkodzone ustawienia trybu autonomicznego", &error);
        }
    }
    if let Err(error) = crate::jobs::startup_review(state) {
        push(state, "error", "jobs", "jobs_review", "Nie udało się sprawdzić zadań harmonogramu", &error);
    }
}

#[tauri::command]
pub fn notices_list(state: tauri::State<'_, Arc<AppState>>) -> Vec<Notice> { list(&state) }

#[tauri::command]
pub fn notice_dismiss(state: tauri::State<'_, Arc<AppState>>, key: String) { dismiss_key(&state, &key); }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_key_replaces_and_dismiss_removes() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("notices.sqlite3")).unwrap();
        push(&state, "warn", "jobs", "job:1", "A", "pierwsze");
        push(&state, "error", "jobs", "job:1", "A", "drugie");
        push(&state, "info", "jobs", "job:2", "B", "inne");
        let all = list(&state);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].key, "job:1");
        assert_eq!((all[0].level.as_str(), all[0].text.as_str()), ("error", "drugie"));
        dismiss_key(&state, "job:1");
        assert_eq!(list(&state).iter().map(|n| n.key.as_str()).collect::<Vec<_>>(), vec!["job:2"]);
    }

    #[test]
    fn list_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("notices-cap.sqlite3")).unwrap();
        for i in 0..MAX_NOTICES + 5 { push(&state, "info", "t", &format!("k{i}"), "t", "x"); }
        assert_eq!(list(&state).len(), MAX_NOTICES);
        assert_eq!(list(&state)[0].key, "k5");
    }
}
