//! Autonauka agenta: wnioski z zadań autonomicznych (spec 2026-11-21, punkt 8).

use crate::autonomy::{Driven, End, LearningMode, Settings};
use crate::lessons::Lesson;
use crate::openrouter::Provider;
use crate::store::{id, now, redact, AppState};
use rusqlite::{params, OptionalExtension};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) const TASK_LESSONS_SYSTEM: &str = r#"Z przebiegu zadania wykonanego przez agenta na komputerze wyciągasz krótkie wnioski na przyszłość. Odpowiadasz po polsku.
Wniosek ma być ogólny i przydatny przy podobnym zadaniu w tym folderze lub projekcie, a nie streszczeniem tego zadania. Pomiń jednorazowe szczegóły, sekrety, hasła i prywatne dane.
Szczególnie cenne: co zadziałało po błędach, czego unikać, jak szybko zweryfikować wynik. Nie wymyślaj wniosków, których przebieg nie potwierdza.
Każdy wniosek: "tytuł" (do 80 znaków, nazwa sytuacji), "sytuacja" (kiedy ma zastosowanie), "co_działa" (sprawdzone podejście), "czego_unikać", "jak_sprawdzić" (polecenie albo kryterium weryfikacji).
Odpowiedz WYŁĄCZNIE obiektem JSON: {"wnioski": [{"tytuł": "…", "sytuacja": "…", "co_działa": "…", "czego_unikać": "…", "jak_sprawdzić": "…"}]}"#;

fn clip(text: &str, limit: usize) -> String { text.chars().take(limit).collect() }

