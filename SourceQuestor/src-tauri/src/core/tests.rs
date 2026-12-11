#[test]
fn ssh_without_sharing_is_a_copyable_suggestion_even_with_always_approval() {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("ssh-policy.sqlite3")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    state.set_conversation_auto_approve(&conv,true).unwrap();
    for proposal in [Proposal::PowerShell{explanation:"remote".into(),script:"ssh user@fixture uptime".into(),working_directory:String::new()},
        Proposal::SshSession{explanation:"remote".into(),command:"hostname; uptime".into()}] {
        apply_proposal(&state,&conv,proposal,true,&Exec{cwd:dir.path().to_str().unwrap(),step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    }
    assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM tool_runs WHERE conversation_id=?1",[&conv],|r|r.get::<_,i64>(0))).unwrap(),0);
    let rows=state.messages(&conv).unwrap();let text=rows.to_string();
    assert!(text.contains("ssh user@fixture uptime") && text.contains("hostname; uptime") && text.contains("Udostępnij agentowi") && text.contains("```"));
}
use super::*;
#[test]
fn admission_is_not_released_until_previous_turn_cleanup_finishes() {
    let dir=tempfile::tempdir().unwrap();let state=Arc::new(AppState::open(&dir.path().join("test.sqlite3")).unwrap());
    let conversation=state.create().unwrap();let conv=conversation["id"].as_str().unwrap();
    let (mut guard,cancel)=enter(state.clone(),conv).unwrap();guard.finish(&Ok::<_,String>(())).unwrap();
    let db=state.db.lock().unwrap();
    let dropper=std::thread::spawn(move ||drop(guard));
    let start=Instant::now();while !cancel.load(Ordering::SeqCst) && start.elapsed()<Duration::from_secs(2) {std::thread::sleep(Duration::from_millis(2));}
    assert!(cancel.load(Ordering::SeqCst));assert!(state.active.lock().unwrap().is_some());
    drop(db);dropper.join().unwrap();assert!(state.active.lock().unwrap().is_none());
}
#[tokio::test]
async fn foreground_steering_replaces_pending_proposals_and_resumes_without_execution() {
    use crate::test_http::{Fixture,Reply};
    let proposal=|script:&str|json!({"data":{"proposal":{"kind":"powershell","explanation":"Odczyt testowy","script":script,"working_directory":""}}});
    let mut stale=Reply::json(proposal("Write-Output 'STALE_DO_NOT_RUN'"));stale.delay=Duration::from_millis(250);
    let fixture=Fixture::start(vec![stale,Reply::json(proposal("Write-Output 'NEW_STILL_REQUIRES_APPROVAL'")),Reply::json(json!({"data":{"proposal":{"kind":"final","text":"FRESH_FINAL_AFTER_STEERING"}}}))]).await;
    let dir=tempfile::tempdir().unwrap();let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
    let conversation=state.create().unwrap();let conv=conversation["id"].as_str().unwrap().to_owned();
    let send_task=tokio::spawn({let state=state.clone();let conv=conv.clone();let cwd=dir.path().to_string_lossy().into_owned();async move {send(state,conv,"Oryginalne zadanie".into(),true,cwd).await}});
    tokio::time::timeout(Duration::from_secs(3),async {while fixture.requests.lock().unwrap().is_empty(){tokio::time::sleep(Duration::from_millis(5)).await;}}).await.unwrap();
    let task=crate::task_runtime::foreground_id(&state,&conv).unwrap().unwrap();
    crate::task_runtime::steer(state.clone(),task.clone(),"PIERWSZA_ZMIANA_KIERUNKU".into()).await.unwrap();
    send_task.await.unwrap().unwrap();
    let messages=state.messages(&conv).unwrap();
    assert!(!messages.to_string().contains("STALE_DO_NOT_RUN"));
    let card=messages.as_array().unwrap().iter().find(|message|message["action"]["status"]=="pending_approval").unwrap();
    assert_eq!(card["action"]["script"],"Write-Output 'NEW_STILL_REQUIRES_APPROVAL'");assert_eq!(card["action"]["stdout"],"");
    assert_eq!(crate::task_runtime::get(&state,&task).unwrap()["status"],"waiting_approval");
    crate::task_runtime::steer(state.clone(),task.clone(),"DRUGA_ZMIANA_BEZ_WYKONYWANIA".into()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4),async {loop {if crate::task_runtime::get(&state,&task).unwrap()["status"]=="completed" && state.active.lock().unwrap().is_none() {break;}tokio::time::sleep(Duration::from_millis(10)).await;}}).await.unwrap();
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM tool_runs WHERE status='rejected' AND stdout=''",[],|r|r.get::<_,i64>(0))).unwrap(),1);
    assert!(state.messages(&conv).unwrap().to_string().contains("FRESH_FINAL_AFTER_STEERING"));
    let requests=fixture.requests.lock().unwrap().clone();assert_eq!(requests.len(),3);assert!(requests[1]["prompt"].as_str().unwrap().contains("PIERWSZA_ZMIANA_KIERUNKU"));assert!(requests[2]["prompt"].as_str().unwrap().contains("DRUGA_ZMIANA_BEZ_WYKONYWANIA"));
    assert!(state.active.lock().unwrap().is_none());fixture.finish().await;
}
fn fixture_proxy(path:&std::path::Path,base:&str)->Arc<AppState> {
    let state=Arc::new(AppState::open(path).unwrap());
    let mut settings=state.settings().unwrap();settings.proxy_url=base.into();
    state.with_db(|db|db.execute("INSERT OR REPLACE INTO settings(key,value) VALUES('config',?1)",[serde_json::to_string(&settings).unwrap()])).unwrap();
    state.set_token("cp_fixture_nonsecret_key").unwrap();state
}
#[tokio::test]
async fn proxy_validates_before_success_and_keeps_usage_on_invalid_contract() {
    use crate::test_http::{Fixture,Reply};
    for data in [json!({"data":{"proposal":{"kind":"final","text":""}}}),json!({"data":{"proposal":{"kind":"powershell","explanation":"x","script":"whoami","working_directory":""}}}),json!({"error":{"message":"fixture"}})] {
        let fixture=Fixture::start(vec![Reply::json(data)]).await;
        let dir=tempfile::tempdir().unwrap();let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
        let response=request_at(&state,"/ask/json",json!({"schema":schema(false,false,false)}),None,Arc::new(AtomicBool::new(false)),Dispatch{purpose:"test",assigned_id:Some("invalid"),limit:Duration::from_secs(1)}).await;
        assert!(response.is_err());
        let status=state.with_db(|db|db.query_row("SELECT status FROM api_usage WHERE request_id='invalid'",[],|r|r.get::<_,String>(0))).unwrap();assert_eq!(status,"error");
        let success=state.with_db(|db|db.query_row("SELECT count(*) FROM technical_logs WHERE action='request' AND status='success'",[],|r|r.get::<_,i64>(0))).unwrap();assert_eq!(success,0);
        fixture.finish().await;
    }
}
#[tokio::test]
async fn proxy_timeout_and_truncated_transport_are_distinct_terminal_errors() {
    use crate::test_http::{Fixture,Reply};
    for slow in [true,false] {
        let mut reply=Reply::json(json!({"text":"ok"}));
        if slow {reply.delay=Duration::from_millis(100);} else {reply.extra_length=20;}
        let fixture=Fixture::start(vec![reply]).await;
        let dir=tempfile::tempdir().unwrap();let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
        let error=request_at(&state,"/ask",json!({}),None,Arc::new(AtomicBool::new(false)),Dispatch{purpose:"test",assigned_id:Some("transport"),limit:if slow {Duration::from_millis(20)} else {Duration::from_secs(1)}}).await.unwrap_err();
        assert_eq!(crate::reliability::classify(&error),if slow {crate::reliability::FailureKind::Timeout} else {crate::reliability::FailureKind::Interrupted});
        assert_eq!(state.with_db(|db|db.query_row("SELECT status FROM api_usage WHERE request_id='transport'",[],|r|r.get::<_,String>(0))).unwrap(),if slow {"timeout"} else {"error"});
        fixture.finish().await;
    }
}
#[tokio::test]
async fn aborting_a_turn_releases_admission_and_finishes_inflight_requests() {
    use crate::test_http::{Fixture,Reply};
    let mut reply=Reply::json(json!({"data":{"proposal":{"kind":"final","text":"late"}}}));reply.delay=Duration::from_millis(200);
    let fixture=Fixture::start(vec![reply]).await;
    let dir=tempfile::tempdir().unwrap();let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
    let conversation=state.create().unwrap();let conv=conversation["id"].as_str().unwrap().to_owned();
    let task=tokio::spawn({let state=state.clone();let conv=conv.clone();async move {send(state,conv,"test".into(),false,String::new()).await}});
    tokio::time::timeout(Duration::from_secs(2),async {while fixture.requests.lock().unwrap().is_empty() {tokio::time::sleep(Duration::from_millis(5)).await;}}).await.unwrap();
    let signal=state.active.lock().unwrap().as_ref().unwrap().cancel.clone();
    task.abort();assert!(task.await.unwrap_err().is_cancelled());
    assert!(signal.load(Ordering::SeqCst));assert!(state.active.lock().unwrap().is_none());
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM api_usage WHERE status='running'",[],|r|r.get::<_,i64>(0))).unwrap(),0);
    let (guard,_)=enter(state.clone(),&conv).unwrap();drop(guard);
    fixture.finish().await;
}
fn proxy_reply(proposal:Value)->crate::test_http::Reply {crate::test_http::Reply::json(json!({"data":{"proposal":proposal},"model":"fixture-model"}))}
fn final_reply(text:&str)->crate::test_http::Reply {proxy_reply(json!({"kind":"final","text":text}))}
fn diagnostics_reply(operation:Value)->crate::test_http::Reply {proxy_reply(json!({"kind":"diagnostics","explanation":"Ograniczony odczyt","operation":operation}))}
fn pending_action(state:&AppState,conv:&str)->String {
    state.with_db(|db|db.query_row("SELECT id FROM tool_runs WHERE conversation_id=?1 AND status='pending_approval'",[conv],|r|r.get::<_,String>(0))).unwrap()
}
fn request_prompt(fixture:&crate::test_http::Fixture,index:usize)->String {fixture.requests.lock().unwrap()[index]["prompt"].as_str().unwrap().to_owned()}

/// Regresja: skan ograniczony głębokością (complete=false) kończył turę wiadomością o wyniku częściowym
/// i nie trafiał do modelu. Teraz wymaga zatwierdzenia, po czym jego wynik trafia do kolejnego wywołania.
#[tokio::test]
async fn depth_limited_diagnostics_require_approval_and_continue_with_the_model() {
    use crate::test_http::Fixture;
    let fixture=Fixture::start(vec![final_reply("ANALIZA_PO_SKANIE")]).await;
    let dir=tempfile::tempdir().unwrap();
    let scan_dir=dir.path().join("scan");
    std::fs::create_dir_all(scan_dir.join("nested")).unwrap();
    std::fs::write(scan_dir.join("nested/keep.txt"),"keep").unwrap();
    #[cfg(unix)] {
        let outside=tempfile::tempdir().unwrap();std::fs::write(outside.path().join("outside.txt"),"OUTSIDE_LINK_TARGET").unwrap();
        std::os::unix::fs::symlink(outside.path(),scan_dir.join("link")).unwrap();
        std::mem::forget(outside);
    }
    let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
    let conversation=state.create().unwrap();
    let conv=conversation["id"].as_str().unwrap();
    state.append(conv,"user","Zrób pełne code review folderu scan","success").unwrap();
    let proposal=decode_local_text(&json!({"proposal":{"kind":"diagnostics","explanation":"Ograniczony odczyt","operation":{"kind":"scan_directory","path":scan_dir.to_str().unwrap(),"max_depth":0}}}).to_string()).unwrap();
    apply_proposal(&state,conv,proposal,true,&Exec{cwd:scan_dir.to_str().unwrap(),step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    let messages=state.messages(conv).unwrap();
    let action=&messages[1]["action"];
    // Zatwierdzanie bez zmian: przed zgodą nic nie jest odczytywane ani wysyłane do modelu.
    assert_eq!(action["type"],"diagnostics");assert_eq!(action["status"],"pending_approval");assert_eq!(action["stdout"],"");
    assert!(fixture.requests.lock().unwrap().is_empty());
    let action=action["id"].as_str().unwrap().to_owned();
    approve(state.clone(),action.clone()).await.unwrap();
    let rows=state.messages(conv).unwrap();
    assert_eq!(rows[1]["action"]["status"],"success");
    let stdout:Value=serde_json::from_str(rows[1]["action"]["stdout"].as_str().unwrap()).unwrap();
    assert_eq!(stdout["outcome"],"bounded");assert_eq!(stdout["complete"],false);assert_eq!(stdout["depth_limited_directories"],1);
    assert!(!rows.to_string().contains("[TOOL_PARTIAL]"));
    assert_eq!(rows.as_array().unwrap().last().unwrap()["content"],"ANALIZA_PO_SKANIE");
    let prompt=request_prompt(&fixture,0);
    assert!(prompt.contains("depth_limited_paths") && prompt.contains("bounded"));
    assert!(!prompt.contains("OUTSIDE_LINK_TARGET"));
    #[cfg(unix)] assert_eq!(stdout["skipped_links"],1);
    assert!(approve(state.clone(),action).await.is_err());
    assert!(scan_dir.join("nested/keep.txt").exists());
    let invalid=Proposal::Diagnostics{explanation:"too deep".into(),operation:crate::diagnostics::Operation::ScanDirectory{path:scan_dir.to_string_lossy().into_owned(),max_depth:4}};
    assert!(apply_proposal(&state,conv,invalid,true,&Exec{cwd:"",step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).is_err());
    assert!(state.active.lock().unwrap().is_none());
    fixture.finish().await;
}

/// Wynik częściowy (obcięty odczyt) też trafia do modelu, z jawnym zastrzeżeniem w rozmowie i w kontekście.
#[tokio::test]
async fn truncated_read_is_passed_to_the_model_with_a_caveat() {
    use crate::test_http::Fixture;
    let fixture=Fixture::start(vec![final_reply("ANALIZA_Z_ZASTRZEZENIEM")]).await;
    let dir=tempfile::tempdir().unwrap();let project=dir.path().join("project");std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("big.rs"),(1..=500).map(|i|format!("fn f{i}() {{}}")).collect::<Vec<_>>().join("\n")).unwrap();
    let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_owned();
    state.append(&conv,"user","Przejrzyj big.rs","success").unwrap();
    let operation=crate::diagnostics::Operation::ReadFiles{root:project.to_string_lossy().into(),paths:vec!["big.rs".into()],start_line:1,max_lines:20};
    apply_proposal(&state,&conv,Proposal::Diagnostics{explanation:"Odczyt".into(),operation},true,&Exec{cwd:project.to_str().unwrap(),step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    approve(state.clone(),pending_action(&state,&conv)).await.unwrap();
    let rows=state.messages(&conv).unwrap();
    assert_eq!(rows[1]["action"]["status"],"partial");
    assert!(rows[2]["content"].as_str().unwrap().starts_with("[TOOL_PARTIAL]"));assert_eq!(rows[2]["status"],"success");
    assert_eq!(rows[3]["content"],"ANALIZA_Z_ZASTRZEZENIEM");
    let prompt=request_prompt(&fixture,0);
    assert!(prompt.contains("next_start_line") && prompt.contains("TOOL_PARTIAL") && prompt.contains("fn f20()") && !prompt.contains("fn f21()"));
    fixture.finish().await;
}

/// Anulowanie i rzeczywisty błąd nadal zatrzymują pracę bez wywołania modelu ani ponowienia.
#[tokio::test]
async fn cancellation_and_real_errors_still_stop_without_the_model() {
    use crate::test_http::Fixture;
    let fixture=Fixture::start(vec![]).await;
    let dir=tempfile::tempdir().unwrap();
    let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_owned();
    state.append(&conv,"user","Przeskanuj","success").unwrap();
    let cwd=dir.path().to_str().unwrap();
    // Rzeczywisty błąd: folder nie istnieje.
    let missing=crate::diagnostics::Operation::ScanProject{path:dir.path().join("missing").to_string_lossy().into(),max_depth:2};
    apply_proposal(&state,&conv,Proposal::Diagnostics{explanation:"Skan".into(),operation:missing},true,&Exec{cwd,step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    let action=pending_action(&state,&conv);
    assert!(approve(state.clone(),action.clone()).await.unwrap_err().contains("DATA_UNAVAILABLE"));
    assert_eq!(state.with_db(|db|db.query_row("SELECT status FROM tool_runs WHERE id=?1",[&action],|r|r.get::<_,String>(0))).unwrap(),"error");
    // Anulowanie przed zgodą: karta jest anulowana i nie da się jej wykonać.
    let scan=crate::diagnostics::Operation::ScanProject{path:cwd.into(),max_depth:1};
    apply_proposal(&state,&conv,Proposal::Diagnostics{explanation:"Skan".into(),operation:scan},true,&Exec{cwd,step:1,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    let action=pending_action(&state,&conv);
    cancel(&state,&conv).unwrap();
    assert!(approve(state.clone(),action.clone()).await.is_err());
    assert_eq!(state.with_db(|db|db.query_row("SELECT status FROM tool_runs WHERE id=?1",[&action],|r|r.get::<_,String>(0))).unwrap(),"cancelled");
    // Anulowanie w trakcie wykonania: diagnostyka nie startuje, model nie jest wywoływany.
    let scan=crate::diagnostics::Operation::ScanProject{path:cwd.into(),max_depth:2};
    apply_proposal(&state,&conv,Proposal::Diagnostics{explanation:"Skan".into(),operation:scan},true,&Exec{cwd,step:2,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    let action=pending_action(&state,&conv);
    assert!(approve_entered(state.clone(),action,Arc::new(AtomicBool::new(true))).await.unwrap_err().starts_with("Anulowano"));
    assert!(fixture.requests.lock().unwrap().is_empty());
    fixture.finish().await;
}

/// Rozpoznanie projektu → odczyt źródeł → merytoryczna odpowiedź, z atrapą modelu (lokalny HTTP).
#[tokio::test]
async fn project_review_sequence_reads_sources_and_finishes_with_analysis() {
    use crate::test_http::Fixture;
    let dir=tempfile::tempdir().unwrap();let project=dir.path().join("project");
    for (path,body) in [("Cargo.toml","[package]\nname=\"demo\"\n"),("src/main.rs","fn main() {\n    let value = compute();\n    println!(\"{value}\");\n}\n"),("src/lib.rs","pub fn compute() -> i32 { 42 }\n"),
        ("target/debug/huge.bin","BUILD_ARTIFACT"),("node_modules/x/index.js","DEPENDENCY_CODE"),(".env","API_TOKEN=NEVER_SENT")] {
        let full=project.join(path);std::fs::create_dir_all(full.parent().unwrap()).unwrap();std::fs::write(full,body).unwrap();
    }
    let root=project.to_string_lossy().into_owned();
    let fixture=Fixture::start(vec![
        diagnostics_reply(json!({"kind":"scan_project","path":root,"max_depth":4})),
        diagnostics_reply(json!({"kind":"read_files","root":root,"paths":["Cargo.toml","src/main.rs","src/lib.rs",".env"],"start_line":1,"max_lines":200})),
        final_reply("REVIEW: main.rs wywołuje compute() z lib.rs; brak testów. Nie odczytano .env (plik wrażliwy)."),
    ]).await;
    let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_owned();
    send(state.clone(),conv.clone(),"Zrób pełne code review tego projektu".into(),true,root.clone()).await.unwrap();
    approve(state.clone(),pending_action(&state,&conv)).await.unwrap();
    approve(state.clone(),pending_action(&state,&conv)).await.unwrap();
    let after_scan=request_prompt(&fixture,1);
    assert!(after_scan.contains("src/main.rs") && after_scan.contains("Cargo.toml") && after_scan.contains("excluded_directories"));
    assert!(!after_scan.contains("BUILD_ARTIFACT") && !after_scan.contains("DEPENDENCY_CODE"));
    let after_read=request_prompt(&fixture,2);
    assert!(after_read.contains("let value = compute();") && after_read.contains("pub fn compute()"));
    assert!(!after_read.contains("NEVER_SENT") && after_read.contains("sensitive"));
    let rows=state.messages(&conv).unwrap();
    assert!(rows.as_array().unwrap().last().unwrap()["content"].as_str().unwrap().starts_with("REVIEW:"));
    let statuses=state.with_db(|db|{let mut s=db.prepare("SELECT status FROM tool_runs WHERE conversation_id=?1 ORDER BY step")?;let r=s.query_map([&conv],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>();r}).unwrap();
    assert_eq!(statuses,vec!["success","success"]);
    let task=crate::task_runtime::foreground_id(&state,&conv).unwrap();
    assert!(task.is_none_or(|task|crate::task_runtime::get(&state,&task).unwrap()["status"]!="waiting_approval"));
    fixture.finish().await;
}

/// „Kontynuuj” po skanie: identyczny skan nie jest wykonywany ponownie. Model dostaje poprzedni wynik
/// raz; jeśli dalej powtarza to samo, praca kończy się czytelnym [NO_PROGRESS] zamiast pętli.
#[tokio::test]
async fn continuation_reuses_the_previous_scan_and_never_loops_on_it() {
    use crate::test_http::Fixture;
    let dir=tempfile::tempdir().unwrap();let project=dir.path().join("project");
    std::fs::create_dir_all(project.join("src/deep/deeper")).unwrap();std::fs::write(project.join("src/main.rs"),"fn main(){}").unwrap();
    let root=project.to_string_lossy().into_owned();
    let scan=json!({"kind":"scan_project","path":root,"max_depth":1});
    let fixture=Fixture::start(vec![
        diagnostics_reply(scan.clone()),final_reply("Częściowe rozpoznanie."),
        // „kontynuuj” → model proponuje ten sam skan dwa razy.
        diagnostics_reply(scan.clone()),diagnostics_reply(scan.clone()),
        // druga rozmowa: po podpowiedzi model wybiera inny krok.
        diagnostics_reply(scan.clone()),final_reply("Odpowiedź z poprzedniego wyniku."),
    ]).await;
    let state=fixture_proxy(&dir.path().join("test.sqlite3"),&fixture.base);
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_owned();
    send(state.clone(),conv.clone(),"Zrób code review".into(),true,root.clone()).await.unwrap();
    approve(state.clone(),pending_action(&state,&conv)).await.unwrap();
    let error=send(state.clone(),conv.clone(),"kontynuuj".into(),true,root.clone()).await.unwrap_err();
    assert!(error.starts_with("[NO_PROGRESS]"),"{error}");assert!(error.contains("Wykonany zakres") || error.contains("nie wykonano"));
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM tool_runs WHERE conversation_id=?1",[&conv],|r|r.get::<_,i64>(0))).unwrap(),1);
    let hint=request_prompt(&fixture,3);
    assert!(hint.contains("[DUPLICATE_ACTION]") && hint.contains("POPRZEDNI WYNIK") && hint.contains("src/main.rs"));
    let rows=state.messages(&conv).unwrap();let last=rows.as_array().unwrap().last().unwrap();
    assert_eq!(last["role"],"system");assert!(last["content"].as_str().unwrap().starts_with("[NO_PROGRESS]"));
    assert!(state.active.lock().unwrap().is_none());
    // Wariant z postępem: jedna podpowiedź wystarcza, a odpowiedź korzysta z wcześniejszego wyniku.
    let other=state.create().unwrap()["id"].as_str().unwrap().to_owned();
    state.append(&other,"user","Zrób code review","success").unwrap();
    apply_proposal(&state,&other,Proposal::Diagnostics{explanation:"Skan".into(),operation:serde_json::from_value(scan.clone()).unwrap()},true,&Exec{cwd:&root,step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    approve(state.clone(),pending_action(&state,&other)).await.unwrap();
    assert!(state.messages(&other).unwrap().as_array().unwrap().last().unwrap()["content"]=="Odpowiedź z poprzedniego wyniku.");
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM tool_runs WHERE conversation_id=?1",[&other],|r|r.get::<_,i64>(0))).unwrap(),1);
    fixture.finish().await;
}

#[tokio::test]
async fn tool_timeout_preserves_output_and_stops_before_model_continuation() {
    let dir=tempfile::tempdir().unwrap();
    let state=Arc::new(AppState::open(&dir.path().join("test.sqlite3")).unwrap());
    let mut settings=state.settings().unwrap();settings.timeout_seconds=1;
    state.with_db(|db|db.execute("INSERT OR REPLACE INTO settings(key,value) VALUES('config',?1)",[serde_json::to_string(&settings).unwrap()])).unwrap();
    let conversation=state.create_with_provider("openai").unwrap();let conv=conversation["id"].as_str().unwrap();
    apply_proposal(&state,conv,Proposal::PowerShell{explanation:"timeout fixture".into(),script:if cfg!(windows) {"Write-Output 'PARTIAL_RESULT'; Start-Sleep -Seconds 20"} else {"echo PARTIAL_RESULT; sleep 20"}.into(),working_directory:String::new()},true,&Exec{cwd:dir.path().to_str().unwrap(),step:0,cancel:&AtomicBool::new(false),provider:Some(crate::openrouter::Provider::OpenAi),model:None}).unwrap();
    let messages=state.messages(conv).unwrap();let action=messages[0]["action"]["id"].as_str().unwrap().to_owned();
    approve(state.clone(),action).await.unwrap();
    let messages=state.messages(conv).unwrap();
    assert_eq!(messages[0]["action"]["status"],"timeout");
    assert!(messages[0]["action"]["stdout"].as_str().unwrap().contains("PARTIAL_RESULT"));
    assert!(messages[1]["content"].as_str().unwrap().contains("[TOOL_TIMEOUT]"));
}

#[test] fn delegate_proposal_is_staged_not_executed() {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    crate::claude_code::save_config(&state,crate::claude_code::Config{enabled:true,..Default::default()}).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    let cwd=dir.path().to_string_lossy().to_string();
    let proposal=Proposal::Delegate{explanation:"Zlecam testy".into(),agent:"claude_code".into(),task:"Uruchom testy".into(),working_directory:String::new(),context:String::new()};
    apply_proposal(&state,&conv,proposal,true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    let (kind,status,script):(String,String,String)=state.with_db(|db|db.query_row("SELECT kind,status,script FROM tool_runs WHERE conversation_id=?1",[&conv],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))).unwrap();
    assert_eq!((kind.as_str(),status.as_str()),("delegate","pending_approval"));
    let data:Value=serde_json::from_str(&script).unwrap();
    assert_eq!((data["agent"].as_str(),data["task"].as_str(),data["working_directory"].as_str()),(Some("claude_code"),Some("Uruchom testy"),Some(cwd.as_str())));
    assert_eq!(state.messages(&conv).unwrap()[0]["action"]["type"],"delegate");
    assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM runtime_tasks WHERE mode='delegate'",[],|r|r.get::<_,i64>(0))).unwrap(),0,"zlecenie czeka na zgodę");
}
#[test] fn delegate_rejects_unknown_or_disabled_agent_and_oversized_task() {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    let cwd=dir.path().to_string_lossy().to_string();
    let make=|agent:&str,task:String|Proposal::Delegate{explanation:"x".into(),agent:agent.into(),task,working_directory:String::new(),context:String::new()};
    assert!(apply_proposal(&state,&conv,make("claude_code","t".into()),true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).is_err(),"integracja wyłączona");
    crate::claude_code::save_config(&state,crate::claude_code::Config{enabled:true,..Default::default()}).unwrap();
    assert!(apply_proposal(&state,&conv,make("gemini","t".into()),true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).is_err());
    assert!(apply_proposal(&state,&conv,make("claude_code","x".repeat(20_001)),true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).is_err());
    assert!(apply_proposal(&state,&conv,make("openai","t".into()),true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).is_err(),"OpenAI bez klucza");
}
#[test] fn delegate_variant_only_when_an_agent_is_available() {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    let mut value=schema(true,false,false);
    assert!(delegate_rules(&state,&conv,&mut value).unwrap().is_empty());
    assert!(!value["properties"]["proposal"]["anyOf"].as_array().unwrap().iter().any(|v|v["properties"]["kind"]["enum"][0]=="delegate"));
    crate::claude_code::save_config(&state,crate::claude_code::Config{enabled:true,..Default::default()}).unwrap();
    let rules=delegate_rules(&state,&conv,&mut value).unwrap();
    assert!(rules.contains("asynchronicznie"));
    let variant=value["properties"]["proposal"]["anyOf"].as_array().unwrap().iter().find(|v|v["properties"]["kind"]["enum"][0]=="delegate").unwrap().clone();
    assert_eq!(variant["properties"]["agent"]["enum"],json!(["claude_code"]));
    let registry=crate::tool_registry::ToolRegistry::from_schema(&value).unwrap();
    assert!(registry.catalog().to_string().contains("cpt_delegate"));
}
#[test] fn external_local_commands_use_the_existing_approval_gate() {
    use crate::openrouter::Provider;
    let path=std::env::temp_dir().join(format!("local-provider-{}.sqlite3",id()));
    let state=AppState::open(&path).unwrap();
    let cwd=std::env::temp_dir();
    let cwd=cwd.to_str().unwrap();
    let cancel=AtomicBool::new(false);
    for provider in [Provider::OpenRouter,Provider::OpenAi] {
        let conversation=state.create_with_provider(provider.key()).unwrap();
        let conv=conversation["id"].as_str().unwrap();
        let json=json!({"proposal":{"kind":"powershell","explanation":"Sprawdzę katalog","script":"Get-ChildItem","working_directory":""}}).to_string();
        let fenced=format!("{}json\n{json}\n{}", "\x60\x60\x60", "\x60\x60\x60");
        apply_proposal(&state,conv,decode_local_text(&fenced).unwrap(),true,&Exec{cwd,step:0,cancel:&cancel,provider:Some(provider),model:Some("fixture-model")}).unwrap();
        let messages=state.messages(conv).unwrap();
        assert_eq!(messages[0]["provider"],provider.key());
        assert_eq!(messages[0]["action"]["status"],"pending_approval");
        // Brak limitu kroków od 12.11.2026; poza trybem lokalnym PowerShell nadal jest odrzucany.
        assert!(apply_proposal(&state,conv,decode_local_text(&json).unwrap(),false,&Exec{cwd,step:5,cancel:&cancel,provider:Some(provider),model:None}).is_err());
        assert_eq!(state.messages(conv).unwrap().as_array().unwrap().len(),1);
    }
    assert!(decode_local_text("Get-ChildItem").is_err());
    drop(state);
    std::fs::remove_file(path).unwrap();
}
#[tokio::test]
async fn disabled_proxy_stays_off_and_uses_an_external_provider() {
    let path=std::env::temp_dir().join(format!("proxy-off-{}.sqlite3",id()));
    let state=Arc::new(AppState::open(&path).unwrap());
    let old=state.create().unwrap();
    let conv=old["id"].as_str().unwrap();
    assert!(state.proxy_enabled().unwrap());
    let permit=state.proxy_access().await.unwrap();
    assert!(state.set_proxy_enabled(false).is_err());
    drop(permit);
    state.set_proxy_enabled(false).unwrap();
    assert_eq!(healthcheck(&state).await.unwrap_err(),"AI Proxy jest wyłączony.");
    assert_eq!(test_token(&state).await.unwrap_err(),"AI Proxy jest wyłączony.");
    assert_eq!(test_model(&state).await.unwrap_err(),"AI Proxy jest wyłączony.");
    assert_eq!(send(state.clone(),conv.into(),"test".into(),false,String::new()).await.unwrap_err(),
        "Zapisz klucz i model w sekcji OpenRouter.");
    assert_eq!(state.create().unwrap()["provider"],"openrouter");
    crate::openrouter::save_fallback(&state,false,"openai").unwrap();
    assert_eq!(state.create().unwrap()["provider"],"openai");
    assert_eq!(state.provider(conv).unwrap(),"claude");
    assert!(state.change_provider(conv,"claude").is_err());
    state.change_provider(conv,"openrouter").unwrap();
    assert!(state.messages(conv).unwrap()[0]["content"].as_str().unwrap().contains("z OpenAI na OpenRouter"));
    drop(state);
    let reopened=AppState::open(&path).unwrap();
    assert!(!reopened.proxy_enabled().unwrap());
    reopened.set_proxy_enabled(true).unwrap();
    assert!(reopened.proxy_access().await.is_ok());
    assert_eq!(reopened.create().unwrap()["provider"],"claude");
    drop(reopened);
    let _=std::fs::remove_file(path);
}

#[test] fn prompts_require_code_blocks_and_terminal_first() {
    // Zgłoszenie 13.11.2026: polecenia/pliki/prompty w blokach kodu (łatwe kopiowanie) i praca w widocznym terminalu.
    assert!(FORMAT_NOTE.contains("```bash") && FORMAT_NOTE.contains("```powershell") && FORMAT_NOTE.contains("prompt"));
    assert!(SHARED_SSH_INSTRUCTIONS.contains("wszystkie polecenia"), "{SHARED_SSH_INSTRUCTIONS}");
    #[cfg(unix)]
    {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    let path=std::env::temp_dir();
    if let Some(id)=state.ssh_terminal.test_shared_bash(&conv,&path) {
        let text=shared_terminal_instructions(&state,&conv);
        assert!(text.contains("terminal lokalny") && text.contains("nazwa historyczna") && text.contains("wszystkie polecenia"),"{text}");
        state.ssh_terminal.test_unshare(&id);
    }
    }
    assert!(crate::claude_code_tools::PROMPT_NOTE.contains("wszystkie polecenia") && crate::claude_code_tools::PROMPT_NOTE.contains("```"));
}
#[test] fn provider_errors_qualify_for_fallback() {
    for error in ["HTTP 500: błąd","HTTP 502: błąd","HTTP 503: błąd","HTTP 504: błąd","HTTP 429: limit",
        "Nie można użyć klucza AI Proxy", "Błąd połączenia lub timeout", "Nie uzyskano żadnej opinii"] {
        assert!(can_fallback(error),"{error}");
    }
    assert!(!can_fallback("Anulowano oczekiwanie."));
    assert!(!can_fallback("Folder roboczy nie istnieje."));
}
#[test] fn schema_and_decoder_require_complete_proposals() {
    let variants=schema(true,false,false)["properties"]["proposal"]["anyOf"].as_array().unwrap().clone();
    let shell=variants.iter().find(|v|v["properties"]["kind"]["enum"][0]=="powershell").unwrap();
    assert_eq!(shell["required"],json!(["kind","explanation","script","working_directory"]));
    assert_eq!(shell["additionalProperties"],false);
    assert_eq!(schema(false,false,false)["properties"]["proposal"]["anyOf"].as_array().unwrap().len(),2);
    let proposal=json!({"proposal":{"kind":"powershell","explanation":"Sprawdzę dyski.","script":"Get-PSDrive -PSProvider FileSystem","working_directory":""}});
    assert!(matches!(decode_proposal(proposal.clone()).unwrap(),Proposal::PowerShell{working_directory,..} if working_directory.is_empty()));
    for field in ["explanation","script","working_directory"] {
        let mut invalid=proposal.clone();
        invalid["proposal"].as_object_mut().unwrap().remove(field);
        let diagnostic=decode_proposal(invalid).err().unwrap();
        assert_eq!(diagnostic,json!({"reason":"invalid_fields","kind":"powershell"}));
    }
    assert!(decode_proposal(json!({"proposal":{"kind":"final","text":"ok","script":"whoami"}})).is_err());
    assert!(decode_proposal(json!({"proposal":{"kind":"app_config","explanation":"usunę zadanie","operation":{"kind":"job_delete"}}})).is_err());
    assert!(decode_proposal(json!({"proposal":{"kind":"app_config","explanation":"zmienię motyw","operation":{"kind":"settings","theme":"dark"}}})).is_ok());
}
#[test] fn contract_fails_closed() {
    assert!(serde_json::from_value::<Proposal>(json!({"kind":"powershell","script":"whoami"})).is_err());
    assert!(serde_json::from_value::<Proposal>(json!({"kind":"final","text":"ok","script":"whoami"})).is_err());
    assert!(validate_url("https://example.com").is_ok());
    assert!(validate_url("http://example.com").is_err());
    assert!(validate_url("https://user:pass@example.com").is_err());
}
#[test] fn folder_change_is_persisted_and_updates_only_waiting_actions() {
    let base=std::env::temp_dir().join(format!("claude-folder-{}",id()));
    let first=base.join("Folder pierwszy");let second=base.join("Zażółć drugi");
    std::fs::create_dir_all(&first).unwrap();std::fs::create_dir_all(&second).unwrap();
    let path=base.join("state.sqlite3");let state=AppState::open(&path).unwrap();
    let c=state.create().unwrap();let conv=c["id"].as_str().unwrap().to_string();
    let old=normalize_directory(&first.to_string_lossy()).unwrap();
    let new=normalize_directory(&second.to_string_lossy()).unwrap();
    let pending=id();let done=id();
    for (action,status) in [(&pending,"pending_approval"),(&done,"success")] {
        let message=state.append(&conv,"assistant","folder test","success").unwrap();
        state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES(?1,?2,?3,'test','Write-Output test',?4,?5,1,?6)",params![action,message,conv,old,status,now()])).unwrap();
    }
    assert_eq!(set_working_directory(&state,Some(&conv),&second.to_string_lossy()).unwrap(),new);
    assert_eq!(state.settings().unwrap().default_working_directory,new);
    let pending_path=state.with_db(|db|db.query_row("SELECT working_directory FROM tool_runs WHERE id=?1",[&pending],|r|r.get::<_,String>(0))).unwrap();
    let done_path=state.with_db(|db|db.query_row("SELECT working_directory FROM tool_runs WHERE id=?1",[&done],|r|r.get::<_,String>(0))).unwrap();
    assert_eq!(pending_path,new);assert_eq!(done_path,old);
    assert!(set_working_directory(&state,Some(&conv),&base.join("missing").to_string_lossy()).is_err());
    *state.active.lock().unwrap()=Some(Active{conversation_id:conv.clone(),cancel:Arc::new(AtomicBool::new(false))});
    assert!(set_working_directory(&state,Some(&conv),&first.to_string_lossy()).is_err());
    *state.active.lock().unwrap()=None;
    drop(state);let state=AppState::open(&path).unwrap();assert_eq!(state.settings().unwrap().default_working_directory,new);
    assert_eq!(state.conversations("",false).unwrap()[0]["working_directory"],new);
    drop(state);assert_eq!(base.parent(),Some(std::env::temp_dir().as_path()));std::fs::remove_dir_all(&base).unwrap();
}
#[test] fn token_is_bound_to_request_origin() {
    let path=std::env::temp_dir().join(format!("claude-origin-{}.sqlite3",id()));
    let state=AppState::open(&path).unwrap();
    // Od 13.11.2026 brak adresu domyślnego: bez adresu token nie ma do czego się przypisać.
    assert!(save_settings(&state,"".into(),"dark".into(),"auto".into(),60,30,Some("cp_nonsecret_test_value_123456".into())).is_err());
    save_settings(&state,"https://proxy.example.net".into(),"dark".into(),"auto".into(),60,30,None).unwrap();
    state.set_token("cp_nonsecret_test_value_123456").unwrap();
    assert!(state.token_for_url("https://proxy.example.net").is_ok());
    assert_eq!(state.token_for_url("").unwrap_err(),PROXY_URL_MISSING);
    assert!(state.token_for_url("https://example.com").is_err());
    save_settings(&state,"https://example.com".into(),"dark".into(),"auto".into(),60,30,None).unwrap();
    assert!(!state.settings().unwrap().token_present);
    assert!(state.token_for_url("https://example.com").is_err());
    drop(state);std::fs::remove_file(path).unwrap();
}
#[tokio::test] async fn approval_executes_in_the_edited_directory() {
    let base=std::env::temp_dir().join(format!("claude-folder-exec-{}",id()));
    let first=base.join("Old folder");let second=base.join("Nowy folder żółty");
    std::fs::create_dir_all(&first).unwrap();std::fs::create_dir_all(&second).unwrap();
    let state=Arc::new(AppState::open(&base.join("state.sqlite3")).unwrap());
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    let msg=state.append(&conv,"assistant","Read current directory","success").unwrap();let action=id();
    state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES(?1,?2,?3,'test',?6,?4,'pending_approval',1,?5)",params![action,msg,conv,first.to_string_lossy(),now(),if cfg!(windows) {"Get-Location | Select-Object -ExpandProperty Path"} else {"pwd"}])).unwrap();
    let expected=set_working_directory(&state,Some(&conv),&second.to_string_lossy()).unwrap();
    // No API key in this isolated state: the local action succeeds, then model
    // follow-up fails before HTTP. No remote request is needed for this test.
    assert!(approve(state.clone(),action.clone()).await.is_err());
    let (out,status)=state.with_db(|db|db.query_row("SELECT stdout,status FROM tool_runs WHERE id=?1",[&action],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))).unwrap();
    assert_eq!(status,"success");assert_eq!(out.trim(),expected);
    drop(state);assert_eq!(base.parent(),Some(std::env::temp_dir().as_path()));std::fs::remove_dir_all(base).unwrap();
}
/// Błąd polecenia (kod wyjścia ≠ 0) nie kończy pracy: model dostaje wynik i [TOOL_ERROR]. Trzeci błąd z rzędu w turze zatrzymuje pracę [TOOL_FAILED].
#[tokio::test] async fn tool_error_continues_to_model_until_consecutive_limit() {
    let base=std::env::temp_dir().join(format!("claude-tool-error-{}",id()));std::fs::create_dir_all(&base).unwrap();
    let state=Arc::new(AppState::open(&base.join("state.sqlite3")).unwrap());
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    state.append(&conv,"user","Zdiagnozuj","success").unwrap();
    let stage=|status:&str|{let msg=state.append(&conv,"assistant","krok","success").unwrap();let action=id();
        state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES(?1,?2,?3,'test','exit 3',?4,?5,1,?6)",params![action,msg,conv,base.to_string_lossy(),status,now()])).unwrap();action};
    // Pierwszy błąd: wynik idzie do modelu (tu bez klucza API, więc kontynuacja kończy się błędem przed HTTP), a nie [TOOL_FAILED].
    let first=stage("pending_approval");
    assert!(approve(state.clone(),first.clone()).await.is_err());
    *state.active.lock().unwrap()=None;
    let rows=state.messages(&conv).unwrap();let text=serde_json::to_string(&rows).unwrap();
    assert!(text.contains("[TOOL_ERROR]") && text.contains("kod wyjścia 3") && !text.contains("[TOOL_FAILED]"),"{text}");
    let notice=rows.as_array().unwrap().iter().find(|m|m["content"].as_str().unwrap_or_default().starts_with("[TOOL_ERROR]")).unwrap();
    assert_eq!(notice["status"],"success");
    // Trzeci błąd z rzędu: praca zatrzymana bez wywołania modelu.
    stage("error");let third=stage("pending_approval");
    assert!(approve(state.clone(),third).await.is_ok());
    let last=state.messages(&conv).unwrap().as_array().unwrap().last().unwrap().clone();
    assert!(last["content"].as_str().unwrap().starts_with("[TOOL_FAILED] Zatrzymano pracę: 3 kolejne"),"{last}");
    // Backend może jeszcze kończyć automatyczne zatwierdzanie po approve().
    // Poczekaj na zwolnienie jego Arc i uchwytów SQLite przed usuwaniem plików na Windows.
    let released=Arc::downgrade(&state);
    drop(state);
    tokio::time::timeout(std::time::Duration::from_secs(2),async {
        while released.strong_count()>0 {tokio::time::sleep(std::time::Duration::from_millis(10)).await;}
    }).await.expect("zadania w tle nie zwolniły testowej bazy");
    // Arc reaches zero before all fields finish dropping. Retry Windows sharing
    // errors while the last SQLite handles close; other cleanup errors still fail.
    let scratch_root=std::env::temp_dir().canonicalize().unwrap();
    let target=base.canonicalize().unwrap();assert_eq!(target.parent(),Some(scratch_root.as_path()));
    tokio::time::timeout(std::time::Duration::from_secs(2),async {
        loop {match std::fs::remove_dir_all(&target) {
            Ok(())=>break,
            Err(error) if cfg!(windows) && matches!(error.raw_os_error(),Some(32|33))=>tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            Err(error)=>panic!("sprzątanie testowej bazy: {error}"),
        }}
    }).await.expect("uchwyty testowej bazy pozostały otwarte");
}
#[tokio::test] async fn rejected_action_cannot_run() {
    let path=std::env::temp_dir().join(format!("claude-approval-{}.sqlite3",id()));
    let state=Arc::new(AppState::open(&path).unwrap());let c=state.create().unwrap();let conv=c["id"].as_str().unwrap();let message=state.append(conv,"assistant","test","success").unwrap();
    let a=id();state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES(?1,?2,?3,'test','throw 1','','pending_approval',1,?4)",params![a,message,conv,now()])).unwrap();
    reject(&state,&a).unwrap();assert!(approve(state.clone(),a).await.unwrap_err().contains("nie oczekuje"));
    drop(state);std::fs::remove_file(path).unwrap();
}

