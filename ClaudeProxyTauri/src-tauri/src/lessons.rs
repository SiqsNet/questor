//! Wnioski z debaty: krótkie lekcje zapisane jako referencje w bibliotece (migracja 9 `debate-lessons`).
//!
//! Przepływ: „Zapisz wnioski” pod wynikiem debaty → autor wyniku (moderator albo wykonawca) proponuje 1–5 lekcji
//! (`draft`) → użytkownik je edytuje → `save` zapisuje je jako referencje `debata://<id>/<n>` ze statusem
//! `unconfirmed` i zakresem = folder roboczy rozmowy. Dobór do kontekstu (`knowledge::build_scoped`) pokazuje modelowi
//! status, a materiał z zakresem trafia tylko do rozmów w tym folderze. Potwierdzenie: `set_status` (biblioteka).
use crate::store::{id, now, AppState};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Lesson { pub title: String, pub content: String }

pub(crate) const LESSONS_SYSTEM: &str = r#"Z wyniku debaty o pracy agenta w terminalu wyciągasz krótkie wnioski na przyszłość. Odpowiadasz po polsku.
Wniosek ma być ogólny i przydatny przy podobnym zadaniu w tym projekcie, a nie streszczeniem tej debaty. Pomiń koszty, numery wersji debaty i szczegóły jednorazowe.
Każdy wniosek: "tytuł" (do 80 znaków, nazwa sytuacji), "sytuacja" (kiedy ma zastosowanie), "co_działa" (sprawdzone podejście), "czego_unikać", "jak_sprawdzić" (polecenie albo kryterium weryfikacji). Najwyżej 5 wniosków, każde pole do 400 znaków. Gdy wynik nie zawiera nic wartego zapamiętania, zwróć pustą listę.
Odpowiedz WYŁĄCZNIE obiektem JSON: {"wnioski": [{"tytuł": "…", "sytuacja": "…", "co_działa": "…", "czego_unikać": "…", "jak_sprawdzić": "…"}]}"#;

/// Lekcje z odpowiedzi modelu: treść jako krótki Markdown z polami.
pub(crate) fn parse_lessons(text: &str) -> Result<Vec<Lesson>, String> { parse_lessons_limit(text, 5) }

/// Jak `parse_lessons`, z własnym limitem liczby wniosków (wnioski z zadań autonomicznych: do 10).
pub(crate) fn parse_lessons_limit(text: &str, limit: usize) -> Result<Vec<Lesson>, String> {
    let value = crate::debate::extract_json(text)?;
    let items = value.get("wnioski").or_else(|| value.get("lessons")).and_then(Value::as_array).ok_or("brak listy „wnioski”")?;
    let field = |item: &Value, names: &[&str]| names.iter().find_map(|n| item.get(*n).and_then(Value::as_str)).unwrap_or("").trim().chars().take(600).collect::<String>();
    Ok(items.iter().take(limit).filter_map(|item| {
        let title: String = field(item, &["tytuł", "tytul", "title"]).chars().take(80).collect();
        if title.is_empty() { return None; }
        let parts = [("Sytuacja", field(item, &["sytuacja", "situation"])), ("Co działa", field(item, &["co_działa", "co_dziala", "works"])),
            ("Czego unikać", field(item, &["czego_unikać", "czego_unikac", "avoid"])), ("Jak sprawdzić", field(item, &["jak_sprawdzić", "jak_sprawdzic", "verify"]))];
        let content = parts.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("**{k}:** {v}")).collect::<Vec<_>>().join("\n");
        Some(Lesson { title, content })
    }).collect())
}

