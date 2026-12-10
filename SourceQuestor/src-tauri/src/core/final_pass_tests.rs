use super::*;
use crate::openrouter::Provider;

fn pending_diag(state:&AppState,conv:&str,before:i64) {
    let proposal=json!({"proposal":{"kind":"diagnostics","explanation":"Odczyt logów","operation":{"kind":"read_app_logs","before_id":before,"category":"","status":""}}}).to_string();
    let cwd=std::env::temp_dir().to_string_lossy().to_string();
    apply_proposal(state,conv,decode_local_text(&proposal).unwrap(),true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:Some(Provider::OpenAi),model:Some("fixture")}).unwrap();
}
fn statuses(state:&AppState,conv:&str)->Vec<String> {
    state.with_db(|db|{let mut s=db.prepare("SELECT status FROM tool_runs WHERE conversation_id=?1 ORDER BY created_at,rowid")?;let r=s.query_map([conv],|r|r.get(0))?.collect();r}).unwrap()
}

#[tokio::test] async fn continue_turn_runs_leftover_pending_cards_before_asking_the_model() {
    // Dostawca bez klucza: gdyby continue_turn zapytał model, zwróciłby błąd konfiguracji.
    let dir=tempfile::tempdir().unwrap();
    let state=Arc::new(AppState::open(&dir.path().join("t.sqlite3")).unwrap());
    let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
    crate::autonomy::set_enabled(&state,&conv,true).unwrap();
    let mut settings=crate::autonomy::settings(&state).unwrap();
    settings.max_steps=1;
    crate::autonomy::save_settings(&state,settings).unwrap();
    pending_diag(&state,&conv,0);
    let cwd=dir.path().to_string_lossy().to_string();
    let result=continue_turn(state.clone(),&conv,true,&cwd,0,Arc::new(AtomicBool::new(false)),Some(Provider::OpenAi)).await;
    assert!(result.is_ok(),"{result:?}");
    assert_eq!(statuses(&state,&conv),vec!["success"]);
    let last:String=state.with_db(|db|db.query_row("SELECT content FROM messages WHERE conversation_id=?1 AND role='system' ORDER BY rowid DESC LIMIT 1",[&conv],|r|r.get(0))).unwrap();
    assert!(last.starts_with("[BUDGET_EXHAUSTED]"),"{last}");
}

#[test] fn an_identical_card_that_is_still_pending_counts_as_a_duplicate() {
    let dir=tempfile::tempdir().unwrap();
    let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
    pending_diag(&state,&conv,7);
    let proposal=json!({"proposal":{"kind":"diagnostics","explanation":"Jeszcze raz","operation":{"kind":"read_app_logs","before_id":7,"category":"","status":""}}}).to_string();
    let cwd=std::env::temp_dir().to_string_lossy().to_string();
    let error=apply_proposal(&state,&conv,decode_local_text(&proposal).unwrap(),true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:Some(Provider::OpenAi),model:Some("fixture")}).unwrap_err();
    assert!(error.starts_with(DUPLICATE_PREFIX),"{error}");
    assert_eq!(statuses(&state,&conv),vec!["pending_approval"]);
}

#[tokio::test] async fn a_failure_in_the_middle_of_a_batch_rejects_the_cards_staged_from_that_response() {
    use crate::test_http::{Fixture,Reply};
    let ok=json!({"type":"function_call","status":"completed","call_id":"call_0","name":"cpt_diagnostics",
        "arguments":json!({"explanation":"Odczyt","operation":{"kind":"read_app_logs","before_id":1,"category":"","status":""}}).to_string()});
    let bad=json!({"type":"function_call","status":"completed","call_id":"call_1","name":"cpt_powershell",
        "arguments":json!({"explanation":"Krok","script":"ls","working_directory":"/nie-ma-takiego-folderu-xyz"}).to_string()});
    let fixture=Fixture::start(vec![Reply::json(json!({"status":"completed","model":"fixture-ai","output":[ok,bad],"usage":{"total_tokens":7}}))]).await;
    let dir=tempfile::tempdir().unwrap();
    let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    crate::openrouter::save(&state,Provider::OpenAi,"m","sk-fixture",false).unwrap();
    let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
    state.append(&conv,"user","Zbadaj","success").unwrap();
    crate::autonomy::set_enabled(&state,&conv,true).unwrap();
    let cwd=dir.path().to_string_lossy().to_string();
    let error=external_local(&state,&conv,&cwd,0,Arc::new(AtomicBool::new(false)),Provider::OpenAi,&fixture.base).await.unwrap_err();
    assert!(error.contains("Folder"),"{error}");
    assert_eq!(statuses(&state,&conv),vec!["rejected"],"karta z tej samej odpowiedzi nie może zostać oczekująca");
    fixture.finish().await;
}

