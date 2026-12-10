use super::*;
use crate::openrouter::Provider;

fn shell(script:&str)->Value {json!({"proposal":{"kind":"powershell","explanation":"Krok","script":script,"working_directory":""}})}

#[test] fn decode_local_proposals_returns_all_in_order() {
    let text=json!({"proposals":[shell("echo A"),shell("echo B")]}).to_string();
    let list=decode_local_proposals(&text).unwrap();
    assert_eq!(list.len(),2);
    assert!(matches!(&list[0],Proposal::PowerShell{script,..} if script=="echo A"));
    assert!(matches!(&list[1],Proposal::PowerShell{script,..} if script=="echo B"));
    assert_eq!(decode_local_proposals(&shell("x").to_string()).unwrap().len(),1);
    assert!(decode_local_proposals(&json!({"proposals":[]}).to_string()).is_err());
}
#[test] fn validate_local_response_accepts_proposals_and_rejects_final_mixed_with_actions() {
    let schema=schema(true,false,false);
    let ok=json!({"proposals":[shell("a"),shell("b")]}).to_string();
    assert!(validate_local_response(&ok,&schema).is_ok());
    let mixed=json!({"proposals":[json!({"proposal":{"kind":"final","text":"koniec"}}),shell("a")]}).to_string();
    assert_eq!(validate_local_response(&mixed,&schema).unwrap_err()["reason"],"final_with_other_calls");
    let too_many=json!({"proposals":(0..9).map(|n|shell(&format!("e{n}"))).collect::<Vec<_>>()}).to_string();
    assert_eq!(validate_local_response(&too_many,&schema).unwrap_err()["reason"],"too_many_tool_calls");
}

fn open_provider(name:&str,fixture_base:&str)->(AppState,String,tempfile::TempDir) {
    let _=(name,fixture_base);
    let dir=tempfile::tempdir().unwrap();
    let state=AppState::open(&dir.path().join("t.sqlite3")).unwrap();
    crate::openrouter::save(&state,Provider::OpenAi,"m","sk-fixture",false).unwrap();
    let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
    state.append(&conv,"user","Zbadaj logi","success").unwrap();
    (state,conv,dir)
}
fn diag_call(index:usize,before:i64)->Value {
    json!({"type":"function_call","status":"completed","call_id":format!("call_{index}"),"name":"cpt_diagnostics",
        "arguments":json!({"explanation":format!("Odczyt {index}"),"operation":{"kind":"read_app_logs","before_id":before,"category":"","status":""}}).to_string()})
}