fn result_payload(state: &AppState, debate: &str) -> Result<(String, String, Value), String> {
    let (conv, settings, payload): (String, String, Option<String>) = state.with_read(|db| db.query_row(
        "SELECT d.conversation_id,d.settings_json,(SELECT payload FROM debate_turns WHERE debate_id=d.id AND speaker='result' ORDER BY rowid DESC LIMIT 1) FROM debates d WHERE d.id=?1",
        [debate], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional())?.ok_or("Nie znaleziono debaty.")?;
    let payload = payload.and_then(|p| serde_json::from_str::<Value>(&p).ok()).ok_or("Debata nie ma jeszcze wyniku.")?;
    Ok((conv, settings, payload))
}

/// Propozycja wniosków od autora wyniku debaty (do edycji przed zapisem).
pub async fn draft(state: Arc<AppState>, debate: &str) -> Result<Vec<Lesson>, String> {
    let (conv, settings, payload) = result_payload(&state, debate)?;
    let settings: crate::debate::Settings = serde_json::from_str(&settings).unwrap_or_default();
    let author = crate::debate::result_author(&state, &conv, &settings)?;
    let purpose = format!("{}_debate_lessons", author.kind().key());
    let prompt = format!("# Wynik debaty\n{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
    let (text, _) = author.ask(&state, &conv, &purpose, Arc::new(AtomicBool::new(false)), LESSONS_SYSTEM, &prompt).await?;
    parse_lessons(&text).map_err(|e| format!("Model nie zwrócił wniosków w oczekiwanym formacie ({e})."))
}

/// Zapis wniosków jako referencji w bibliotece. Ponowny zapis dla tej samej debaty zastępuje poprzednie wnioski.
pub fn save(state: &AppState, debate: &str, lessons: &[Lesson]) -> Result<usize, String> {
    let (conv, _, _) = result_payload(state, debate)?;
    let lessons: Vec<&Lesson> = lessons.iter().filter(|l| !l.title.trim().is_empty() && !l.content.trim().is_empty()).collect();
    if lessons.is_empty() { return Err("Dodaj co najmniej jeden wniosek z tytułem i treścią.".into()); }
    if lessons.len() > 10 { return Err("Najwyżej 10 wniosków naraz.".into()); }
    let folder: String = state.with_read(|db| db.query_row("SELECT working_directory FROM conversations WHERE id=?1", [&conv], |r| r.get(0)))?;
    let scope = crate::core::normalize_directory(&folder).unwrap_or_default();
    let time = now();
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        tx.execute("DELETE FROM knowledge_documents WHERE source_path LIKE ?1", [format!("debata://{debate}/%")])?;
        for (n, lesson) in lessons.iter().enumerate() {
            let title: String = lesson.title.trim().chars().take(120).collect();
            let content = crate::store::redact(lesson.content.trim());
            tx.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at,always,status,scope) VALUES(?1,?2,'reference',?3,?4,1,?5,0,'unconfirmed',?6)",
                params![id(), title, format!("debata://{debate}/{}", n + 1), content, time, scope])?;
        }
        tx.commit()
    })?;
    let _ = state.log("info", "knowledge", "debate_lessons", "success", Some(&conv), json!({"debate_id": debate, "count": lessons.len(), "scope": scope}), "Zapisano wnioski z debaty w bibliotece");
    state.changed();
    Ok(lessons.len())
}

pub fn set_status(state: &AppState, document: &str, status: &str) -> Result<(), String> {
    if !["unconfirmed", "confirmed"].contains(&status) { return Err("Nieznany status wniosku.".into()); }
    let changed = state.with_db(|db| db.execute("UPDATE knowledge_documents SET status=?2 WHERE id=?1 AND status<>''", params![document, status]))?;
    if changed == 0 { return Err("To nie jest wniosek z debaty.".into()); }
    state.changed();
    Ok(())
}

