//! Automatyczne zatwierdzanie kart („Wykonaj zawsze”) po stronie backendu.
//!
//! Wcześniej kolejną kartę zatwierdzał efekt w React, ale tylko dla otwartej rozmowy: po wyjściu z czatu
//! praca stawała i wznawiała się dopiero po powrocie. Teraz po zakończeniu kroku backend sprawdza, czy
//! rozmowa ma włączone zatwierdzanie (globalne albo per rozmowa), i sam zatwierdza oczekującą kartę.
//! Pomijane są: rozmowy sterowane autonomią (`autonomy.rs`), Claude Code/Codex (własny przepływ zgód),
//! karty przeglądarki (zawsze ręcznie), zlecenia, odczyty debaty i pytania agenta. Karta, której zatwierdzenie
//! zakończyło się błędem, zostaje do ręcznej decyzji.
use crate::store::AppState;
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Górna granica kroków jednego przebiegu (zabezpieczenie przed pętlą bez końca).
const MAX_STEPS: usize = 500;

fn running() -> &'static Mutex<HashSet<String>> { static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new(); SET.get_or_init(Default::default) }
fn failed() -> &'static Mutex<HashSet<String>> { static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new(); SET.get_or_init(Default::default) }

struct Claim(String);
impl Drop for Claim { fn drop(&mut self) { if let Ok(mut set) = running().lock() { set.remove(&self.0); } } }

/// Karty odczytu skilli i pamięci zatwierdzały się zawsze, także bez „Wykonaj zawsze”.
fn is_skill_read(script: &str) -> bool {
    serde_json::from_str::<Value>(script).ok().and_then(|v| v["kind"].as_str().map(|k| matches!(k, "load_skill" | "read_skill_file" | "search_library" | "read_reference" | "memory_search" | "memory_read"))).unwrap_or(false)
}

fn conversation_enabled(state: &AppState, conv: &str) -> Result<bool, String> {
    if state.auto_approve_powershell()? { return Ok(true); }
    let value = state.with_read(|db| db.query_row("SELECT value FROM settings WHERE key=?1", [format!("conversation_auto_approve:{conv}")], |r| r.get::<_, String>(0)).optional())?;
    Ok(value.as_deref() == Some("1"))
}

/// Id najstarszej karty, którą backend może zatwierdzić sam; `None`, gdy rozmowa tego nie wymaga albo karta czeka na człowieka.
pub(crate) fn next_card(state: &AppState, conv: &str) -> Result<Option<String>, String> {
    if crate::autonomy::should_drive(state, conv, true) { return Ok(None); }
    if matches!(state.provider(conv)?.as_str(), "claude_code" | "codex") { return Ok(None); }
    let archived = state.with_read(|db| db.query_row("SELECT archived FROM conversations WHERE id=?1", [conv], |r| r.get::<_, bool>(0)).optional())?;
    if archived != Some(false) { return Ok(None); }
    let card = state.with_read(|db| db.query_row(
        "SELECT id,kind,script,browser_grant IS NOT NULL FROM tool_runs WHERE conversation_id=?1 AND status='pending_approval' ORDER BY created_at,rowid LIMIT 1",
        [conv], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?))).optional())?;
    let Some((id, kind, script, browser)) = card else { return Ok(None) };
    if browser || matches!(kind.as_str(), "browser" | "delegate" | "debate_read" | "claude_code_tool" | "codex_tool") { return Ok(None); }
    if serde_json::from_str::<Value>(&script).ok().is_some_and(|v| v["request_kind"] == "question") { return Ok(None); }
    if failed().lock().map(|set| set.contains(&id)).unwrap_or(true) { return Ok(None); }
    if kind=="diagnostics" {
        if let Some(decision)=crate::results::read_decision(state,conv,&script) {
            return Ok(if decision==crate::autonomy::Decision::Auto {Some(id)} else {None});
        }
    }
    if is_skill_read(&script) || conversation_enabled(state, conv)? { Ok(Some(id)) } else { Ok(None) }
}