#[test] fn load_skill_and_read_skill_file_are_part_of_the_local_tool_contract() {
    let schema=schema(true,false,false);
    let load=json!({"proposal":{"kind":"diagnostics","explanation":"Wczytuję skill","operation":{"kind":"load_skill","name":"review"}}});
    assert!(validate_agent_value(&load,&schema).is_ok());
    assert!(matches!(decode_local_text(&load.to_string()).unwrap(),Proposal::Diagnostics{..}));
    let read=json!({"proposal":{"kind":"diagnostics","explanation":"Plik skilla","operation":{"kind":"read_skill_file","name":"review","path":"references/a.md","offset":0}}});
    assert!(validate_agent_value(&read,&schema).is_ok());
    let without_offset=json!({"proposal":{"kind":"diagnostics","explanation":"Plik skilla","operation":{"kind":"read_skill_file","name":"review","path":"references/a.md"}}});
    // Walidator semantyczny dopuszcza brak offset (wartość domyślna 0), ale natywny kontrakt narzędzia (tryb strict) go wymaga.
    assert!(validate_agent_value(&without_offset,&schema).is_ok());
    assert!(serde_json::from_str::<crate::diagnostics::Operation>(&json!({"kind":"read_skill_file","name":"r","path":"a.md"}).to_string()).is_ok(),"zapisane karty bez offset nadal się dekodują");
    let bad=json!({"proposal":{"kind":"diagnostics","explanation":"x","operation":{"kind":"load_skill"}}});
    assert!(validate_agent_value(&bad,&schema).is_err());
    let registry=crate::tool_registry::ToolRegistry::from_schema(&schema).unwrap();
    let args=json!({"explanation":"Wczytuję skill","operation":{"kind":"load_skill","name":"review"}}).to_string();
    assert_eq!(registry.normalize_call("cpt_diagnostics",&args).unwrap()["proposal"]["operation"]["kind"],"load_skill");
    let strict_missing=json!({"explanation":"Plik","operation":{"kind":"read_skill_file","name":"review","path":"a.md"}}).to_string();
    assert!(registry.normalize_call("cpt_diagnostics",&strict_missing).is_err(),"natywne wywołanie bez offset jest odrzucane i wraca jako poprawka kontraktu");
    let strict_ok=json!({"explanation":"Plik","operation":{"kind":"read_skill_file","name":"review","path":"a.md","offset":0}}).to_string();
    assert!(registry.normalize_call("cpt_diagnostics",&strict_ok).is_ok());
}

#[test] fn slash_command_loads_the_skill_into_the_conversation_as_a_system_message() {
    let dir=tempfile::tempdir().unwrap();
    let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
    state.with_db(|db|db.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at) VALUES('s1','Review','skill','/s/review/SKILL.md','---\nname: review\ndescription: r\n---\nPrzejrzyj $ARGUMENTS.',1,'t')",[])).unwrap();
    state.with_db(|db|crate::skills::sync(db)).unwrap();
    apply_skill_command(&state,&conv,"/review src/lib.rs").unwrap();
    let last:(String,String)=state.with_db(|db|db.query_row("SELECT role,content FROM messages WHERE conversation_id=?1 ORDER BY rowid DESC LIMIT 1",[&conv],|r|Ok((r.get(0)?,r.get(1)?)))).unwrap();
    assert_eq!(last.0,"system");
    assert!(last.1.contains("/review") && last.1.contains("Przejrzyj src/lib.rs."),"{}",last.1);
    let count=|state:&AppState|state.with_db(|db|db.query_row("SELECT count(*) FROM messages WHERE conversation_id=?1",[&conv],|r|r.get::<_,i64>(0))).unwrap();
    let before=count(&state);
    apply_skill_command(&state,&conv,"zwykła wiadomość").unwrap();
    apply_skill_command(&state,&conv,"/nie-ma-takiego").unwrap();
    assert_eq!(count(&state),before,"bez rozpoznanego skilla nic nie jest dopisywane");
}

#[test] fn memory_operations_are_part_of_the_local_tool_contract() {
    let schema=schema(true,false,false);
    let save=json!({"proposal":{"kind":"diagnostics","explanation":"Zapamiętuję preferencję","operation":{"kind":"memory_save","scope":"global","category":"feedback","title":"Styl","summary":"Krótko","content":"Odpowiadaj zwięźle."}}});
    assert!(validate_agent_value(&save,&schema).is_ok());
    assert!(matches!(decode_local_text(&save.to_string()).unwrap(),Proposal::Diagnostics{..}));
    for operation in [json!({"kind":"memory_search","query":"nginx"}),json!({"kind":"memory_read","id":"abcdef12"}),json!({"kind":"memory_forget","id":"abcdef12"})] {
        let proposal=json!({"proposal":{"kind":"diagnostics","explanation":"Pamięć","operation":operation}});
        assert!(validate_agent_value(&proposal,&schema).is_ok(),"{proposal}");
    }
    let registry=crate::tool_registry::ToolRegistry::from_schema(&schema).unwrap();
    let ok=json!({"explanation":"Zapis","operation":{"kind":"memory_save","scope":"project","category":"fact","title":"T","summary":"S","content":"C"}}).to_string();
    assert!(registry.normalize_call("cpt_diagnostics",&ok).is_ok());
    let wrong_enum=json!({"explanation":"Zapis","operation":{"kind":"memory_save","scope":"wszedzie","category":"fact","title":"T","summary":"S","content":"C"}}).to_string();
    assert!(registry.normalize_call("cpt_diagnostics",&wrong_enum).is_err(),"zakres spoza enum jest odrzucany");
    let no_category=json!({"explanation":"Zapis","operation":{"kind":"memory_save","scope":"global","title":"T","summary":"S","content":"C"}}).to_string();
    assert!(registry.normalize_call("cpt_diagnostics",&no_category).is_err());
}