/// Niepotwierdzone wnioski z wcześniejszych debat tej rozmowy (przypomnienie w wyniku kolejnej debaty).
pub fn pending_in_conversation(state: &AppState, conv: &str, current: &str) -> Result<i64, String> {
    state.with_read(|db| db.query_row("SELECT count(*) FROM knowledge_documents k JOIN debates d ON k.source_path LIKE 'debata://' || d.id || '/%'
        WHERE d.conversation_id=?1 AND d.id<>?2 AND k.status='unconfirmed'", params![conv, current], |r| r.get(0)))
}

#[tauri::command]
pub async fn debate_lessons_draft(state: tauri::State<'_, Arc<AppState>>, debate_id: String) -> Result<Vec<Lesson>, String> { draft(state.inner().clone(), &debate_id).await }
#[tauri::command]
pub fn debate_lessons_save(state: tauri::State<'_, Arc<AppState>>, debate_id: String, lessons: Vec<Lesson>) -> Result<usize, String> { save(&state, &debate_id, &lessons) }
#[tauri::command]
pub fn lesson_set_status(state: tauri::State<'_, Arc<AppState>>, id: String, status: String) -> Result<(), String> { set_status(&state, &id, &status) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lessons_formats_fields_and_skips_untitled() {
        let lessons = parse_lessons(r#"{"wnioski":[{"tytuł":"Restart usługi po zmianie konfiguracji","sytuacja":"zmiana pliku .conf","co_działa":"systemctl reload","czego_unikać":"","jak_sprawdzić":"systemctl status x"},{"tytuł":"","sytuacja":"x"}]}"#).unwrap();
        assert_eq!(lessons.len(), 1);
        assert_eq!(lessons[0].content, "**Sytuacja:** zmiana pliku .conf\n**Co działa:** systemctl reload\n**Jak sprawdzić:** systemctl status x");
        assert!(parse_lessons(r#"{"wnioski":[]}"#).unwrap().is_empty());
        assert!(parse_lessons("bez json").is_err());
    }

    #[test]
    fn saved_lessons_are_scoped_unconfirmed_and_marked_in_context() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("t.sqlite3")).unwrap();
        let work = tempfile::tempdir().unwrap();
        let folder = crate::core::normalize_directory(&work.path().to_string_lossy()).unwrap();
        let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
        let other = state.create().unwrap()["id"].as_str().unwrap().to_string();
        state.with_db(|db| {
            db.execute("UPDATE conversations SET working_directory=?2 WHERE id=?1", params![conv, folder])?;
            db.execute("INSERT INTO debates(id,conversation_id,settings_json,status,created_at,updated_at) VALUES('d1',?1,'{}','agreed','t','t')", [&conv])?;
            db.execute("INSERT INTO debate_turns(id,debate_id,round,speaker,provider,payload,created_at) VALUES('r1','d1',1,'result','app','{\"ocena\":\"o\"}','t')", [])
        }).unwrap();
        let lesson = Lesson { title: "Restart nginx po zmianie certyfikatu".into(), content: "**Co działa:** nginx -t && systemctl reload nginx".into() };
        assert!(save(&state, "d1", &[Lesson { title: " ".into(), content: "x".into() }]).is_err());
        assert_eq!(save(&state, "d1", &[lesson.clone(), lesson.clone()]).unwrap(), 2);
        // Ponowny zapis zastępuje wnioski tej debaty.
        assert_eq!(save(&state, "d1", &[lesson]).unwrap(), 1);
        let docs = crate::knowledge::list(&state).unwrap();
        let doc = docs.as_array().unwrap().iter().find(|d| d["source_path"] == "debata://d1/1").unwrap().clone();
        assert_eq!((doc["status"].as_str(), doc["scope"].as_str(), doc["enabled"].as_bool()), (Some("unconfirmed"), Some(folder.as_str()), Some(true)));
        // Kontekst: w rozmowie z tym folderem jest, z oznaczeniem statusu; w innej rozmowie nie.
        let text = crate::knowledge::for_turn(&state, &conv, "restart nginx certyfikat", "test").unwrap();
        assert!(text.contains("WNIOSEK Z DEBATY (niepotwierdzony"), "{text}");
        assert!(crate::knowledge::for_turn(&state, &other, "restart nginx certyfikat", "test").unwrap().is_empty());
        set_status(&state, doc["id"].as_str().unwrap(), "confirmed").unwrap();
        assert!(crate::knowledge::for_turn(&state, &conv, "nginx certyfikat restart", "test2").unwrap().contains("(potwierdzony w praktyce)"));
        assert!(set_status(&state, "builtin-app-api", "confirmed").is_err());
        assert_eq!(pending_in_conversation(&state, &conv, "d2").unwrap(), 0);
    }
}
