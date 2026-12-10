use super::*;
use crate::test_http::{Fixture,Reply};

#[test]
fn failed_start_event_does_not_leave_a_running_task_or_handle() {
    let dir=tempfile::tempdir().unwrap();let state=state(&dir.path().join("test.sqlite3"));let conv=conversation(&state);
    state.with_db(|db|db.execute_batch("CREATE TRIGGER reject_task_started BEFORE INSERT ON task_events WHEN NEW.kind='task.started' BEGIN SELECT RAISE(ABORT,'fixture event storage error'); END;")).unwrap();
    let signal=Arc::new(AtomicBool::new(false));assert!(begin_foreground(&state,&conv,signal.clone()).is_err());
    assert!(signal.load(Ordering::SeqCst));assert!(state.runtime.handles.lock().unwrap().is_empty());
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM runtime_tasks WHERE status='running'",[],|r|r.get::<_,i64>(0))).unwrap(),0);
}

#[tokio::test]
async fn cancelled_resume_cannot_create_a_new_task_or_restart_inference() {
    let dir=tempfile::tempdir().unwrap();let state=state(&dir.path().join("test.sqlite3"));let conv=conversation(&state);
    let task=begin_foreground(&state,&conv,Arc::new(AtomicBool::new(false))).unwrap();
    state.with_db(|db|db.execute("INSERT INTO runtime_steering(task_id,message,created_at) VALUES(?1,'obsolete',?2)",params![task,now()])).unwrap();
    cancel(&state,&task).unwrap();
    crate::core::resume_steering(state.clone(),&conv,&task).await.unwrap();
    assert!(begin_existing_foreground(&state,&conv,Arc::new(AtomicBool::new(false)),&task).unwrap_err().contains("STEERING_OBSOLETE"));
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM runtime_tasks",[],|r|r.get::<_,i64>(0))).unwrap(),1);
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM api_usage",[],|r|r.get::<_,i64>(0))).unwrap(),0);
    assert!(state.active.lock().unwrap().is_none());
}

#[test]
fn steering_consumption_rolls_back_with_message_failure_and_keeps_resume_handoff() {
    let dir=tempfile::tempdir().unwrap();let state=state(&dir.path().join("test.sqlite3"));let conv=conversation(&state);let other=conversation(&state);
    let task=begin_foreground(&state,&conv,Arc::new(AtomicBool::new(false))).unwrap();
    state.with_db(|db| {db.execute("INSERT INTO runtime_steering(task_id,message,created_at) VALUES(?1,'must survive',?2)",params![task,now()])?;db.execute_batch("CREATE TRIGGER reject_steering_message BEFORE INSERT ON messages WHEN NEW.content LIKE '[Zmiana kierunku%' BEGIN SELECT RAISE(ABORT,'fixture write failure'); END;")}).unwrap();
    assert!(drain_steering(&state,&task,&other).is_err());assert!(has_steering(&state,&task).unwrap());
    assert!(drain_steering(&state,&task,&conv).is_err());assert!(has_steering(&state,&task).unwrap());
    state.with_db(|db|db.execute_batch("DROP TRIGGER reject_steering_message;")).unwrap();
    let scheduled=state.runtime.handles.lock().unwrap().get(&task).unwrap().resume_scheduled.clone();scheduled.store(true,Ordering::SeqCst);
    register(&state,&task,Arc::new(AtomicBool::new(false))).unwrap();
    assert!(Arc::ptr_eq(&scheduled,&state.runtime.handles.lock().unwrap().get(&task).unwrap().resume_scheduled));
    finish_foreground(&state,&task,Ok(())).unwrap();assert_eq!(get(&state,&task).unwrap()["status"],"steering");
    assert_eq!(drain_steering(&state,&task,&conv).unwrap(),1);assert!(!has_steering(&state,&task).unwrap());
    assert!(state.messages(&conv).unwrap().to_string().contains("must survive"));
}

fn state(path:&std::path::Path)->Arc<AppState> {Arc::new(AppState::open(path).unwrap())}
fn conversation(state:&AppState)->String {state.create().unwrap()["id"].as_str().unwrap().to_owned()}