#[test] fn shared_data_joins_browser_card_and_terminal_screen() {
    assert_eq!(shared_data(None,None),None);
    assert_eq!(shared_data(Some("karta"),None).as_deref(),Some("karta"));
    assert_eq!(shared_data(None,Some("ekran")).as_deref(),Some("ekran"));
    assert_eq!(shared_data(Some("karta"),Some("ekran")).as_deref(),Some("karta\n\nekran"));
}

/// Ekran terminala trafia do tury modelu (po zamaskowaniu sekretów), a instrukcja mówi modelowi, że go ma.
#[cfg(unix)]
#[tokio::test(flavor="multi_thread")]
async fn terminal_screen_reaches_the_model_context_with_secrets_masked() {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    assert!(terminal_screen(&state,&conv).is_none(),"bez udostępnienia nic nie trafia do modelu");
    let Some(_id)=state.ssh_terminal.test_shared_bash(&conv,dir.path()) else {eprintln!("pominięto: brak bash");return};
    let token=state.ssh_terminal.grant(&conv).unwrap();
    // Log pojawia się poza ramką polecenia agenta (zadanie w tle), więc nie jest w historii i ekran musi go pokazać.
    state.ssh_terminal.run(&conv,&token,"(sleep 1; echo 'ERROR nginx: upstream timed out'; echo 'DB_PASSWORD=Sup3rTajne!') &",30,std::sync::Arc::new(AtomicBool::new(false))).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2300)).await;
    let text=terminal_screen(&state,&conv).expect("ekran udostępnionej sesji");
    assert!(text.starts_with("EKRAN TERMINALA") && text.contains("ERROR nginx: upstream timed out"),"{text}");
    assert!(!text.contains("Sup3rTajne") && text.contains("DB_PASSWORD"),"sekret zamaskowany: {text}");
    assert!(!text.contains("CPT_"),"{text}");
    let instructions=shared_terminal_instructions(&state,&conv);
    assert!(instructions.contains("EKRAN TERMINALA") && !instructions.contains("prywatny zapis"),"{instructions}");
}

