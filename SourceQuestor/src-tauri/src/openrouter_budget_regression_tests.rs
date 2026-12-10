use super::*;
use crate::test_http::{Fixture,Reply};
fn state()->(AppState,tempfile::TempDir,String){let d=tempfile::tempdir().unwrap();let s=AppState::open(&d.path().join("budget.sqlite3")).unwrap();save(&s,Provider::OpenAi,"gpt-6-luna","sk-fixture",false).unwrap();let mut cfg=crate::autonomy::Settings::default();cfg.working_tokens=65536;cfg.response_tokens=16384;cfg.output_retry_tokens=32768;crate::autonomy::save_settings(&s,cfg).unwrap();let c=s.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();s.append(&c,"user","Edit the existing script using the supplied schema; keep the database read only","success").unwrap();(s,d,c)}
#[tokio::test]
async fn configured_initial_output_and_reasoning_reach_actual_agent_request_and_retry(){
 let(s,_d,c)=state();
 let first=json!({"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":200,"output_tokens":16384,"output_tokens_details":{"reasoning_tokens":16000}}});
 let done=super::tests::native_reply(Provider::OpenAi,json!({"explanation":"Apply the checked change","script":"Write-Output PATCH_READY","working_directory":""}));
 let f=Fixture::start(vec![Reply::json(first),Reply::json(done)]).await;
 let (text,_,meta)=local_response(&s,&c,Provider::OpenAi,Arc::new(AtomicBool::new(false)),&f.base,LocalTurn{instructions:"Use the supplied source and schema. Do not send mail.",browser:None,schema:super::tests::native_schema(),choice:ToolChoice::Required,state_note:"Source and schema verified"}).await.unwrap();
 assert!(meta.is_some());assert!(text.contains("PATCH_READY"));let req=f.requests.lock().unwrap();assert_eq!(req.len(),2);assert_eq!(req[0]["max_output_tokens"],16384);assert_eq!(req[1]["max_output_tokens"],32768);assert_eq!(req[0]["reasoning"]["effort"],"low");drop(req);
 let details:String=s.with_read(|db|db.query_row("SELECT details_json FROM technical_logs WHERE action='chat' AND status='error' ORDER BY id DESC LIMIT 1",[],|r|r.get(0))).unwrap();let details:Value=serde_json::from_str(&details).unwrap();assert_eq!(details["reasoning_tokens"],16000);assert_eq!(details["max_output_tokens"],16384);assert_eq!(crate::context_budget::policy(&s,&c).unwrap().output_reserve,16384);f.finish().await;
}
#[tokio::test]
async fn retry_timeout_after_output_exhaustion_does_not_start_fallback(){
 let(s,_d,c)=state();save(&s,Provider::OpenRouter,"fixture/router","sk-fixture",false).unwrap();save_fallback(&s,true,"openrouter").unwrap();
 let mut slow=Reply::json(json!({"status":"completed","output":[]}));slow.delay=Duration::from_millis(2200);
 let first=Reply::json(json!({"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"}}));let f=Fixture::start(vec![first,slow]).await;
 let error=request_text_at(&s,&c,Provider::OpenAi,Arc::new(AtomicBool::new(false)),&f.base,Input::Chat(None),Duration::from_secs(2)).await.unwrap_err();
 assert!(error.starts_with("[MODEL_OUTPUT_LIMIT]"),"{error}");let router=Fixture::start(vec![]).await;
 assert!(fallback_from_at(&s,&c,None,Arc::new(AtomicBool::new(false)),error,Some(Provider::OpenAi),[&router.base,&router.base]).await.unwrap_err().starts_with("[MODEL_OUTPUT_LIMIT]"));assert_eq!(f.requests.lock().unwrap().len(),2);assert!(router.requests.lock().unwrap().is_empty());f.finish().await;router.finish().await;
}
#[tokio::test]
async fn real_step_deadline_bounds_requests_without_starting_new_ones_after_expiry(){
 let(s,_d,c)=state();let f=Fixture::start(vec![]).await;
 crate::reliability::TURN_DEADLINE.scope(tokio::time::Instant::now()+Duration::from_millis(100),async{
 let error=request_text_at(&s,&c,Provider::OpenAi,Arc::new(AtomicBool::new(false)),&f.base,Input::Chat(None),Duration::from_secs(90)).await.unwrap_err();assert!(error.starts_with("[TASK_TIMEOUT]"));
 }).await;assert!(f.requests.lock().unwrap().is_empty());f.finish().await;
}
#[test]
fn global_answer_limit_is_distinct_from_library_and_conversation_override_is_explicit(){
 let(s,_d,c)=state();let mut cfg=crate::autonomy::settings(&s).unwrap();cfg.library_tokens=8192;crate::autonomy::save_settings(&s,cfg).unwrap();assert_eq!(crate::context_budget::policy(&s,&c).unwrap().output_reserve,16384);
 crate::context_budget::save_policy(&s,&c,65536,12000).unwrap();assert_eq!(crate::context_budget::policy(&s,&c).unwrap().output_reserve,12000);
}

#[tokio::test] async fn expired_step_never_announces_or_calls_another_provider(){
 let(s,_d,c)=state();save_fallback(&s,true,"openrouter").unwrap();let f=Fixture::start(vec![]).await;let before=s.messages(&c).unwrap().as_array().unwrap().len();
 crate::reliability::TURN_DEADLINE.scope(tokio::time::Instant::now()+Duration::from_millis(100),async{let e=fallback_from_at(&s,&c,None,Arc::new(AtomicBool::new(false)),"[MODEL_TIMEOUT] failed".into(),Some(Provider::OpenAi),[&f.base,&f.base]).await.unwrap_err();assert!(e.starts_with("[TASK_TIMEOUT]"));}).await;assert!(f.requests.lock().unwrap().is_empty());assert_eq!(s.messages(&c).unwrap().as_array().unwrap().len(),before);f.finish().await;
}