/// Materiał dla modelu: polecenie użytkownika, przebieg kroków, zakończenie i błędy bieżącej tury. Całość po `redact`.
fn material(state: &AppState, conv: &str, driven: &Driven) -> Result<String, String> {
    let last = |role: &str| state.with_read(|db| db.query_row("SELECT content FROM messages WHERE conversation_id=?1 AND role=?2 ORDER BY rowid DESC LIMIT 1", [conv, role], |r| r.get::<_, String>(0)).optional());
    let prompt = last("user")?.unwrap_or_default();
    let progress = crate::core::turn_progress(state, conv)?.unwrap_or_default();
    let ending = match &driven.end {
        End::Final => format!("Zadanie zakończone odpowiedzią:\n{}", clip(&last("assistant")?.unwrap_or_default(), 4000)),
        End::Budget(_) => "Pracę zatrzymał budżet zadania (zadanie niedokończone).".to_string(),
        _ => "Pracę zatrzymano po kolejnych błędach narzędzi (zadanie niedokończone).".to_string(),
    };
    let problems: Vec<String> = state.with_read(|db| {
        let mut stmt = db.prepare("SELECT content FROM messages WHERE conversation_id=?1 AND role='system' AND (content LIKE '[TOOL_%' OR content LIKE '[BUDGET%' OR content LIKE '[NO_PROGRESS]%')
            AND rowid>(SELECT coalesce(max(rowid),0) FROM messages WHERE conversation_id=?1 AND role='user') ORDER BY rowid DESC LIMIT 6")?;
        let rows = stmt.query_map([conv], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>();
        rows
    })?;
    let problems = problems.iter().map(|p| clip(p, 300)).collect::<Vec<_>>().join("\n");
    Ok(clip(&redact(&format!("# Zadanie użytkownika\n{}\n\n# Przebieg ({} kroków)\n{progress}\n\n# Zakończenie\n{ending}\n\n# Błędy i ostrzeżenia\n{problems}", clip(&prompt, 4000), driven.steps)), 20_000))
}

fn store_draft(state: &AppState, conv: &str, task: &str, lessons: &[Lesson]) -> Result<(), String> {
    let text = serde_json::to_string(lessons).map_err(|e| e.to_string())?;
    state.with_db(|db| db.execute("INSERT INTO task_lessons(task_id,conversation_id,lessons_json,status,created_at) VALUES(?1,?2,?3,'draft',?4)
        ON CONFLICT(task_id) DO UPDATE SET lessons_json=excluded.lessons_json,status='draft',created_at=excluded.created_at", params![task, conv, text, now()]))?;
    Ok(())
}

/// Po zadaniu autonomicznym: model proponuje wnioski. `suggest` zapisuje szkic do decyzji użytkownika, `auto` zapisuje od razu jako niepotwierdzone.
/// Nie wywołuje modelu, gdy tryb to `off`, zadanie anulowano, czeka na zgodę albo miało mniej kroków niż `learning_min_steps`. Błędy są logowane.
pub async fn after_task(state: &Arc<AppState>, conv: &str, task: &str, driven: &Driven, provider: Option<Provider>, cancel: Arc<AtomicBool>, settings: &Settings) -> Result<(), String> {
    if settings.learning_mode == LearningMode::Off || cancel.load(Ordering::SeqCst) { return Ok(()); }
    if matches!(driven.end, End::Cancelled | End::WaitingApproval(_)) || driven.steps < settings.learning_min_steps { return Ok(()); }
    let log_error = |message: String| { let _ = state.log("warning", "knowledge", "task_lessons", "error", Some(conv), json!({"task_id": task}), &message); };
    let prompt = material(state, conv, driven)?;
    let text = match crate::autonomy::ask_plain(state,conv,provider,cancel.clone(),crate::openrouter::TextRequest{model:None,purpose:"task_lessons",max_output:None,system:TASK_LESSONS_SYSTEM,prompt:&prompt}).await {
        Ok(text) => text,
        Err(error) => { log_error(format!("Nie udało się przygotować wniosków z zadania: {error}")); return Ok(()); }
    };
    if cancel.load(Ordering::SeqCst) { return Ok(()); }
    let lessons = match crate::lessons::parse_lessons_limit(&text, settings.learning_max_lessons as usize) {
        Ok(lessons) if !lessons.is_empty() => lessons,
        Ok(_) => return Ok(()),
        Err(error) => { log_error(format!("Model nie zwrócił wniosków w oczekiwanym formacie ({error}).")); return Ok(()); }
    };
    let lessons: Vec<Lesson> = lessons.into_iter().map(|l| Lesson { title: redact(&l.title), content: redact(&l.content) }).collect();
    store_draft(state, conv, task, &lessons)?;
    if settings.learning_mode == LearningMode::Auto {
        if let Err(error) = save(state, task, &lessons) { log_error(error); }
    } else {
        let _ = crate::task_events::publish(state, task, Some(conv), "lessons.drafted", "success", json!({"count": lessons.len()}));
        state.changed();
    }
    Ok(())
}

/// Szkic (lub zapisane) wnioski zadania do edycji w oknie.
pub fn draft(state: &AppState, task: &str) -> Result<Vec<Lesson>, String> {
    let text: String = state.with_read(|db| db.query_row("SELECT lessons_json FROM task_lessons WHERE task_id=?1", [task], |r| r.get(0)).optional())?.ok_or("Nie znaleziono wniosków tego zadania.")?;
    serde_json::from_str(&text).map_err(|e| format!("Uszkodzony szkic wniosków: {e}"))
}

/// Zapis wniosków jako referencji `zadanie://<task>/<n>` (status `unconfirmed`, zakres = folder rozmowy). Ponowny zapis zastępuje poprzednie.
pub fn save(state: &AppState, task: &str, lessons: &[Lesson]) -> Result<usize, String> {
    let conv: String = state.with_read(|db| db.query_row("SELECT conversation_id FROM task_lessons WHERE task_id=?1", [task], |r| r.get(0)).optional())?.ok_or("Nie znaleziono wniosków tego zadania.")?;
    let lessons: Vec<&Lesson> = lessons.iter().filter(|l| !l.title.trim().is_empty() && !l.content.trim().is_empty()).collect();
    if lessons.is_empty() { return Err("Dodaj co najmniej jeden wniosek z tytułem i treścią.".into()); }
    if lessons.len() > 10 { return Err("Najwyżej 10 wniosków naraz.".into()); }
    let folder: String = state.with_read(|db| db.query_row("SELECT working_directory FROM conversations WHERE id=?1", [&conv], |r| r.get(0)))?;
    let scope = crate::core::normalize_directory(&folder).unwrap_or_default();
    let time = now();
    let stored = serde_json::to_string(&lessons).map_err(|e| e.to_string())?;
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        tx.execute("DELETE FROM knowledge_documents WHERE source_path LIKE ?1", [format!("zadanie://{task}/%")])?;
        for (n, lesson) in lessons.iter().enumerate() {
            let title: String = lesson.title.trim().chars().take(120).collect();
            tx.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at,always,status,scope) VALUES(?1,?2,'reference',?3,?4,1,?5,0,'unconfirmed',?6)",
                params![id(), title, format!("zadanie://{task}/{}", n + 1), redact(lesson.content.trim()), time, scope])?;
        }
        tx.execute("UPDATE task_lessons SET status='saved',lessons_json=?2 WHERE task_id=?1", params![task, stored])?;
        tx.commit()
    })?;
    let _ = state.log("info", "knowledge", "task_lessons", "success", Some(&conv), json!({"task_id": task, "count": lessons.len(), "scope": scope}), "Zapisano wnioski z zadania w bibliotece");
    state.changed();
    Ok(lessons.len())
}