fn proxy_state(path:&std::path::Path,base:&str)->Arc<AppState> {
    let state=state(path);let mut settings=state.settings().unwrap();settings.proxy_url=base.into();
    state.with_db(|db|db.execute("INSERT OR REPLACE INTO settings(key,value) VALUES('config',?1)",[serde_json::to_string(&settings).unwrap()])).unwrap();
    state.set_token("cp_runtime_fixture_nonsecret_key").unwrap();state
}

fn pending_tool(state:&AppState,conv:&str,label:&str)->String {
    let message=state.append(conv,"assistant","Zaproponowany odczyt","success").unwrap();let action=id();
    state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES(?1,?2,?3,'fixture',?4,'','pending_approval',1,?5)",params![action,message,conv,label,now()])).unwrap();action
}

async fn wait_terminal(state:&AppState,task:&str)->Value {
    tokio::time::timeout(Duration::from_secs(5),async {
        loop {let value=get(state,task).unwrap();if matches!(value["status"].as_str(),Some("completed"|"failed"|"cancelled"|"interrupted")) {return value;}tokio::time::sleep(Duration::from_millis(5)).await;}
    }).await.expect("background task failed to reach a terminal status")
}

async fn wait_requests(fixture:&Fixture,count:usize) {
    tokio::time::timeout(Duration::from_secs(2),async {
        while fixture.requests.lock().unwrap().len()<count {tokio::time::sleep(Duration::from_millis(5)).await;}
    }).await.expect("local HTTP request was not sent")
}

#[tokio::test]
async fn steering_is_scoped_and_supersedes_only_pending_proposals_in_its_conversation() {
    let dir=tempfile::tempdir().unwrap();let state=state(&dir.path().join("test.sqlite3"));
    let a=conversation(&state);let b=conversation(&state);
    let task_a=begin_foreground(&state,&a,Arc::new(AtomicBool::new(false))).unwrap();
    let task_b=begin_foreground(&state,&b,Arc::new(AtomicBool::new(false))).unwrap();
    let action_a=pending_tool(&state,&a,"A_MUST_NOT_EXECUTE");let action_b=pending_tool(&state,&b,"B_STAYS_PENDING");
    steer(state.clone(),task_a.clone(),"Ogranicz odczyt do jednego folderu".into()).await.unwrap();
    assert!(has_steering(&state,&task_a).unwrap());assert!(!has_steering(&state,&task_b).unwrap());
    let action_status=|action:&str|state.with_db(|db|db.query_row("SELECT status FROM tool_runs WHERE id=?1",[action],|row|row.get::<_,String>(0))).unwrap();
    assert_eq!(action_status(&action_a),"rejected");assert_eq!(action_status(&action_b),"pending_approval");
    assert_eq!(drain_steering(&state,&task_a,&a).unwrap(),1);
    assert_eq!(drain_steering(&state,&task_a,&a).unwrap(),0);
    assert!(!state.messages(&b).unwrap().to_string().contains("Ogranicz odczyt"));
    assert!(state.messages(&a).unwrap().to_string().contains("Ogranicz odczyt"));
    assert_eq!(get(&state,&task_b).unwrap()["status"],"running");
    cancel(&state,&task_a).unwrap();cancel(&state,&task_b).unwrap();
}

