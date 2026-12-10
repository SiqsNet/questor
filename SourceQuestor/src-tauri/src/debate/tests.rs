use super::*;
use crate::store::AppState;
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;

pub(crate) fn state() -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(&dir.path().join("test.sqlite3")).unwrap();
    (dir, state)
}

fn keys(state: &AppState) {
    crate::openrouter::save(state, crate::openrouter::Provider::OpenAi, "gpt-test", "sk-test-openai", false).unwrap();
    crate::openrouter::save(state, crate::openrouter::Provider::OpenRouter, "z/test", "sk-test-or", false).unwrap();
}

#[test]
fn settings_default_roundtrip_and_validation() {
    let (dir, state) = state();
    let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
    let d = settings(&state, &conv).unwrap();
    assert_eq!((d.a_provider.as_str(), d.b_provider.as_str(), d.moderator.as_str(), d.max_rounds, d.enabled), ("openai", "openrouter", "none", 4, false));
    let err = save_settings(&state, &conv, Settings { enabled: true, ..Settings::default() }).unwrap_err();
    assert!(err.contains("Zapisz klucz i model w sekcji OpenAI."), "{err}");
    keys(&state);
    assert!(save_settings(&state, &conv, Settings { max_rounds: 5, ..Settings::default() }).is_err());
    assert!(save_settings(&state, &conv, Settings { max_rounds: 0, ..Settings::default() }).is_err());
    assert!(save_settings(&state, &conv, Settings { a_provider: "claude".into(), ..Settings::default() }).is_err());
    assert!(save_settings(&state, &conv, Settings { moderator: "inny".into(), ..Settings::default() }).is_err());
    let err = save_settings(&state, &conv, Settings { a_provider: "claude_code".into(), ..Settings::default() }).unwrap_err();
    assert!(err.contains("Claude Code"), "{err}");
    let err = save_settings(&state, &conv, Settings { moderator: "claude_code".into(), ..Settings::default() }).unwrap_err();
    assert!(err.contains("Claude Code"), "{err}");
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: true, ..Default::default() }).unwrap();
    let saved = save_settings(&state, &conv, Settings { enabled: true, a_provider: "claude_code".into(), moderator: "claude_code".into(), b_model: " z/inny ".into(), max_rounds: 2, ..Settings::default() }).unwrap();
    assert_eq!(saved.b_model, "z/inny");
    drop(state);
    let state = AppState::open(&dir.path().join("test.sqlite3")).unwrap();
    let read = settings(&state, &conv).unwrap();
    assert!(read.enabled);
    assert_eq!((read.a_provider.as_str(), read.moderator.as_str(), read.b_model.as_str(), read.max_rounds), ("claude_code", "claude_code", "z/inny", 2));
}

#[test]
fn warning_same_provider_or_executor() {
    let s = Settings::default();
    assert!(warning(&s, "claude").is_none());
    assert!(warning(&Settings { b_provider: "openai".into(), ..Settings::default() }, "claude").unwrap().contains("ten sam dostawca"));
    assert!(warning(&s, "openai").unwrap().contains("własną pracę"));
    assert!(warning(&Settings { a_provider: "claude_code".into(), ..Settings::default() }, "claude_code").unwrap().contains("własną pracę"));
    assert_eq!(SpeakerKind::parse("claude").map(|k| k.key()), Some("claude"));
    assert_eq!(SpeakerKind::parse("claude_code").map(|k| k.key()), Some("claude_code"));
    assert!(SpeakerKind::parse("x").is_none());
}
/// Wynik karty narzędzia zapisywanej przez `card`.
pub(crate) struct CardResult<'a> { pub status: &'a str, pub code: Option<i32>, pub stdout: &'a str, pub stderr: &'a str }
pub(crate) fn card(state: &AppState, conv: &str, kind: &str, script: &str, result: CardResult) -> String {
    let CardResult { status, code, stdout, stderr } = result;
    let message = state.append(conv, "assistant", &format!("karta {kind}"), "success").unwrap();
    let id = crate::store::id();
    state.with_db(|db| db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,stdout,stderr,exit_code,step,created_at,kind) VALUES(?1,?2,?3,'opis',?4,'',?5,?6,?7,?8,1,'t',?9)",
        params![id, message, conv, script, status, stdout, stderr, code, kind])).unwrap();
    id
}

#[test]
fn material_contains_task_transcript_and_session_kind() {
    let (_dir, state) = state();
    let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
    state.append(&conv, "user", "STARE_ZADANIE", "success").unwrap();
    state.append(&conv, "user", "ZADANIE_UZYTKOWNIKA", "success").unwrap();
    card(&state, &conv, "ssh", "docker ps -a", CardResult { status: "success", code: Some(0), stdout: "KONTENER_OK cp_this_is_a_fake_token_12345", stderr: "" });
    card(&state, &conv, "powershell", "Get-Service x", CardResult { status: "error", code: Some(1), stdout: "", stderr: "BLAD_USLUGI" });
    let last = state.append(&conv, "assistant", "ODPOWIEDZ_KONCOWA", "success").unwrap();
    let text = material(&state, &conv, &last).unwrap();
    for needle in ["ZADANIE_UZYTKOWNIKA", "docker ps -a", "Get-Service x", "kod wyjścia: 0", "kod wyjścia: 1", "KONTENER_OK", "BLAD_USLUGI", "ODPOWIEDZ_KONCOWA", "brak udostępnionej sesji"] {
        assert!(text.contains(needle), "{needle}: {text}");
    }
    assert!(!text.contains("STARE_ZADANIE"));
    assert!(!text.contains("cp_this_is_a_fake_token_12345"), "{text}");
}

#[test]
fn material_includes_matching_knowledge() {
    let (dir, state) = state();
    crate::openrouter::tests::knowledge_doc(&state, dir.path(), "Usługi systemd", "KNOWLEDGE_SENTINEL systemctl status i journalctl");
    let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
    state.append(&conv, "user", "Uruchom usługę systemd x", "success").unwrap();
    let last = state.append(&conv, "assistant", "Gotowe", "success").unwrap();
    let text = material(&state, &conv, &last).unwrap();
    assert!(!text.contains("KNOWLEDGE_SENTINEL") && text.contains("Usługi systemd"), "{text}");
    assert_eq!(crate::knowledge::usage(&state, &conv).unwrap()[0]["path"], "debate");
}