#[test] fn browser_action_is_in_the_schema_only_for_a_shared_card_and_decodes_strictly() {
    let kinds=|shared:bool|schema(true,false,shared)["properties"]["proposal"]["anyOf"].as_array().unwrap().iter().map(|v|v["properties"]["kind"]["enum"][0].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(kinds(true).contains(&"browser_action".to_string()) && kinds(true).contains(&"browser_click".to_string()));
    assert!(!kinds(false).contains(&"browser_action".to_string()));
    let ok=json!({"proposal":{"kind":"browser_action","explanation":"opis","action":"type","element_id":"u","text":"admin","key":"","url":"","selector":"","amount":0}});
    assert!(matches!(decode_proposal(ok.clone()),Ok(Proposal::BrowserAction{..})));
    let mut missing=ok.clone();missing["proposal"].as_object_mut().unwrap().remove("amount");
    assert!(decode_proposal(missing).is_err(),"wszystkie pola są wymagane");
    let mut extra=ok.clone();extra["proposal"]["evaluate"]=json!("alert(1)");
    assert!(decode_proposal(extra).is_err(),"nieznane pola odrzucane");
    let mut huge=ok;huge["proposal"]["text"]=json!("x".repeat(9000));
    assert!(decode_proposal(huge).is_err());
}


