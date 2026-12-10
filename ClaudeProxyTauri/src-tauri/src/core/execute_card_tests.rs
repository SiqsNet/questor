use super::*;

fn open(name:&str)->(Arc<AppState>,std::path::PathBuf) {
    let path=std::env::temp_dir().join(format!("execcard-{name}-{}.sqlite3",id()));
    (Arc::new(AppState::open(&path).unwrap()),path)
}
/// Karta diagnostyczna (odczyt logów działa na każdej platformie) w stanie `pending_approval`.
fn pending_card(state:&AppState)->(String,String) {
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    let cwd=std::env::temp_dir().to_string_lossy().to_string();
    let proposal=json!({"proposal":{"kind":"diagnostics","explanation":"Odczyt logów","operation":{"kind":"read_app_logs","before_id":0,"category":"","status":""}}}).to_string();
    apply_proposal(state,&conv,decode_local_text(&proposal).unwrap(),true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:Some(crate::openrouter::Provider::OpenRouter),model:Some("fixture")}).unwrap();
    let action=state.with_db(|db|db.query_row("SELECT id FROM tool_runs WHERE conversation_id=?1",[&conv],|r|r.get::<_,String>(0))).unwrap();
    (conv,action)
}

#[tokio::test] async fn execute_card_runs_the_card_and_does_not_call_the_model() {
    let (state,path)=open("run");
    let (conv,action)=pending_card(&state);
    let outcome=execute_card(&state,&action,&Arc::new(AtomicBool::new(false))).await.unwrap();
    match outcome {
        StepOutcome::Continue{conv:c,step,..}=>{assert_eq!(c,conv);assert_eq!(step,1);}
        StepOutcome::Stop=>panic!("karta zakończona sukcesem powinna pozwolić na kontynuację"),
    }
    let status=state.with_db(|db|db.query_row("SELECT status FROM tool_runs WHERE id=?1",[&action],|r|r.get::<_,String>(0))).unwrap();
    assert_eq!(status,"success");
    let requests=state.with_db(|db|db.query_row("SELECT count(*) FROM api_usage",[],|r|r.get::<_,i64>(0))).unwrap();
    assert_eq!(requests,0);
    drop(state);let _=std::fs::remove_file(path);
}
#[tokio::test] async fn execute_card_refuses_a_card_that_is_not_pending() {
    let (state,path)=open("twice");
    let (_,action)=pending_card(&state);
    let cancel=Arc::new(AtomicBool::new(false));
    execute_card(&state,&action,&cancel).await.unwrap();
    let error=execute_card(&state,&action,&cancel).await.err().expect("druga zgoda musi się nie udać");
    assert!(error.contains("nie oczekuje na zgodę"),"{error}");
    drop(state);let _=std::fs::remove_file(path);
}
#[tokio::test] async fn approve_entered_still_continues_with_the_model_path() {
    // approve_entered = execute_card + continue_turn: bez klucza dostawcy tura kończy się błędem konfiguracji, a nie panic.
    let (state,path)=open("approve");
    let (conv,action)=pending_card(&state);
    let result=approve_entered(state.clone(),action.clone(),Arc::new(AtomicBool::new(false))).await;
    assert!(result.is_err(),"brak skonfigurowanego dostawcy powinien dać błąd kontynuacji");
    let status=state.with_db(|db|db.query_row("SELECT status FROM tool_runs WHERE id=?1",[&action],|r|r.get::<_,String>(0))).unwrap();
    assert_eq!(status,"success");
    let notices=state.with_db(|db|db.query_row("SELECT count(*) FROM messages WHERE conversation_id=?1 AND role='system'",[&conv],|r|r.get::<_,i64>(0))).unwrap();
    assert_eq!(notices,1,"błąd kontynuacji ma trafić do rozmowy jako wiadomość systemowa");
    drop(state);let _=std::fs::remove_file(path);
}