#[test]
fn material_includes_claude_code_cards() {
    let (_dir, state) = state();
    let conv = state.create_with_provider("claude_code").unwrap()["id"].as_str().unwrap().to_string();
    state.append(&conv, "user", "Sprawdź dysk", "success").unwrap();
    state.append_provider(&conv, "assistant", "WYPOWIEDZ_CLAUDE_CODE", "success", Some("claude_code"), None).unwrap();
    let raw = json!({"tool_name": "mcp__quaestor__terminal_run", "input": {"command": "df -h"}}).to_string();
    card(&state, &conv, "claude_code_tool", &raw, CardResult { status: "success", code: None, stdout: "/dev/sda1 50%", stderr: "" });
    let last = state.append_provider(&conv, "assistant", "Dysk OK", "success", Some("claude_code"), None).unwrap();
    let text = material(&state, &conv, &last).unwrap();
    for needle in ["terminal_run", "df -h", "/dev/sda1", "WYPOWIEDZ_CLAUDE_CODE", "Dysk OK"] { assert!(text.contains(needle), "{needle}: {text}"); }
}

#[test]
fn parse_stance_variants() {
    let known = vec!["A0".to_string(), "B1".to_string()];
    let s = parse_stance(r#"{"decyzja":"proponuję","ocena":"dobrze","poprawki":["krok 1"],"zastrzeżenia":[],"pewność":0.7}"#, &known).unwrap();
    assert_eq!(s.decision, Decision::Propose);
    assert_eq!((s.assessment.as_str(), s.fixes.clone(), s.confidence), ("dobrze", vec!["krok 1".to_string()], 0.7));
    assert_eq!(parse_stance(r#"{"decyzja":"akceptuję","akceptowana_wersja":"B1","ocena":"ok"}"#, &known).unwrap().decision, Decision::Accept("B1".into()));
    assert!(parse_stance(r#"{"decyzja":"akceptuję","akceptowana_wersja":"C9","ocena":"ok"}"#, &known).unwrap_err().contains("nieznana wersja"));
    assert!(parse_stance(r#"{"decyzja":"akceptuję","ocena":"ok"}"#, &known).is_err());
    assert!(parse_stance(r#"{"decyzja":"potrzebuję odczytu","ocena":"?"}"#, &known).is_err());
    assert_eq!(parse_stance(r#"{"decyzja":"potrzebuję odczytu","ocena":"?","odczyt":{"polecenie":"docker ps","cel":"stan"}}"#, &known).unwrap().decision, Decision::NeedRead("docker ps".into(), "stan".into()));
    assert_eq!(parse_stance("Oto stanowisko:\n```json\n{\"decyzja\":\"proponuję\",\"ocena\":\"x\"}\n```", &known).unwrap().decision, Decision::Propose);
    assert!(parse_stance("Nie mam zdania.", &known).is_err());
    assert!(parse_stance(r#"{"decyzja":"może","ocena":"x"}"#, &known).is_err());
}

#[test]
fn agreement_requires_same_version() {
    let st = |d: Decision| Stance { decision: d, assessment: String::new(), fixes: vec![], objections: vec![], confidence: 0.5, reads: vec![] };
    assert_eq!(agreed(&st(Decision::Accept("B1".into())), &st(Decision::Accept("B1".into()))), Some("B1".to_string()));
    assert_eq!(agreed(&st(Decision::Accept("A1".into())), &st(Decision::Accept("B1".into()))), None);
    assert_eq!(agreed(&st(Decision::Propose), &st(Decision::Accept("A0".into()))), None);
    assert_eq!(version_id('A', 0), "A0");
    assert_eq!(version_id('B', 3), "B3");
    assert!(participant_system("OpenAI", 0, true).contains("niezależn"));
    assert!(participant_system("OpenAI", 1, false).contains("odczyty niedostępne"));
}

// ---------- Silnik (zadanie 4) ----------
use crate::test_http::{Reply, Router};
use std::collections::{HashMap, VecDeque};

pub(crate) fn text_reply(text: &str) -> Reply {
    Reply::json(json!({"status":"completed","model":"fixture","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}]}))
}
pub(crate) fn fail_reply() -> Reply { Reply { status: 500, body: "{}".into(), delay: std::time::Duration::ZERO, extra_length: 0 } }
pub(crate) fn propose(assessment: &str, fixes: &[&str]) -> Reply {
    text_reply(&json!({"decyzja":"proponuję","ocena":assessment,"poprawki":fixes,"zastrzeżenia":["ZASTRZEZENIE"],"pewność":0.6}).to_string())
}
pub(crate) fn accept(version: &str) -> Reply { text_reply(&json!({"decyzja":"akceptuję","akceptowana_wersja":version,"ocena":"zgadzam się","pewność":0.9}).to_string()) }

/// Atrapa OpenAI trasowana po modelu: `a-model` (A), `b-model` (B), `exec-model` (wykonawca/podsumowanie), `mod-model` (moderator).
pub(crate) async fn router(script: Vec<(&'static str, Vec<Reply>)>) -> Router {
    let mut queues: HashMap<String, VecDeque<Reply>> = script.into_iter().map(|(m, r)| (m.to_string(), r.into_iter().collect())).collect();
    Router::start(move |body| queues.get_mut(body["model"].as_str().unwrap_or("")).and_then(|q| q.pop_front()).unwrap_or_else(fail_reply)).await
}

pub(crate) fn setup(max_rounds: u8) -> (tempfile::TempDir, Arc<AppState>, String, String) {
    let (dir, state) = state();
    crate::openrouter::save(&state, crate::openrouter::Provider::OpenAi, "exec-model", "sk-fixture", false).unwrap();
    let conv = state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
    state.append(&conv, "user", "Uruchom usługę", "success").unwrap();
    card(&state, &conv, "ssh", "systemctl start x", CardResult { status: "success", code: Some(0), stdout: "OK", stderr: "" });
    let last = state.append_provider(&conv, "assistant", "Usługa działa", "success", Some("openai"), None).unwrap();
    save_settings(&state, &conv, Settings { enabled: true, a_provider: "openai".into(), a_model: "a-model".into(), b_provider: "openai".into(), b_model: "b-model".into(), max_rounds, ..Settings::default() }).unwrap();
    (dir, Arc::new(state), conv, last)
}

pub(crate) async fn wait_done(state: &AppState, debate: &str) -> String {
    for _ in 0..300 {
        let status: String = state.with_db(|db| db.query_row("SELECT status FROM debates WHERE id=?1", [debate], |r| r.get(0))).unwrap();
        let live: bool = state.with_db(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM runtime_tasks t JOIN debates d ON d.task_id=t.id WHERE d.id=?1 AND t.status IN ('queued','running'))", [debate], |r| r.get(0))).unwrap();
        if !matches!(status.as_str(), "running" | "finishing" | "stopping") && !live { return status; }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("debata nie zakończyła się");
}

fn result_text(state: &AppState, debate: &str) -> String {
    state.with_db(|db| db.query_row("SELECT coalesce(result,'') FROM debates WHERE id=?1", [debate], |r| r.get(0))).unwrap()
}
fn count_model(router: &Router, model: &str) -> usize { router.requests.lock().unwrap().iter().filter(|r| r["model"] == model).count() }

#[tokio::test]
async fn debate_reaches_agreement_in_round_one() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("ocena A", &["fix A"]), accept("B0")]), ("b-model", vec![propose("ocena B", &["napraw X", "restart Y"]), accept("B0")]), ("exec-model", vec![text_reply("PODSUMOWANIE_WYKONAWCY")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "agreed");
    let rounds: i64 = state.with_db(|db| db.query_row("SELECT rounds FROM debates WHERE id=?1", [&id], |r| r.get(0))).unwrap();
    assert_eq!(rounds, 1);
    let message: String = state.with_db(|db| db.query_row("SELECT m.content FROM messages m JOIN debates d ON d.result_message_id=m.id WHERE d.id=?1", [&id], |r| r.get(0))).unwrap();
    for needle in ["Debata · wynik", "zgoda", "B0", "1. napraw X", "2. restart Y", "PODSUMOWANIE_WYKONAWCY"] { assert!(message.contains(needle), "{needle}: {message}"); }
    let usage: Vec<String> = state.with_db(|db| { let mut st = db.prepare("SELECT purpose FROM api_usage ORDER BY purpose")?; let rows = st.query_map([], |r| r.get(0))?.collect(); rows }).unwrap();
    assert_eq!(usage, vec!["openai_debate_A", "openai_debate_A", "openai_debate_B", "openai_debate_B", "openai_debate_summary"]);
    let versions: Vec<Option<String>> = state.with_db(|db| { let mut st = db.prepare("SELECT version FROM debate_turns WHERE debate_id=?1 AND round=0 AND speaker IN ('A','B') ORDER BY speaker")?; let rows = st.query_map([&id], |r| r.get(0))?.collect(); rows }).unwrap();
    assert_eq!(versions, vec![Some("A0".into()), Some("B0".into())]);
}

#[tokio::test]
async fn debate_without_agreement_stops_after_max_rounds() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", (0..3).map(|i| propose(&format!("ocena A{i}"), &["fix A"])).collect()), ("b-model", (0..3).map(|i| propose(&format!("ocena B{i}"), &["fix B"])).collect()), ("exec-model", vec![text_reply("PODSUMOWANIE")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(2);
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "no_agreement");
    let text = result_text(&state, &id);
    for needle in ["brak zgody", "A2", "B2", "ocena A2", "ocena B2", "rozbieżności", "ZASTRZEZENIE"] { assert!(text.contains(needle), "{needle}: {text}"); }
    assert_eq!((count_model(&router, "a-model"), count_model(&router, "b-model")), (3, 3));
}

#[tokio::test]
async fn format_error_is_retried_once() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![text_reply("Nie mam zdania."), propose("ocena A", &[]), accept("B0")]), ("b-model", vec![propose("ocena B", &["fix"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "agreed");
    assert_eq!(count_model(&router, "a-model"), 3);
    let retry = router.requests.lock().unwrap().iter().filter(|r| r["model"] == "a-model").nth(1).unwrap().to_string();
    assert!(retry.contains("nie była poprawnym JSON"), "{retry}");
    let decision: String = state.with_db(|db| db.query_row("SELECT decision FROM debate_turns WHERE debate_id=?1 AND round=0 AND speaker='A'", [&id], |r| r.get(0))).unwrap();
    assert_eq!(decision, "propose");
}

#[tokio::test]
async fn both_failing_ends_with_error() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "error");
    assert_eq!((count_model(&router, "a-model"), count_model(&router, "b-model")), (1, 1));
}

#[tokio::test]
async fn stop_marks_stopped() {
    let _guard = crate::openrouter::test_base_lock();
    let slow = |r: Reply| Reply { delay: std::time::Duration::from_secs(3), ..r };
    let router = router(vec![("a-model", vec![slow(propose("A", &[]))]), ("b-model", vec![slow(propose("B", &[]))]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    stop(&state, &id).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "stopped");
    assert!(result_text(&state, &id).contains("zatrzym"));
    assert!(active(&state, &conv).unwrap().is_none());
}

#[tokio::test]
async fn one_failing_participant_does_not_agree() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("A0"), propose("A2", &["fa"])]), ("b-model", vec![propose("B", &["fb"]), fail_reply(), propose("B2", &["fb"])]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(2);
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "no_agreement");
    let error: Option<String> = state.with_db(|db| db.query_row("SELECT error FROM debate_turns WHERE debate_id=?1 AND round=1 AND speaker='B'", [&id], |r| r.get(0))).unwrap();
    assert!(error.is_some());
    let rounds: i64 = state.with_db(|db| db.query_row("SELECT max(round) FROM debate_turns WHERE debate_id=?1 AND speaker IN ('A','B')", [&id], |r| r.get(0))).unwrap();
    assert_eq!(rounds, 2);
}

#[test]
fn recover_interrupts_running_debates() {
    let (_dir, state) = state();
    let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
    state.with_db(|db| db.execute("INSERT INTO debates(id,conversation_id,settings_json,status,created_at,updated_at) VALUES('d1',?1,'{}','running','t','t')", [&conv])).unwrap();
    let read = card(&state, &conv, "debate_read", "uptime", CardResult { status: "pending_approval", code: None, stdout: "", stderr: "" });
    recover(&state).unwrap();
    let status: String = state.with_db(|db| db.query_row("SELECT status FROM debates WHERE id='d1'", [], |r| r.get(0))).unwrap();
    let card_status: String = state.with_db(|db| db.query_row("SELECT status FROM tool_runs WHERE id=?1", [&read], |r| r.get(0))).unwrap();
    assert_eq!((status.as_str(), card_status.as_str()), ("interrupted", "cancelled"));
}

// ---------- Moderator (zadanie 5) ----------
pub(crate) fn verdict(v: &str, notes: &str) -> Reply { text_reply(&json!({"werdykt": v, "uzasadnienie": "bo tak", "uwagi_dla_uczestników": notes}).to_string()) }

fn with_moderator(state: &AppState, conv: &str, moderator: &str, model: &str) {
    let mut s = settings(state, conv).unwrap();
    s.moderator = moderator.into(); s.moderator_model = model.into();
    save_settings(state, conv, s).unwrap();
}

#[test]
fn parse_verdict_variants() {
    assert_eq!(parse_verdict(r#"{"werdykt":"dalej","uzasadnienie":"u","uwagi_dla_uczestników":"x"}"#).unwrap(), (Verdict::Continue, "u".to_string(), "x".to_string()));
    assert_eq!(parse_verdict(r#"{"werdykt":"koniec","uzasadnienie":"u"}"#).unwrap().0, Verdict::Finish);
    assert_eq!(parse_verdict(r#"{"werdykt":"pozorna_zgoda","uzasadnienie":"u"}"#).unwrap().0, Verdict::FalseAgreement);
    assert!(parse_verdict(r#"{"werdykt":"może"}"#).is_err());
    assert!(parse_verdict("bez json").is_err());
}

#[tokio::test]
async fn moderator_false_agreement_forces_next_round() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("B0"), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0"), accept("B0")]),
        ("mod-model", vec![verdict("dalej", ""), verdict("pozorna_zgoda", "UWAGA_MODERATORA"), verdict("dalej", ""), text_reply(r#"{"ocena":"OCENA_MODERATORA","poprawki":["fb"],"rozbieżności":[]}"#)])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    with_moderator(&state, &conv, "openai", "mod-model");
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "agreed");
    let rounds: i64 = state.with_db(|db| db.query_row("SELECT rounds FROM debates WHERE id=?1", [&id], |r| r.get(0))).unwrap();
    assert_eq!(rounds, 2);
    let third = router.requests.lock().unwrap().iter().filter(|r| r["model"] == "a-model").nth(2).unwrap().to_string();
    assert!(third.contains("UWAGA_MODERATORA"), "{third}");
    assert!(result_text(&state, &id).contains("OCENA_MODERATORA"));
    assert_eq!(count_model(&router, "exec-model"), 0);
}

#[tokio::test]
async fn moderator_finish_ends_debate() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"])]), ("b-model", vec![propose("B", &["fb"])]), ("mod-model", vec![verdict("koniec", ""), text_reply("PODSUMOWANIE_MODERATORA")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    with_moderator(&state, &conv, "openai", "mod-model");
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "moderated");
    assert!(result_text(&state, &id).contains("PODSUMOWANIE_MODERATORA"));
    let purposes: Vec<String> = state.with_db(|db| { let mut st = db.prepare("SELECT purpose FROM api_usage WHERE purpose LIKE '%moderator%' OR purpose LIKE '%summary%' ORDER BY purpose")?; let rows = st.query_map([], |r| r.get(0))?.collect(); rows }).unwrap();
    assert_eq!(purposes, vec!["openai_debate_moderator", "openai_debate_summary"]);
    assert_eq!(count_model(&router, "exec-model"), 0);
}

#[tokio::test]
async fn unavailable_claude_code_moderator_falls_back() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("A0")]), ("b-model", vec![propose("B", &["fb"]), accept("A0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: true, ..Default::default() }).unwrap();
    with_moderator(&state, &conv, "claude_code", "");
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: false, ..Default::default() }).unwrap();
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "agreed");
    assert!(result_text(&state, &id).contains("Moderator Claude Code niedostępny — debata bez moderatora"));
    let moderator_turns: i64 = state.with_db(|db| db.query_row("SELECT count(*) FROM debate_turns WHERE debate_id=?1 AND speaker='moderator'", [&id], |r| r.get(0))).unwrap();
    assert_eq!(moderator_turns, 0);
}

#[tokio::test]
async fn unavailable_claude_code_participant_blocks_start() {
    let (_dir, state, conv, last) = setup(4);
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: true, ..Default::default() }).unwrap();
    let mut s = settings(&state, &conv).unwrap(); s.a_provider = "claude_code".into(); save_settings(&state, &conv, s).unwrap();
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: false, ..Default::default() }).unwrap();
    let err = start(state.clone(), &conv, &last).unwrap_err();
    assert!(err.contains("Claude Code"), "{err}");
    let count: i64 = state.with_db(|db| db.query_row("SELECT count(*) FROM debates", [], |r| r.get(0))).unwrap();
    assert_eq!(count, 0);
}

#[cfg(unix)]
#[tokio::test]
async fn claude_code_moderator_runs_plain() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"])]), ("b-model", vec![propose("B", &["fb"])])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (dir, state, conv, last) = setup(4);
    let init = r#"{"type":"system","subtype":"init","session_id":"m1","model":"claude-opus-5-5","mcp_servers":[]}"#;
    let result = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1,"total_cost_usd":0.02,"session_id":"m1","result":"{\"werdykt\":\"koniec\",\"uzasadnienie\":\"wystarczy\",\"ocena\":\"OCENA_CLAUDE\",\"poprawki\":[\"fb\"]}","usage":{}}"#;
    let args = dir.path().join("args.txt");
    let bin = crate::claude_code::tests::fake_claude(dir.path(), &format!("echo \"$@\" >> '{}'\nread line\necho '{init}'\necho '{result}'", args.display()));
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: true, binary: bin.to_string_lossy().into(), ..Default::default() }).unwrap();
    with_moderator(&state, &conv, "claude_code", "");
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "moderated");
    let recorded = std::fs::read_to_string(&args).unwrap();
    assert!(recorded.contains("--tools") && recorded.contains("--strict-mcp-config") && recorded.contains("--setting-sources project") && !recorded.contains("--permission-prompt-tool"), "{recorded}");
    let purposes: i64 = state.with_db(|db| db.query_row("SELECT count(*) FROM api_usage WHERE purpose IN ('claude_code_debate_moderator','claude_code_debate_summary')", [], |r| r.get(0))).unwrap();
    assert_eq!(purposes, 2);
}

// ---------- Odczyty (zadanie 6) ----------
pub(crate) fn need_read(reads: &[&str]) -> Reply {
    let list: Vec<Value> = reads.iter().map(|c| json!({"polecenie": c, "cel": "sprawdzenie"})).collect();
    let odczyt = if list.len() == 1 { list[0].clone() } else { Value::Array(list) };
    text_reply(&json!({"decyzja":"potrzebuję odczytu","ocena":"robocza","poprawki":["fa"],"odczyt":odczyt,"pewność":0.4}).to_string())
}

async fn pending_reads(state: &AppState, conv: &str, count: usize) -> Vec<String> {
    for _ in 0..200 {
        let ids: Vec<String> = state.with_db(|db| { let mut st = db.prepare("SELECT id FROM tool_runs WHERE conversation_id=?1 AND kind='debate_read' AND status='pending_approval' ORDER BY rowid")?; let rows = st.query_map([conv], |r| r.get(0))?.collect(); rows }).unwrap();
        if ids.len() >= count { return ids; }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("brak kart odczytu");
}

fn round_request(router: &Router, model: &str, index: usize) -> String { router.requests.lock().unwrap().iter().filter(|r| r["model"] == model).nth(index).map(|r| r.to_string()).unwrap_or_default() }

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_card_flows_to_both_participants() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![need_read(&["echo STAN_$((40+2))_OK"]), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (dir, state, conv, last) = setup(4);
    state.ssh_terminal.test_shared_bash(&conv, dir.path()).expect("bash");
    let id = start(state.clone(), &conv, &last).unwrap();
    let cards = pending_reads(&state, &conv, 1).await;
    let label: String = state.with_db(|db| db.query_row("SELECT m.content FROM messages m JOIN tool_runs t ON t.message_id=m.id WHERE t.id=?1", [&cards[0]], |r| r.get(0))).unwrap();
    assert!(label.contains("Debata · odczyt (OpenAI"), "{label}");
    crate::core::approve(state.clone(), cards[0].clone()).await.unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "agreed");
    assert!(round_request(&router, "a-model", 1).contains("STAN_42_OK"));
    assert!(round_request(&router, "b-model", 1).contains("STAN_42_OK"));
    let linked: Option<String> = state.with_db(|db| db.query_row("SELECT read_tool_run_id FROM debate_turns WHERE debate_id=?1 AND speaker='A' AND round=0", [&id], |r| r.get(0))).unwrap();
    assert_eq!(linked.as_deref(), Some(cards[0].as_str()));
    let kind = state.messages(&conv).unwrap().as_array().unwrap().iter().find(|m| m["action"]["id"] == cards[0].as_str()).unwrap()["action"]["type"].clone();
    assert_eq!(kind, "debate_read");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_read_is_reported() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![need_read(&["uptime"]), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (dir, state, conv, last) = setup(4);
    state.ssh_terminal.test_shared_bash(&conv, dir.path()).expect("bash");
    let id = start(state.clone(), &conv, &last).unwrap();
    let cards = pending_reads(&state, &conv, 1).await;
    crate::core::reject(&state, &cards[0]).unwrap();
    assert_eq!(wait_done(&state, &id).await, "agreed");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert!(round_request(&router, "b-model", 1).contains("odczyt odrzucony przez użytkownika"));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_limit_and_no_session() {
    let _guard = crate::openrouter::test_base_lock();
    // Bez sesji: brak karty, „odczyty niedostępne”, stanowisko traktowane jak propozycja.
    let router1 = router(vec![("a-model", vec![need_read(&["uptime"]), accept("A0")]), ("b-model", vec![propose("B", &["fb"]), accept("A0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router1.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    assert_eq!(wait_done(&state, &id).await, "agreed");
    assert!(round_request(&router1, "a-model", 1).contains("odczyty niedostępne"));
    let cards: i64 = state.with_db(|db| db.query_row("SELECT count(*) FROM tool_runs WHERE kind='debate_read'", [], |r| r.get(0))).unwrap();
    assert_eq!(cards, 0);
    // Z sesją: trzeci odczyt w rundzie przekracza limit.
    let router2 = router(vec![("a-model", vec![need_read(&["echo R1", "echo R2", "echo R3"]), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router2.base.clone());
    let (dir, state, conv, last) = setup(4);
    state.ssh_terminal.test_shared_bash(&conv, dir.path()).expect("bash");
    let id = start(state.clone(), &conv, &last).unwrap();
    let cards = pending_reads(&state, &conv, 2).await;
    assert_eq!(cards.len(), 2);
    for card in cards { crate::core::approve(state.clone(), card).await.unwrap(); }
    assert_eq!(wait_done(&state, &id).await, "agreed");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    let request = round_request(&router2, "a-model", 1);
    assert!(request.contains("przekroczono limit odczytów") && request.contains("R1") && request.contains("R2"), "{request}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn approve_after_stop_does_not_execute() {
    let _guard = crate::openrouter::test_base_lock();
    let (dir, state, conv, last) = setup(4);
    let marker = dir.path().join("NIE_WYKONANO");
    let command = format!("touch {}", marker.display());
    let router = router(vec![("a-model", vec![need_read(&[command.as_str()])]), ("b-model", vec![propose("B", &["fb"])])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    state.ssh_terminal.test_shared_bash(&conv, dir.path()).expect("bash");
    let id = start(state.clone(), &conv, &last).unwrap();
    let cards = pending_reads(&state, &conv, 1).await;
    stop(&state, &id).unwrap();
    assert_eq!(wait_done(&state, &id).await, "stopped");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert!(crate::core::approve(state.clone(), cards[0].clone()).await.is_err());
    let status: String = state.with_db(|db| db.query_row("SELECT status FROM tool_runs WHERE id=?1", [&cards[0]], |r| r.get(0))).unwrap();
    assert_eq!(status, "cancelled");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!marker.exists());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_after_unshare_records_error() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![need_read(&["uptime"]), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (dir, state, conv, last) = setup(4);
    let session = state.ssh_terminal.test_shared_bash(&conv, dir.path()).expect("bash");
    let id = start(state.clone(), &conv, &last).unwrap();
    let cards = pending_reads(&state, &conv, 1).await;
    state.ssh_terminal.test_unshare(&session);
    crate::core::approve(state.clone(), cards[0].clone()).await.unwrap();
    let (status, stderr): (String, String) = state.with_db(|db| db.query_row("SELECT status,stderr FROM tool_runs WHERE id=?1", [&cards[0]], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap();
    assert_eq!((status.as_str(), stderr.as_str()), ("error", "Sesja terminala nie jest już udostępniona."));
    assert_eq!(wait_done(&state, &id).await, "agreed");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert!(round_request(&router, "b-model", 1).contains("Sesja terminala nie jest już udostępniona."));
}

// ---------- Wyzwalanie i komendy (zadanie 7) ----------
fn set_mode(state: &AppState, conv: &str, mode: &str) { state.with_db(|db| db.execute("UPDATE conversations SET mode=?2 WHERE id=?1", params![conv, mode])).unwrap(); }
fn debates(state: &AppState, conv: &str) -> i64 { state.with_db(|db| db.query_row("SELECT count(*) FROM debates WHERE conversation_id=?1", [conv], |r| r.get(0))).unwrap() }

#[tokio::test]
async fn after_turn_starts_only_after_work_in_local_mode() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    // (a) tryb czatu
    let (_d1, state, conv, _) = setup(1);
    after_turn(state.clone(), &conv);
    assert_eq!(debates(&state, &conv), 0);
    // (b) tryb lokalny bez kart
    let (_d2, state, conv, _) = setup(1);
    set_mode(&state, &conv, "local");
    state.append(&conv, "user", "Tylko pytanie", "success").unwrap();
    state.append_provider(&conv, "assistant", "Odpowiedź", "success", Some("openai"), None).unwrap();
    after_turn(state.clone(), &conv);
    assert_eq!(debates(&state, &conv), 0);
    // (c) ostatnia odpowiedź z błędem
    let (_d3, state, conv, _) = setup(1);
    set_mode(&state, &conv, "local");
    state.append_provider(&conv, "assistant", "Błąd", "error", Some("openai"), None).unwrap();
    after_turn(state.clone(), &conv);
    assert_eq!(debates(&state, &conv), 0);
    // (d) tryb lokalny, karta i odpowiedź końcowa
    let (_d4, state, conv, last) = setup(1);
    set_mode(&state, &conv, "local");
    after_turn(state.clone(), &conv);
    let source: String = state.with_db(|db| db.query_row("SELECT source_message_id FROM debates WHERE conversation_id=?1", [&conv], |r| r.get(0))).unwrap();
    assert_eq!(source, last);
    let id = active(&state, &conv).unwrap().expect("debata");
    wait_done(&state, &id).await;
    // Wiadomość wyniku debaty nie wyzwala kolejnej debaty.
    after_turn(state.clone(), &conv);
    assert_eq!(debates(&state, &conv), 1);
    // Wyłączony przełącznik.
    let (_d5, state, conv, _) = setup(1);
    set_mode(&state, &conv, "local");
    let mut s = settings(&state, &conv).unwrap(); s.enabled = false; save_settings(&state, &conv, s).unwrap();
    after_turn(state.clone(), &conv);
    assert_eq!(debates(&state, &conv), 0);
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
}

#[tokio::test]
async fn send_is_blocked_during_debate() {
    let (dir, state, conv, _) = setup(1);
    state.with_db(|db| db.execute("INSERT INTO debates(id,conversation_id,settings_json,status,created_at,updated_at) VALUES('d1',?1,'{}','running','t','t')", [&conv])).unwrap();
    let err = crate::core::send(state.clone(), conv.clone(), "Nowe pytanie".into(), true, dir.path().to_string_lossy().into()).await.unwrap_err();
    assert_eq!(err, "Trwa debata. Zatrzymaj ją albo poczekaj na wynik.");
}

#[test]
fn debate_fix_lists_fixes() {
    let (_dir, state) = state();
    let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
    state.with_db(|db| {
        db.execute("INSERT INTO debates(id,conversation_id,settings_json,status,created_at,updated_at) VALUES('d1',?1,'{}','agreed','2026-11-13T10:00:00Z','t')", [&conv])?;
        db.execute("INSERT INTO debate_turns(id,debate_id,round,speaker,provider,payload,created_at) VALUES('r1','d1',1,'result','app',?1,'t')", [json!({"poprawki": ["napraw X", "restart Y"]}).to_string()])?;
        db.execute("INSERT INTO debates(id,conversation_id,settings_json,status,created_at,updated_at) VALUES('d2',?1,'{}','agreed','t','t')", [&conv])?;
        db.execute("INSERT INTO debate_turns(id,debate_id,round,speaker,provider,payload,created_at) VALUES('r2','d2',1,'result','app',?1,'t')", [json!({"poprawki": []}).to_string()])
    }).unwrap();
    let text = fix_prompt(&state, "d1").unwrap();
    assert!(text.starts_with("Wykonaj poprawki uzgodnione w debacie (") && text.contains("1) napraw X") && text.contains("2) restart Y"), "{text}");
    assert!(fix_prompt(&state, "d2").is_err());
}

#[tokio::test]
async fn delete_blocked_during_debate() {
    let _guard = crate::openrouter::test_base_lock();
    let slow = |r: Reply| Reply { delay: std::time::Duration::from_secs(3), ..r };
    let router = router(vec![("a-model", vec![slow(propose("A", &[]))]), ("b-model", vec![slow(propose("B", &[]))])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(1);
    let id = start(state.clone(), &conv, &last).unwrap();
    assert!(crate::task_runtime::has_live_tasks(&state, &conv).unwrap());
    stop(&state, &id).unwrap();
    wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert!(!crate::task_runtime::has_live_tasks(&state, &conv).unwrap());
    state.with_db(|db| db.execute("DELETE FROM conversations WHERE id=?1", [&conv])).unwrap();
    let left: i64 = state.with_db(|db| db.query_row("SELECT (SELECT count(*) FROM debates)+(SELECT count(*) FROM debate_turns)+(SELECT count(*) FROM conversation_debate)", [], |r| r.get(0))).unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn debate_state_reports_turns_and_cost() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    let value = state_json(&state, &conv).unwrap();
    assert_eq!(value["id"], id.as_str());
    assert_eq!(value["status"], "agreed");
    assert_eq!(value["running"], false);
    assert_eq!(value["max_rounds"], 4);
    assert!(value["turns"].as_array().unwrap().iter().any(|t| t["speaker"] == "B" && t["version"] == "B0"));
    assert!(value["result_message_id"].is_string());
    assert!(value["speaking_since"].is_string());
}

// ---------- Claude Code jako wykonawca (zadanie 7a) ----------
#[cfg(unix)]
fn claude_code_conv(body: &str) -> (tempfile::TempDir, Arc<AppState>, String) {
    let (dir, state) = state();
    crate::openrouter::save(&state, crate::openrouter::Provider::OpenAi, "exec-model", "sk-fixture", false).unwrap();
    let bin = crate::claude_code::tests::fake_claude(dir.path(), body);
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: true, binary: bin.to_string_lossy().into(), ..Default::default() }).unwrap();
    let conv = state.create_with_provider("claude_code").unwrap()["id"].as_str().unwrap().to_string();
    state.with_db(|db| db.execute("UPDATE conversations SET working_directory=?2 WHERE id=?1", params![conv, dir.path().to_string_lossy()])).unwrap();
    save_settings(&state, &conv, Settings { enabled: true, a_provider: "openai".into(), a_model: "a-model".into(), b_provider: "openai".into(), b_model: "b-model".into(), max_rounds: 1, ..Settings::default() }).unwrap();
    (dir, Arc::new(state), conv)
}

#[cfg(unix)]
async fn claude_code_turn(with_card: bool) -> (tempfile::TempDir, Arc<AppState>, String, crate::test_http::Router) {
    let router = router(vec![]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let last = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Sprawdziłem dysk"}]}}"#;
    let (dir, state, conv) = claude_code_conv(&format!("read line\necho '{}'\nsleep 1\necho '{last}'\necho '{}'", crate::claude_code::tests::INIT, crate::claude_code::tests::RESULT));
    let (st, c, cwd) = (state.clone(), conv.clone(), dir.path().to_string_lossy().to_string());
    let turn = tokio::spawn(async move { crate::core::send(st, c, "Sprawdź dysk".into(), false, cwd).await });
    if with_card {
        for _ in 0..100 { if state.messages(&conv).unwrap().as_array().unwrap().iter().any(|m| m["role"] == "user") { break; } tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        let raw = json!({"tool_name": "mcp__quaestor__terminal_run", "input": {"command": "df -h"}}).to_string();
        card(&state, &conv, "claude_code_tool", &raw, CardResult { status: "success", code: None, stdout: "/dev/sda1", stderr: "" });
    }
    turn.await.unwrap().unwrap();
    (dir, state, conv, router)
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_turn_triggers_debate() {
    let _guard = crate::openrouter::test_base_lock();
    let (_dir, state, conv, _router) = claude_code_turn(true).await;
    let (debate, source): (String, String) = state.with_db(|db| db.query_row("SELECT id,source_message_id FROM debates WHERE conversation_id=?1", [&conv], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap();
    let answer: String = state.with_db(|db| db.query_row("SELECT content FROM messages WHERE id=?1", [&source], |r| r.get(0))).unwrap();
    assert_eq!(answer, "Gotowe");
    stop(&state, &debate).unwrap();
    wait_done(&state, &debate).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_turn_without_tools_does_not_trigger() {
    let _guard = crate::openrouter::test_base_lock();
    let (_dir, state, conv, _router) = claude_code_turn(false).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(debates(&state, &conv), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_executor_summary_uses_plain_mode() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let init = r#"{"type":"system","subtype":"init","session_id":"p1","model":"claude-opus-5-5","mcp_servers":[]}"#;
    let result = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1,"total_cost_usd":0.03,"session_id":"p1","result":"PODSUMOWANIE_CLAUDE","usage":{}}"#;
    let dir0 = tempfile::tempdir().unwrap();
    let args = dir0.path().join("args.txt");
    let (_dir, state, conv) = claude_code_conv(&format!("echo \"$@\" >> '{}'\nread line\necho '{init}'\necho '{result}'", args.display()));
    state.append(&conv, "user", "Sprawdź dysk", "success").unwrap();
    card(&state, &conv, "claude_code_tool", &json!({"tool_name": "Bash", "input": {"command": "df -h"}}).to_string(), CardResult { status: "success", code: None, stdout: "/dev/sda1", stderr: "" });
    let last = state.append_provider(&conv, "assistant", "Dysk OK", "success", Some("claude_code"), None).unwrap();
    let id = start(state.clone(), &conv, &last).unwrap();
    assert_eq!(wait_done(&state, &id).await, "agreed");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert!(result_text(&state, &id).contains("PODSUMOWANIE_CLAUDE"));
    let purpose: i64 = state.with_db(|db| db.query_row("SELECT count(*) FROM api_usage WHERE purpose='claude_code_debate_summary'", [], |r| r.get(0))).unwrap();
    assert_eq!(purpose, 1);
    let recorded = std::fs::read_to_string(&args).unwrap();
    assert!(recorded.contains("--tools") && recorded.contains("--strict-mcp-config") && recorded.contains("--setting-sources project"), "{recorded}");
}

// ---------- Poprawki po przeglądzie końcowym ----------
fn debate_row(state: &AppState, conv: &str, id: &str, status: &str, task_status: &str) {
    state.with_db(|db| {
        db.execute("INSERT INTO runtime_tasks(id,conversation_id,mode,title,status,created_at,updated_at,agent) VALUES(?1,?2,'debate','Debata',?3,'t','t','debate')", params![format!("task-{id}"), conv, task_status])?;
        db.execute("INSERT INTO debates(id,conversation_id,task_id,settings_json,status,created_at,updated_at) VALUES(?1,?2,?3,'{}',?4,'t','t')", params![id, conv, format!("task-{id}"), status])
    }).unwrap();
}

#[test]
fn recover_and_stop_release_transient_states() {
    let (_dir, state) = state();
    let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
    debate_row(&state, &conv, "f", "finishing", "running");
    recover(&state).unwrap();
    assert!(active(&state, &conv).unwrap().is_none(), "finishing po restarcie blokuje rozmowę");
    let conv2 = state.create().unwrap()["id"].as_str().unwrap().to_string();
    debate_row(&state, &conv2, "s", "stopping", "interrupted");
    stop(&state, "s").unwrap();
    assert!(active(&state, &conv2).unwrap().is_none(), "Zatrzymaj nie domyka debaty z martwym zadaniem");
}

#[test]
fn abort_releases_debate_and_task() {
    let (_dir, state) = state();
    let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
    debate_row(&state, &conv, "a", "finishing", "running");
    abort(&state, "a", "błąd zapisu");
    let (status, task): (String, String) = state.with_db(|db| db.query_row("SELECT d.status,t.status FROM debates d JOIN runtime_tasks t ON t.id=d.task_id WHERE d.id='a'", [], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap();
    assert_eq!((status.as_str(), task.as_str()), ("error", "failed"));
    assert!(active(&state, &conv).unwrap().is_none());
}

#[test]
fn executor_follows_proxy_fallback() {
    let (_dir, state) = state();
    crate::openrouter::save(&state, crate::openrouter::Provider::OpenAi, "exec-model", "sk-fixture", false).unwrap();
    state.set_proxy_enabled(false).unwrap();
    let conv = state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
    state.with_db(|db| db.execute("DELETE FROM conversation_provider WHERE conversation_id=?1", [&conv])).unwrap();
    assert_eq!(state.provider(&conv).unwrap(), "claude");
    assert_eq!(executor_speaker(&state, &conv).unwrap().kind(), SpeakerKind::OpenAi);
}

#[tokio::test]
async fn claude_code_participant_without_program_blocks_start() {
    let (dir, state, conv, last) = setup(4);
    crate::claude_code::save_config(&state, crate::claude_code::Config { enabled: true, ..Default::default() }).unwrap();
    let mut s = settings(&state, &conv).unwrap(); s.a_provider = "claude_code".into(); save_settings(&state, &conv, s).unwrap();
    // Program `claude` wskazany, ale nie istnieje.
    state.with_db(|db| db.execute("UPDATE settings SET value=?1 WHERE key='claude_code.binary'", [dir.path().join("brak-claude").to_string_lossy().to_string()])).unwrap();
    let err = start(state.clone(), &conv, &last).unwrap_err();
    assert!(err.contains("Claude Code"), "{err}");
    assert_eq!(debates(&state, &conv), 0);
}

#[tokio::test]
async fn result_payload_is_redacted() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("B0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0")]),
        ("exec-model", vec![text_reply(r#"{"ocena":"ok","poprawki":["ustaw token cp_this_is_a_fake_token_12345"],"rozbieżności":[]}"#)])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    let payload: String = state.with_db(|db| db.query_row("SELECT payload FROM debate_turns WHERE debate_id=?1 AND speaker='result'", [&id], |r| r.get(0))).unwrap();
    assert!(!payload.contains("cp_this_is_a_fake_token_12345"), "{payload}");
}

// ---------- Ulepszenia po próbie na żywo (impas, długość, wynik po zatrzymaniu) ----------
#[tokio::test]
async fn impasse_ends_debate_early() {
    let _guard = crate::openrouter::test_base_lock();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("A0"), accept("A0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0"), accept("B0")]),
        ("exec-model", vec![text_reply(r#"{"ocena":"WSPOLNA","poprawki":["wspólna poprawka"],"rozbieżności":["A0 vs B0"]}"#)])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    let status = wait_done(&state, &id).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert_eq!(status, "no_agreement");
    assert_eq!(count_model(&router, "a-model"), 3, "debata powinna skończyć się po 2. rundzie impasu");
    assert!(round_request(&router, "b-model", 2).contains("Impas"), "ostrzeżenie o impasie w rundzie 2");
    let text = result_text(&state, &id);
    assert!(text.contains("impas") && text.contains("1. wspólna poprawka"), "{text}");
    assert!(fix_prompt(&state, &id).unwrap().contains("wspólna poprawka"));
    // Bez promptu od autora wynik i tak kończy się promptem złożonym z poprawek.
    assert!(text.contains("**Prompt dla wykonawcy**") && text.contains("Wykonaj poprawki uzgodnione w debacie"), "{text}");
}

#[tokio::test]
async fn result_ends_with_consensus_and_executor_prompt() {
    let _guard = crate::openrouter::test_base_lock();
    let summary = json!({"ocena":"OCENA","konsensus":"KONSENSUS_AB","poprawki":["krok wspólny"],"rozbieżności":["port — przyjęto A, bo log"],
        "prompt":"Cel: napraw usługę.\n1. Uruchom ```systemctl restart x```\nKryterium: status active."}).to_string();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("A0"), accept("A0")]), ("b-model", vec![propose("B", &["fb"]), accept("B0"), accept("B0")]),
        ("exec-model", vec![text_reply(&summary)])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    assert_eq!(wait_done(&state, &id).await, "no_agreement");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    // Autor wyniku dostaje zadanie użytkownika i instrukcję konsensusu.
    let request = router.requests.lock().unwrap().iter().filter(|r| r["model"] == "exec-model").last().unwrap().to_string();
    assert!(request.contains("Zadanie użytkownika") && request.contains("ZAWSZE kończy się konsensusem"), "{request}");
    let text = result_text(&state, &id);
    assert!(text.contains("**Konsensus**\n\nKONSENSUS_AB"), "{text}");
    assert!(text.contains("Rozbieżności i ich rozstrzygnięcie") && !text.contains("Nierozstrzygnięte") && !text.contains("nie uzgodnili wspólnej wersji"), "{text}");
    // Prompt zamyka wiadomość, w bloku kodu odpornym na ``` w treści.
    let tail = text.split("**Prompt dla wykonawcy**").nth(1).expect("sekcja promptu");
    assert!(tail.trim_start().starts_with("````text\nCel: napraw usługę.") && tail.trim_end().ends_with("````"), "{tail}");
    assert!(text.find("Koszt:").unwrap() < text.find("**Prompt dla wykonawcy**").unwrap());
    assert_eq!(fix_prompt(&state, &id).unwrap(), "Cel: napraw usługę.\n1. Uruchom ```systemctl restart x```\nKryterium: status active.");
}

#[tokio::test]
async fn provider_requests_use_pseudonyms_and_results_restore_real_values() {
    let _guard = crate::openrouter::test_base_lock();
    let summary = json!({"ocena":"o","konsensus":"k","poprawki":["sprawdź [IP-1]"],"rozbieżności":[],"prompt":"Połącz się z [IP-1] i sprawdź port 5432."}).to_string();
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("A0")]), ("b-model", vec![propose("B", &["fb"]), accept("A0")]),
        ("exec-model", vec![text_reply(&summary)])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    state.with_db(|db| db.execute("UPDATE messages SET content=content||' na serwerze 10.20.30.40' WHERE conversation_id=?1 AND role='user'", [&conv])).unwrap();
    let id = start(state.clone(), &conv, &last).unwrap();
    assert_eq!(wait_done(&state, &id).await, "agreed");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    let sent = router.requests.lock().unwrap().iter().map(|r| r.to_string()).collect::<Vec<_>>().join("\n");
    assert!(!sent.contains("10.20.30.40") && sent.contains("[IP-1]"), "żądania do modelu muszą mieć pseudonim zamiast adresu");
    // Odpowiedź modelu z pseudonimem wraca do prawdziwego adresu w wyniku i w prompcie dla wykonawcy.
    assert!(result_text(&state, &id).contains("Połącz się z 10.20.30.40"));
    assert_eq!(fix_prompt(&state, &id).unwrap(), "Połącz się z 10.20.30.40 i sprawdź port 5432.");
}

#[test]
fn summary_parses_consensus_and_prompt() {
    let s = parse_summary(r#"{"ocena":"o","konsensus":" k ","poprawki":["p"],"rozbieżności":[],"prompt":" zrób X "}"#);
    assert_eq!((s.consensus.as_str(), s.prompt.as_str()), ("k", "zrób X"));
    assert_eq!(fenced("a ``` b"), "````text\na ``` b\n````");
}

#[tokio::test]
async fn too_long_answer_is_retried_shorter_and_limit_raised() {
    let _guard = crate::openrouter::test_base_lock();
    let incomplete = Reply::json(json!({"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"model":"fixture","output":[]}));
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("B0")]), ("b-model", vec![incomplete, propose("B", &["fb"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    assert_eq!(wait_done(&state, &id).await, "agreed");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    assert!(round_request(&router, "b-model", 1).contains("za długa"));
    let first = router.requests.lock().unwrap().iter().find(|r| r["model"] == "b-model").unwrap().clone();
    assert!(first["max_output_tokens"].as_u64().unwrap() >= 16000, "{first}");
    assert!(STANCE_FORMAT.contains("800 znaków"));
}

#[tokio::test]
async fn stopped_debate_gets_summary() {
    let _guard = crate::openrouter::test_base_lock();
    let slow = |r: Reply| Reply { delay: std::time::Duration::from_secs(3), ..r };
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), slow(propose("A1", &[]))]), ("b-model", vec![propose("B", &["fb"]), slow(propose("B1", &[]))]),
        ("exec-model", vec![text_reply(r#"{"ocena":"OCENA_PO_STOP","poprawki":["fb"],"rozbieżności":[]}"#)])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    for _ in 0..100 { if count_model(&router, "a-model") >= 2 { break; } tokio::time::sleep(std::time::Duration::from_millis(50)).await; }
    stop(&state, &id).unwrap();
    assert_eq!(wait_done(&state, &id).await, "stopped");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    let text = result_text(&state, &id);
    assert!(text.contains("zatrzym") && text.contains("OCENA_PO_STOP") && text.contains("1. fb"), "{text}");
    assert!(active(&state, &conv).unwrap().is_none());
}

#[tokio::test]
async fn model_rejecting_raised_limit_falls_back_to_policy() {
    let _guard = crate::openrouter::test_base_lock();
    let bad = Reply { status: 400, body: "{}".into(), delay: std::time::Duration::ZERO, extra_length: 0 };
    let router = router(vec![("a-model", vec![propose("A", &["fa"]), accept("B0")]), ("b-model", vec![bad, propose("B", &["fb"]), accept("B0")]), ("exec-model", vec![text_reply("P")])]).await;
    *crate::openrouter::TEST_BASE.lock().unwrap() = Some(router.base.clone());
    let (_dir, state, conv, last) = setup(4);
    let id = start(state.clone(), &conv, &last).unwrap();
    assert_eq!(wait_done(&state, &id).await, "agreed");
    *crate::openrouter::TEST_BASE.lock().unwrap() = None;
    let limits: Vec<u64> = router.requests.lock().unwrap().iter().filter(|r| r["model"] == "b-model").map(|r| r["max_output_tokens"].as_u64().unwrap()).collect();
    assert_eq!(limits[0], MAX_OUTPUT as u64);
    assert!(limits[1] < MAX_OUTPUT as u64, "{limits:?}");
}