#[test]
fn production_wire_schemas_are_strict_and_have_no_null_schema_arrays() {
    fn walk(s:&Value) {
        if let Some(variants)=s.get("anyOf") {assert!(variants.is_array(),"anyOf must be an array: {s}");for branch in variants.as_array().unwrap(){walk(branch);}}
        if s["type"]=="object" {
            let properties=s["properties"].as_object().expect("object properties");let required=s["required"].as_array().expect("required array");
            assert_eq!(required.len(),properties.len());assert_eq!(s["additionalProperties"],false);
            for (key,child) in properties {assert!(required.contains(&json!(key)),"missing {key}");walk(child);}
        }
        if s["type"]=="array" {walk(s.get("items").expect("array items"));}
    }
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("schemas.sqlite3")).unwrap();let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();crate::stage_plan::enable(&state,&conv,true).unwrap();
    for (local,ssh,browser) in [(false,false,false),(true,false,false),(true,true,true)] {
        let mut source=schema(local,ssh,browser);crate::stage_plan::add_schema(&state,&conv,&mut source,local,ssh).unwrap();let registry=crate::tool_registry::ToolRegistry::from_schema(&source).unwrap();let ai=registry.openai_definitions();let router=registry.openrouter_definitions();
        for (i,function) in ai.as_array().unwrap().iter().enumerate(){walk(&function["parameters"]);assert_eq!(function["parameters"],router[i]["function"]["parameters"]);}
    }
}