#[tokio::test]
async fn background_admission_enforces_depth_children_queue_and_cascading_cancellation() {
    let dir=tempfile::tempdir().unwrap();let state=state(&dir.path().join("test.sqlite3"));let conv=conversation(&state);let other=conversation(&state);
    // Keep all workers genuinely queued, without sending HTTP or needing credentials.
    let _slots=state.runtime.slots.clone().acquire_many_owned(2).await.unwrap();
    let root=start_background(state.clone(),&conv,"root",None).unwrap()["id"].as_str().unwrap().to_owned();
    let child=start_background(state.clone(),&conv,"child",Some(&root)).unwrap()["id"].as_str().unwrap().to_owned();
    let grandchild=start_background(state.clone(),&conv,"grandchild",Some(&child)).unwrap()["id"].as_str().unwrap().to_owned();
    assert!(start_background(state.clone(),&conv,"too deep",Some(&grandchild)).unwrap_err().contains("głębokość"));
    assert!(start_background(state.clone(),&other,"wrong conversation",Some(&root)).is_err());
    for index in 0..3 {start_background(state.clone(),&conv,&format!("sibling {index}"),Some(&root)).unwrap();}
    assert!(start_background(state.clone(),&conv,"fifth child",Some(&root)).unwrap_err().contains("4 dzieci"));
    for index in 0..6 {start_background(state.clone(),&conv,&format!("queued {index}"),None).unwrap();}
    assert!(start_background(state.clone(),&conv,"queue overflow",None).unwrap_err().contains("pełna"));
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM runtime_tasks WHERE status='queued'",[],|row|row.get::<_,i64>(0))).unwrap(),12);
    let root_signal=state.runtime.handles.lock().unwrap().get(&root).unwrap().cancel.clone();
    let grandchild_signal=state.runtime.handles.lock().unwrap().get(&grandchild).unwrap().cancel.clone();
    cancel(&state,&root).unwrap();
    assert!(root_signal.load(Ordering::SeqCst));assert!(grandchild_signal.load(Ordering::SeqCst));
    assert_eq!(get(&state,&child).unwrap()["status"],"cancelled");assert_eq!(get(&state,&grandchild).unwrap()["status"],"cancelled");
    let rows=list(&state,Some(&conv)).unwrap();
    for value in rows.as_array().unwrap() {cancel(&state,value["id"].as_str().unwrap()).unwrap();}
    tokio::time::timeout(Duration::from_secs(2),async {
        while !state.runtime.handles.lock().unwrap().is_empty() {tokio::time::sleep(Duration::from_millis(5)).await;}
    }).await.unwrap();
    assert!(state.active.lock().unwrap().is_none());assert!(!has_live_tasks(&state,&conv).unwrap());
}

#[test]
fn startup_recovery_interrupts_unfinished_tasks_without_resuming_or_altering_finished_work() {
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("test.sqlite3");let app=state(&path);let conv=conversation(&app);
    for status in ["queued","running","steering","cancelling","waiting_approval","completed","failed"] {
        app.with_db(|db|db.execute("INSERT INTO runtime_tasks(id,conversation_id,mode,title,status,created_at,updated_at) VALUES(?1,?2,'background','fixture',?1,?3,?3)",params![status,conv,now()])).unwrap();
    }
    app.with_db(|db|db.execute("INSERT INTO runtime_steering(task_id,message,created_at) VALUES('queued','queued correction',?1)",[now()])).unwrap();drop(app);
    let config=AppState::open_for_configuration(&path).unwrap();assert_eq!(get(&config,"queued").unwrap()["status"],"queued");drop(config);
    let app=AppState::open(&path).unwrap();
    for task in ["queued","running","steering","cancelling","waiting_approval"] {assert_eq!(get(&app,task).unwrap()["status"],"interrupted");}
    assert_eq!(get(&app,"completed").unwrap()["status"],"completed");assert_eq!(get(&app,"failed").unwrap()["status"],"failed");
    assert_eq!(app.with_db(|db|db.query_row("SELECT status FROM runtime_steering",[],|row|row.get::<_,String>(0))).unwrap(),"discarded");
    assert!(app.runtime.handles.lock().unwrap().is_empty());assert!(app.active.lock().unwrap().is_none());
}