#[tokio::test] async fn external_local_stages_a_card_per_call_in_autonomous_mode() {
    use crate::test_http::{Fixture,Reply};
    let fixture=Fixture::start(vec![Reply::json(json!({"status":"completed","model":"fixture-ai","output":[diag_call(0,1),diag_call(1,2)],"usage":{"total_tokens":7}}))]).await;
    let (state,conv,dir)=open_provider("multi",&fixture.base);
    crate::autonomy::set_enabled(&state,&conv,true).unwrap();
    let cwd=dir.path().to_string_lossy().to_string();
    external_local(&state,&conv,&cwd,0,Arc::new(AtomicBool::new(false)),Provider::OpenAi,&fixture.base).await.unwrap();
    let request=fixture.requests.lock().unwrap()[0].clone();
    assert_eq!(request["tool_choice"],"auto");
    let cards=state.with_db(|db|{let mut s=db.prepare("SELECT status,script FROM tool_runs WHERE conversation_id=?1 ORDER BY created_at,rowid")?;let r=s.query_map([&conv],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>();r}).unwrap();
    assert_eq!(cards.len(),2);
    assert!(cards.iter().all(|(status,_)|status=="pending_approval"));
    assert!(cards[0].1.contains("\"before_id\": 1") && cards[1].1.contains("\"before_id\": 2"),"{cards:?}");
    fixture.finish().await;
}
fn card_tags(state:&AppState,conv:&str)->Vec<(Option<String>,Option<String>)> {
    state.with_db(|db|{let mut s=db.prepare("SELECT call_id,call_group FROM tool_runs WHERE conversation_id=?1 ORDER BY created_at,rowid")?;let r=s.query_map([conv],|r|Ok((r.get(0)?,r.get(1)?)))?.collect();r}).unwrap()
}
#[tokio::test] async fn external_local_tags_each_card_with_its_call_id_and_group() {
    use crate::test_http::{Fixture,Reply};
    let fixture=Fixture::start(vec![Reply::json(json!({"status":"completed","model":"fixture-ai","output":[diag_call(0,1),diag_call(1,2)],"usage":{"total_tokens":7}}))]).await;
    let (state,conv,dir)=open_provider("tags",&fixture.base);
    crate::autonomy::set_enabled(&state,&conv,true).unwrap();
    let cwd=dir.path().to_string_lossy().to_string();
    external_local(&state,&conv,&cwd,0,Arc::new(AtomicBool::new(false)),Provider::OpenAi,&fixture.base).await.unwrap();
    let tags=card_tags(&state,&conv);
    assert_eq!(tags.len(),2);
    assert_eq!(tags[0].0.as_deref(),Some("call_0"));
    assert_eq!(tags[1].0.as_deref(),Some("call_1"));
    assert!(tags[0].1.is_some() && tags[0].1==tags[1].1,"{tags:?}");
    fixture.finish().await;
}
#[tokio::test] async fn single_call_in_required_mode_is_tagged_too() {
    use crate::test_http::{Fixture,Reply};
    let fixture=Fixture::start(vec![Reply::json(json!({"status":"completed","model":"fixture-ai","output":[diag_call(0,1)],"usage":{"total_tokens":7}}))]).await;
    let (state,conv,dir)=open_provider("single-tag",&fixture.base);
    let cwd=dir.path().to_string_lossy().to_string();
    external_local(&state,&conv,&cwd,0,Arc::new(AtomicBool::new(false)),Provider::OpenAi,&fixture.base).await.unwrap();
    assert_eq!(card_tags(&state,&conv)[0].0.as_deref(),Some("call_0"));
    fixture.finish().await;
}
#[tokio::test] async fn a_final_answer_creates_no_tagged_card() {
    use crate::test_http::{Fixture,Reply};
    let fixture=Fixture::start(vec![Reply::json(json!({"status":"completed","model":"fixture-ai","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Gotowe."}]}],"usage":{"total_tokens":7}}))]).await;
    let (state,conv,dir)=open_provider("final-tag",&fixture.base);
    crate::autonomy::set_enabled(&state,&conv,true).unwrap();
    let cwd=dir.path().to_string_lossy().to_string();
    external_local(&state,&conv,&cwd,0,Arc::new(AtomicBool::new(false)),Provider::OpenAi,&fixture.base).await.unwrap();
    assert!(card_tags(&state,&conv).is_empty());
    fixture.finish().await;
}
#[tokio::test] async fn step_counter_is_sent_in_the_trailing_state_message() {
    use crate::test_http::{Fixture,Reply};
    for step in [0i64,4] {
        let fixture=Fixture::start(vec![Reply::json(json!({"status":"completed","model":"fixture-ai","output":[diag_call(0,1)],"usage":{"total_tokens":7}}))]).await;
        let (state,conv,dir)=open_provider("counter",&fixture.base);
        let cwd=dir.path().to_string_lossy().to_string();
        external_local(&state,&conv,&cwd,step,Arc::new(AtomicBool::new(false)),Provider::OpenAi,&fixture.base).await.unwrap();
        let request=fixture.requests.lock().unwrap()[0].clone();
        let input=request["input"].as_array().unwrap();
        assert!(!input[0].to_string().contains("Wykonane kroki"),"prompt systemowy nie zawiera licznika kroków");
        let last=input.last().unwrap()["content"].as_str().unwrap();
        assert!(last.starts_with("[STAN TURY") && last.contains(&format!("Wykonane kroki: {step}.")) && last.contains("Nie ma limitu"),"{last}");
        fixture.finish().await;
    }
}
#[test] fn invalid_diagnostics_depth_names_the_limit_for_the_model() {
    let proposal=json!({"proposal":{"kind":"diagnostics","explanation":"Skan","operation":{"kind":"scan_directory","path":"/tmp","max_depth":6}}}).to_string();
    let details=decode_local_text(&proposal).err().expect("głębokość 6 jest poza limitem scan_directory");
    assert_eq!(details["reason"],"invalid_values");
    assert!(details["message"].as_str().unwrap_or_default().contains("od 0 do 3"),"{details}");
    let error=contract_error(&details);
    assert!(error.contains("invalid_values") && error.contains("od 0 do 3"),"{error}");
    // Błędy bez opisu (np. nieznane pole) zachowują dotychczasowy komunikat z samym kodem powodu.
    assert!(contract_error(&json!({"reason":"invalid_fields"})).contains("(invalid_fields)"));
}
#[tokio::test] async fn external_local_keeps_required_choice_when_conversation_is_not_autonomous() {
    use crate::test_http::{Fixture,Reply};
    let fixture=Fixture::start(vec![Reply::json(json!({"status":"completed","model":"fixture-ai","output":[diag_call(0,1)],"usage":{"total_tokens":7}}))]).await;
    let (state,conv,dir)=open_provider("single",&fixture.base);
    let cwd=dir.path().to_string_lossy().to_string();
    external_local(&state,&conv,&cwd,0,Arc::new(AtomicBool::new(false)),Provider::OpenAi,&fixture.base).await.unwrap();
    let request=fixture.requests.lock().unwrap()[0].clone();
    assert_eq!(request["tool_choice"],"required");
    assert_eq!(request["parallel_tool_calls"],false);
    fixture.finish().await;
}