pub fn dismiss(state: &AppState, task: &str) -> Result<(), String> {
    let changed = state.with_db(|db| db.execute("UPDATE task_lessons SET status='dismissed' WHERE task_id=?1 AND status='draft'", [task]))?;
    if changed == 0 { return Err("Nie znaleziono szkicu wniosków tego zadania.".into()); }
    state.changed();
    Ok(())
}

/// Zadania rozmowy ze szkicami wniosków czekającymi na decyzję.
pub fn pending(state: &AppState, conv: &str) -> Result<Vec<String>, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare("SELECT task_id FROM task_lessons WHERE conversation_id=?1 AND status='draft' ORDER BY created_at")?;
        let rows = stmt.query_map([conv], |r| r.get(0))?.collect();
        rows
    })
}

type S<'a> = tauri::State<'a, Arc<AppState>>;
#[tauri::command]
pub fn task_lessons_pending(state: S<'_>, conversation_id: String) -> Result<Vec<String>, String> { pending(&state, &conversation_id) }
#[tauri::command]
pub fn task_lessons_draft(state: S<'_>, task_id: String) -> Result<Vec<Lesson>, String> { draft(&state, &task_id) }
#[tauri::command]
pub fn task_lessons_save(state: S<'_>, task_id: String, lessons: Vec<Lesson>) -> Result<usize, String> { save(&state, &task_id, &lessons) }
#[tauri::command]
pub fn task_lessons_dismiss(state: S<'_>, task_id: String) -> Result<(), String> { dismiss(&state, &task_id) }


#[cfg(test)]
mod tests {
    use super::*;
    use crate::autonomy::{Driven, End, LearningMode, Settings, Stop};
    use crate::openrouter::Provider;
    use crate::test_http::{Fixture, Reply};
    use serde_json::json;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    const KEY: &str = "sk-abcdefghijklmnopqrstuvwxyz1234567890";

    fn setup() -> (Arc<AppState>, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("lessons.sqlite3")).unwrap();
        crate::openrouter::save(&state, Provider::OpenAi, "m", "sk-fixture", false).unwrap();
        let conv = state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
        let folder = dir.path().to_string_lossy().to_string();
        state.with_db(|db| db.execute("UPDATE conversations SET working_directory=?2 WHERE id=?1", rusqlite::params![conv, folder])).unwrap();
        state.append(&conv, "user", &format!("Uporządkuj logi w projekcie. Klucz testowy {KEY}"), "success").unwrap();
        state.append(&conv, "assistant", "Gotowe: logi uporządkowane.", "success").unwrap();
        (Arc::new(state), conv, dir)
    }
    fn lessons_reply(count: usize, extra: &str) -> Reply {
        let items: Vec<_> = (1..=count).map(|n| json!({"tytuł": format!("Wniosek {n}"), "sytuacja": format!("Sytuacja {n} {extra}"), "co_działa": "Sprawdzone podejście", "czego_unikać": "Skrótów", "jak_sprawdzić": "ls -la"})).collect();
        Reply::json(json!({"status": "completed", "model": "m", "output": [{"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": json!({"wnioski": items}).to_string()}]}]}))
    }
    fn settings(mode: LearningMode) -> Settings { let mut s = Settings::default(); s.learning_mode = mode; s }
    fn driven(steps: u32, end: End) -> Driven { Driven { steps, end } }
    async fn run(state: &Arc<AppState>, conv: &str, driven: &Driven, cancel: bool, settings: &Settings, base: &str) -> Result<(), String> {
        let _guard = crate::openrouter::test_base_lock();
        *crate::openrouter::TEST_BASE.lock().unwrap() = Some(base.to_string());
        let result = after_task(state, conv, "task-1", driven, Some(Provider::OpenAi), Arc::new(AtomicBool::new(cancel)), settings).await;
        *crate::openrouter::TEST_BASE.lock().unwrap() = None;
        result
    }
    fn task_docs(state: &AppState) -> i64 { state.with_db(|db| db.query_row("SELECT count(*) FROM knowledge_documents WHERE source_path LIKE 'zadanie://%'", [], |r| r.get(0))).unwrap() }
    fn draft_status(state: &AppState) -> Option<String> {
        state.with_db(|db| db.query_row("SELECT status FROM task_lessons WHERE task_id='task-1'", [], |r| r.get(0)).optional()).unwrap()
    }

    #[tokio::test]
    async fn skipped_cases_never_call_the_model() {
        let (state, conv, _dir) = setup();
        for (mode, driven, cancel) in [
            (LearningMode::Off, driven(5, End::Final), false),
            (LearningMode::Suggest, driven(2, End::Final), false),
            (LearningMode::Suggest, driven(5, End::Cancelled), false),
            (LearningMode::Suggest, driven(5, End::Final), true),
            (LearningMode::Suggest, driven(5, End::WaitingApproval("x".into())), false),
        ] {
            let fixture = Fixture::start(vec![]).await;
            run(&state, &conv, &driven, cancel, &settings(mode), &fixture.base).await.unwrap();
            assert!(fixture.requests.lock().unwrap().is_empty(), "{mode:?} {driven:?}");
            fixture.finish().await;
        }
        assert_eq!(draft_status(&state), None);
        assert_eq!(task_docs(&state), 0);
    }

    #[tokio::test]
    async fn suggest_mode_stores_a_draft_and_not_library_documents() {
        let (state, conv, _dir) = setup();
        let fixture = Fixture::start(vec![lessons_reply(2, "")]).await;
        run(&state, &conv, &driven(4, End::Final), false, &settings(LearningMode::Suggest), &fixture.base).await.unwrap();
        fixture.finish().await;
        assert_eq!(draft_status(&state).as_deref(), Some("draft"));
        assert_eq!(task_docs(&state), 0);
        assert_eq!(pending(&state, &conv).unwrap(), vec!["task-1".to_string()]);
        let lessons = draft(&state, "task-1").unwrap();
        assert_eq!(lessons.len(), 2);
        assert_eq!(lessons[0].title, "Wniosek 1");
    }

    #[tokio::test]
    async fn auto_mode_saves_unconfirmed_lessons_scoped_to_the_folder() {
        let (state, conv, dir) = setup();
        let fixture = Fixture::start(vec![lessons_reply(2, "")]).await;
        run(&state, &conv, &driven(4, End::Stopped), false, &settings(LearningMode::Auto), &fixture.base).await.unwrap();
        fixture.finish().await;
        let rows: Vec<(String, String, String)> = state.with_db(|db| { let mut s = db.prepare("SELECT source_path,status,scope FROM knowledge_documents WHERE source_path LIKE 'zadanie://%' ORDER BY source_path")?;
            let r = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect(); r }).unwrap();
        let folder = crate::core::normalize_directory(&dir.path().to_string_lossy()).unwrap();
        assert_eq!(rows, vec![("zadanie://task-1/1".to_string(), "unconfirmed".to_string(), folder.clone()), ("zadanie://task-1/2".to_string(), "unconfirmed".to_string(), folder)]);
        assert_eq!(draft_status(&state).as_deref(), Some("saved"));
        assert!(pending(&state, &conv).unwrap().is_empty());
        let id: String = state.with_db(|db| db.query_row("SELECT id FROM knowledge_documents WHERE source_path='zadanie://task-1/1'", [], |r| r.get(0))).unwrap();
        crate::lessons::set_status(&state, &id, "confirmed").unwrap();
    }

    #[tokio::test]
    async fn max_lessons_truncates_the_model_answer() {
        let (state, conv, _dir) = setup();
        let fixture = Fixture::start(vec![lessons_reply(5, "")]).await;
        let mut s = settings(LearningMode::Suggest);
        s.learning_max_lessons = 2;
        run(&state, &conv, &driven(4, End::Budget(Stop::Steps(4))), false, &s, &fixture.base).await.unwrap();
        fixture.finish().await;
        assert_eq!(draft(&state, "task-1").unwrap().len(), 2);
    }

    #[tokio::test]
    async fn secrets_in_material_and_lessons_are_redacted() {
        let (state, conv, _dir) = setup();
        let fixture = Fixture::start(vec![lessons_reply(1, KEY)]).await;
        run(&state, &conv, &driven(4, End::Final), false, &settings(LearningMode::Auto), &fixture.base).await.unwrap();
        let request = fixture.requests.lock().unwrap()[0].to_string();
        fixture.finish().await;
        assert!(!request.contains(KEY), "do modelu nie wolno wysyłać sekretu");
        let stored: String = state.with_db(|db| db.query_row("SELECT content FROM knowledge_documents WHERE source_path='zadanie://task-1/1'", [], |r| r.get(0))).unwrap();
        assert!(!stored.contains(KEY) && stored.contains("Sytuacja 1"));
        let _ = conv;
    }

    #[tokio::test]
    async fn model_failure_is_logged_and_nonfatal() {
        let (state, conv, _dir) = setup();
        let fixture = Fixture::start(vec![Reply { status: 500, body: "{}".into(), delay: std::time::Duration::ZERO, extra_length: 0 }]).await;
        run(&state, &conv, &driven(4, End::Final), false, &settings(LearningMode::Suggest), &fixture.base).await.unwrap();
        fixture.finish().await;
        assert_eq!(draft_status(&state), None);
    }

    #[test]
    fn save_replaces_previous_lessons_and_validates_input() {
        let (state, conv, _dir) = setup();
        state.with_db(|db| db.execute("INSERT INTO task_lessons(task_id,conversation_id,lessons_json,status,created_at) VALUES('task-1',?1,'[]','draft',?2)", rusqlite::params![conv, crate::store::now()])).unwrap();
        let lesson = |n: usize| crate::lessons::Lesson { title: format!("T{n}"), content: format!("C{n}") };
        assert_eq!(save(&state, "task-1", &[lesson(1), lesson(2)]).unwrap(), 2);
        assert_eq!(save(&state, "task-1", &[lesson(3)]).unwrap(), 1);
        assert_eq!(task_docs(&state), 1);
        assert!(save(&state, "task-1", &[]).is_err());
        assert!(save(&state, "task-1", &(0..11).map(lesson).collect::<Vec<_>>()).is_err());
        assert!(save(&state, "brak", &[lesson(1)]).is_err());
    }

    #[test]
    fn dismiss_removes_the_draft_from_pending() {
        let (state, conv, _dir) = setup();
        state.with_db(|db| db.execute("INSERT INTO task_lessons(task_id,conversation_id,lessons_json,status,created_at) VALUES('task-1',?1,'[{\"title\":\"A\",\"content\":\"B\"}]','draft',?2)", rusqlite::params![conv, crate::store::now()])).unwrap();
        assert_eq!(pending(&state, &conv).unwrap().len(), 1);
        dismiss(&state, "task-1").unwrap();
        assert!(pending(&state, &conv).unwrap().is_empty());
        assert_eq!(draft_status(&state).as_deref(), Some("dismissed"));
    }
}