/// Uruchamia w tle zatwierdzanie kart rozmowy (jeden przebieg na rozmowę). Wywołuj po zakończeniu kroku lub tury.
pub fn kick(state: Arc<AppState>, conv: &str) {
    let conv = conv.to_string();
    tauri::async_runtime::spawn(async move { drive(state, conv).await; });
}

async fn drive(state: Arc<AppState>, conv: String) {
    {
        let Ok(mut set) = running().lock() else { return };
        if !set.insert(conv.clone()) { return; }
    }
    let _claim = Claim(conv.clone());
    for _ in 0..MAX_STEPS {
        // Tura, która wywołała kick, zwalnia blokadę zadania chwilę później.
        let mut waited = 0;
        while state.active.lock().map(|active| active.is_some()).unwrap_or(true) {
            waited += 1;
            if waited > 100 { return; }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Ok(Some(card)) = next_card(&state, &conv) else { return };
        let _ = state.log("info", "auto_approve", "approve", "started", Some(&conv), json!({"tool_run_id": card}), "Automatyczne zatwierdzenie karty w tle");
        if let Err(error) = crate::core::approve(state.clone(), card.clone()).await {
            if let Ok(mut set) = failed().lock() { set.insert(card.clone()); }
            let _ = state.log("warn", "auto_approve", "approve", "error", Some(&conv), json!({"tool_run_id": card}), &format!("Nie zatwierdzono automatycznie: {error}"));
            return;
        }
        // Zatrzymanie przez użytkownika kończy przebieg; kolejne karty czekają na ręczną decyzję.
        let status = state.with_read(|db| db.query_row("SELECT status FROM tool_runs WHERE id=?1", [&card], |r| r.get::<_, String>(0)).optional()).ok().flatten();
        if matches!(status.as_deref(), Some("cancelled" | "interrupted")) { return; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{id, now};
    use rusqlite::params;

    fn fixture(script: &str, kind: &str) -> (Arc<AppState>, String, String) {
        let dir = std::env::temp_dir().join(format!("auto-approve-{}", id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(AppState::open(&dir.join("state.sqlite3")).unwrap());
        let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
        let msg = state.append(&conv, "assistant", "krok", "success").unwrap();
        let card = id();
        state.with_db(|db| db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,kind) VALUES(?1,?2,?3,'t',?4,'','pending_approval',1,?5,?6)", params![card, msg, conv, script, now(), kind])).unwrap();
        (state, conv, card)
    }

    #[test]
    fn nothing_is_approved_without_the_setting() {
        let (state, conv, _) = fixture("pwd", "powershell");
        assert_eq!(next_card(&state, &conv).unwrap(), None);
    }

    #[test]
    fn card_is_approved_when_conversation_has_always() {
        let (state, conv, card) = fixture("pwd", "powershell");
        state.set_conversation_auto_approve(&conv, true).unwrap();
        assert_eq!(next_card(&state, &conv).unwrap(), Some(card.clone()));
        failed().lock().unwrap().insert(card);
        assert_eq!(next_card(&state, &conv).unwrap(), None);
    }

    #[test]
    fn delegations_and_questions_stay_manual() {
        let (state, conv, _) = fixture("{}", "delegate");
        state.set_conversation_auto_approve(&conv, true).unwrap();
        assert_eq!(next_card(&state, &conv).unwrap(), None);
        let (state, conv, _) = fixture(r#"{"request_kind":"question"}"#, "powershell");
        state.set_conversation_auto_approve(&conv, true).unwrap();
        assert_eq!(next_card(&state, &conv).unwrap(), None);
    }

    #[test]
    fn skill_reads_need_no_setting() {
        let (state, conv, card) = fixture(r#"{"kind":"load_skill"}"#, "powershell");
        assert_eq!(next_card(&state, &conv).unwrap(), Some(card));
    }
}