#[tokio::test]
async fn asynchronous_analysis_delivers_a_result_without_claiming_the_foreground_or_executing_tools() {
    let fixture=Fixture::start(vec![Reply::json(json!({"text":"BACKGROUND_RESULT","model":"fixture-model","usage":{"input_tokens":3,"output_tokens":2,"total_tokens":5}}))]).await;
    let dir=tempfile::tempdir().unwrap();let state=proxy_state(&dir.path().join("test.sqlite3"),&fixture.base);let conv=conversation(&state);
    state.append(&conv,"user","SOURCE_SENTINEL","success").unwrap();
    let task=start_background(state.clone(),&conv,"Przygotuj krótką analizę",None).unwrap();let task_id=task["id"].as_str().unwrap();
    assert!(state.active.lock().unwrap().is_none());assert_eq!(task["mode"],"background");
    let result=wait_terminal(&state,task_id).await;assert_eq!(result["status"],"completed","{result}");assert_eq!(result["result"],"BACKGROUND_RESULT");
    assert!(state.active.lock().unwrap().is_none());
    let messages=state.messages(&conv).unwrap();let answers=messages.as_array().unwrap().iter().filter(|row|row["role"]=="assistant").collect::<Vec<_>>();
    assert_eq!(answers.len(),1);assert!(answers[0]["content"].as_str().unwrap().contains("BACKGROUND_RESULT"));assert_eq!(answers[0]["provider"],"claude");
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM tool_runs",[],|row|row.get::<_,i64>(0))).unwrap(),0);
    let events=task_events::query(&state,task_id,0,200).unwrap();let kinds=events.as_array().unwrap().iter().filter_map(|event|event["kind"].as_str()).collect::<Vec<_>>();
    assert!(kinds.contains(&"task.queued"));assert!(kinds.contains(&"task.started"));assert!(kinds.contains(&"task.finished"));
    let body=fixture.requests.lock().unwrap()[0].clone();assert!(body["prompt"].as_str().unwrap().contains("SOURCE_SENTINEL"));assert_eq!(body["tools"],json!([]));
    fixture.finish().await;
}

#[tokio::test]
async fn steering_during_delayed_http_restarts_with_new_context_and_never_publishes_stale_result() {
    let mut stale=Reply::json(json!({"text":"STALE_RESPONSE_MUST_NOT_BE_PUBLISHED","model":"fixture-model"}));stale.delay=Duration::from_millis(300);
    let fresh=Reply::json(json!({"text":"FRESH_STEERED_RESPONSE","model":"fixture-model"}));
    let fixture=Fixture::start(vec![stale,fresh]).await;
    let dir=tempfile::tempdir().unwrap();let state=proxy_state(&dir.path().join("test.sqlite3"),&fixture.base);let conv=conversation(&state);
    let task=start_background(state.clone(),&conv,"Oryginalny temat",None).unwrap();let task_id=task["id"].as_str().unwrap().to_owned();
    wait_requests(&fixture,1).await;
    steer(state.clone(),task_id.clone(),"STEERING_SENTINEL: zmień temat analizy".into()).await.unwrap();
    let result=wait_terminal(&state,&task_id).await;assert_eq!(result["status"],"completed","{result}");assert_eq!(result["result"],"FRESH_STEERED_RESPONSE");
    let output=state.messages(&conv).unwrap().to_string();assert!(output.contains("FRESH_STEERED_RESPONSE"));assert!(!output.contains("STALE_RESPONSE_MUST_NOT_BE_PUBLISHED"));
    let requests=fixture.requests.lock().unwrap().clone();assert_eq!(requests.len(),2);assert!(requests[1]["prompt"].as_str().unwrap().contains("STEERING_SENTINEL"));
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM runtime_steering WHERE task_id=?1 AND status='consumed'",[&task_id],|row|row.get::<_,i64>(0))).unwrap(),1);
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM api_usage WHERE status='running'",[],|row|row.get::<_,i64>(0))).unwrap(),0);
    assert!(state.active.lock().unwrap().is_none());fixture.finish().await;
}


// ---------- zadanie 11: zlecenia (delegate) ----------
#[test]
fn delegate_summary_truncates_and_redacts() {
    let text=format!("{} sk-fixturefixturefixture12 koniec","ą".repeat(20_000));
    let summary=delegate_summary("claude_code",Some(0.5),&text);
    assert!(summary.starts_with("Wynik zlecenia (Claude Code, koszt 0.50 USD)"));
    assert!(summary.contains("[Wynik skrócony do 24 KB"));
    assert!(summary.len()<25*1024+200);
    let short=delegate_summary("openai",None,"Wynik sk-fixturefixturefixture12");
    assert!(short.contains("[TOKEN UKRYTY]") && !short.contains("sk-fixture"));
}

