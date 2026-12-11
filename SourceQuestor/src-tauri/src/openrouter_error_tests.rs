use super::*;
use crate::test_http::{Fixture, Reply};

#[tokio::test]
async fn http_errors_preserve_provider_details_without_credentials_or_unrelated_body() {
    for provider in [Provider::OpenAi, Provider::OpenRouter] {
        for status in [400, 401, 403, 429, 500] {
            let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("error.sqlite3")).unwrap();
            let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();let secret="fixture-credential-that-must-not-leak";
            save(&state,provider,"vendor/model",secret,false).unwrap();state.append(&conv,"user","question","success").unwrap();
            let mut reply=Reply::json(json!({"error":{"message":format!("Invalid schema for function cpt_diagnostics; credential={secret}"),"type":"invalid_request_error","code":"invalid_function_parameters","param":"tools[3].parameters","debug":"PRIVATE_BODY_DO_NOT_LOG"},"prompt":"PRIVATE_BODY_DO_NOT_LOG"}));reply.status=status;
            let fixture=Fixture::start(vec![reply]).await;
            let result=local_response(&state,&conv,provider,Arc::new(AtomicBool::new(false)),&fixture.base,LocalTurn{instructions:"Read only",browser:None,schema:crate::library::response_schema(),choice:ToolChoice::Auto,state_note:""}).await.unwrap_err();
            assert!(result.contains("Invalid schema"),"{result}");assert!(result.contains("tools[3].parameters"),"{result}");
            assert!(!result.contains(secret));assert!(!result.contains("Sprawdź obsługę"));
            let log:String=state.with_read(|db|db.query_row("SELECT details_json FROM technical_logs WHERE conversation_id=?1 AND category=?2 AND action='chat' AND status!='started' ORDER BY id DESC LIMIT 1",params![conv,provider.key()],|r|r.get(0))).unwrap();let details:Value=serde_json::from_str(&log).unwrap();
            assert_eq!(details["http_status"],status);assert_eq!(details["provider_error"]["code"],"invalid_function_parameters");assert_eq!(details["provider_error"]["param"],"tools[3].parameters");assert_eq!(details["provider_error"]["type"],"invalid_request_error");
            assert!(details["upstream_request_id"].as_str().is_some());assert!(!log.contains(secret));assert!(!log.contains("PRIVATE_BODY_DO_NOT_LOG"));
            let running:i64=state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage WHERE finished_at IS NULL",[],|r|r.get(0))).unwrap();assert_eq!(running,0);fixture.finish().await;
        }
    }
}

#[tokio::test]
async fn non_json_and_oversized_errors_keep_http_status_without_logging_the_body() {
    for (body,expected) in [("<html>PRIVATE_BODY_DO_NOT_LOG</html>".to_string(),"non_json"),("".to_string(),"empty"),("PRIVATE_BODY_DO_NOT_LOG".repeat(5000),"too_large")] {
        let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("body.sqlite3")).unwrap();let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();save(&state,Provider::OpenAi,"model","fixture-key",false).unwrap();
        let reply=Reply{status:502,body,delay:Duration::ZERO,extra_length:0};let fixture=Fixture::start(vec![reply]).await;
        let error=local_response(&state,&conv,Provider::OpenAi,Arc::new(AtomicBool::new(false)),&fixture.base,LocalTurn{instructions:"Read only",browser:None,schema:crate::library::response_schema(),choice:ToolChoice::Auto,state_note:""}).await.unwrap_err();assert!(error.starts_with("OpenAI HTTP 502."));assert!(!error.contains("PRIVATE_BODY_DO_NOT_LOG"));
        let raw:String=state.with_read(|db|db.query_row("SELECT details_json FROM technical_logs WHERE conversation_id=?1 AND category='openai' AND action='chat' AND status!='started' ORDER BY id DESC LIMIT 1",[&conv],|r|r.get(0))).unwrap();let details:Value=serde_json::from_str(&raw).unwrap();assert_eq!(details["provider_error"]["body_status"],expected);assert_eq!(details["http_status"],502);assert!(!raw.contains("PRIVATE_BODY_DO_NOT_LOG"));fixture.finish().await;
    }
}

#[tokio::test]
async fn long_error_messages_are_marked_and_bounded() {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("long.sqlite3")).unwrap();let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();save(&state,Provider::OpenAi,"model","fixture-key",false).unwrap();
    let mut reply=Reply::json(json!({"error":{"message":"x".repeat(12000),"param":"tools"}}));reply.status=400;let fixture=Fixture::start(vec![reply]).await;
    let error=local_response(&state,&conv,Provider::OpenAi,Arc::new(AtomicBool::new(false)),&fixture.base,LocalTurn{instructions:"Read only",browser:None,schema:crate::library::response_schema(),choice:ToolChoice::Auto,state_note:""}).await.unwrap_err();assert!(error.chars().count()<5000);assert!(error.contains("skrócone"));assert!(error.contains("param: tools"));fixture.finish().await;
}