#[cfg(unix)]
fn delegate_fixture(body:&str)->(tempfile::TempDir,Arc<AppState>,String,String) {
    let dir=tempfile::tempdir().unwrap();
    let state=state(&dir.path().join("t.sqlite3"));
    let bin=crate::claude_code::tests::fake_claude(dir.path(),body);
    crate::claude_code::save_config(&state,crate::claude_code::Config{enabled:true,binary:bin.to_string_lossy().into(),..Default::default()}).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    let message=state.append(&conv,"assistant","Zlecam","success").unwrap();
    let action=id();
    let script=json!({"agent":"claude_code","task":"Uruchom testy","working_directory":dir.path().to_string_lossy(),"context":""}).to_string();
    state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,kind) VALUES(?1,?2,?3,'Zlecam',?4,'','pending_approval',1,'t','delegate')",params![action,message,conv,script])).unwrap();
    (dir,state,conv,action)
}

#[cfg(unix)]
async fn wait_status(state:&AppState,want:&str)->String {
    for _ in 0..200 {
        if let Ok(Some((id,status)))=state.with_db(|db|db.query_row("SELECT id,status FROM runtime_tasks WHERE mode='delegate' ORDER BY created_at DESC LIMIT 1",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()) {
            if status==want {return id;}
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("zlecenie nie osiągnęło statusu {want}");
}

#[cfg(unix)]
#[tokio::test]
async fn delegate_claude_code_returns_result_to_parent() {
    let result=r#"{"type":"result","subtype":"success","num_turns":2,"total_cost_usd":0.01,"session_id":"s1","result":"Testy zielone sk-fixturefixturefixture12"}"#;
    let (_dir,state,conv,action)=delegate_fixture(&format!("read line\necho '{}'\necho '{result}'",crate::claude_code::tests::INIT));
    crate::core::approve(state.clone(),action.clone()).await.unwrap();
    let task=wait_status(&state,"completed").await;
    let messages=state.messages(&conv).unwrap();
    let last=messages.as_array().unwrap().iter().rev().find(|m|m["role"]=="assistant").unwrap()["content"].as_str().unwrap().to_string();
    assert!(last.starts_with("Wynik zlecenia (Claude Code") && last.contains("Testy zielone") && last.contains("[TOKEN UKRYTY]"),"{last}");
    assert_eq!(state.with_db(|db|db.query_row("SELECT status FROM tool_runs WHERE id=?1",[&action],|r|r.get::<_,String>(0))).unwrap(),"success");
    assert_eq!(state.with_db(|db|db.query_row("SELECT cost_usd FROM runtime_tasks WHERE id=?1",[&task],|r|r.get::<_,f64>(0))).unwrap(),0.01);
    assert!(crate::core::approve(state.clone(),action).await.is_err(),"drugie zatwierdzenie odrzucone");
}

#[cfg(unix)]
#[tokio::test]
async fn cancel_terminates_running_delegate_process() {
    let (_dir,state,_conv,action)=delegate_fixture(&format!("read line\necho '{}'\nsleep 30",crate::claude_code::tests::INIT));
    crate::core::approve(state.clone(),action.clone()).await.unwrap();
    let task=wait_status(&state,"running").await;
    for _ in 0..100 {if state.claude_code.active(&task) {break;} tokio::time::sleep(Duration::from_millis(50)).await;}
    assert!(state.claude_code.active(&task));
    let started=std::time::Instant::now();
    cancel(&state,&task).unwrap();
    for _ in 0..160 {if !state.claude_code.active(&task) {break;} tokio::time::sleep(Duration::from_millis(50)).await;}
    assert!(!state.claude_code.active(&task) && started.elapsed()<Duration::from_secs(8),"proces zlecenia zakończony po anulowaniu");
    assert_eq!(get(&state,&task).unwrap()["status"],"cancelled");
}
