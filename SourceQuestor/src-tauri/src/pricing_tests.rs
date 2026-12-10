use super::*;
fn fixture()->(AppState,tempfile::TempDir) {let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("test.db")).unwrap();(state,dir)}
fn metrics(input:u64,output:u64,read:u64,write:u64)->Value {json!({"model":"gpt-6.1-sol","service_tier":"default","usage":{"input_tokens":input,"output_tokens":output,"cache_read_tokens":read,"cache_creation_tokens":write}})}
fn close(a:f64,b:f64){assert!((a-b).abs()<1e-9,"{a} != {b}");}
#[test] fn luna_rates_migrate_additively_without_overwriting_custom_prices() {
    let (state,_dir)=fixture();
    let mut m=metrics(100000,10000,20000,10000);m["model"]=json!("gpt-6-luna");
    close(snapshot(&state,"gpt-6-luna").unwrap().estimate(&m).unwrap().0,0.01345);
    m["service_tier"]=json!("priority");close(snapshot(&state,"gpt-6-luna").unwrap().estimate(&m).unwrap().0,0.0269);
    let mut book=defaults();book.rates.retain(|r|r.model!="gpt-6-luna");
    state.with_db(|db|db.execute("UPDATE settings SET value=?1 WHERE key='openai_pricing_v1'",[serde_json::to_string(&book).unwrap()])).unwrap();
    state.with_db(install_luna).unwrap();let config=config(&state).unwrap();
    let mut book=parse(config["json"].as_str().unwrap()).unwrap();assert_eq!(book.rates.len(),8);
    book.rates.iter_mut().filter(|r|r.model=="gpt-6-luna").for_each(|r|r.input_usd_per_million=7.0);
    save(&state,&serde_json::to_string(&book).unwrap(),config["revision"].as_str().unwrap()).unwrap();
    state.with_db(install_luna).unwrap();
    assert_eq!(snapshot(&state,"gpt-6-luna").unwrap().book.rates[0].input_usd_per_million,7.0);
}
#[test] fn token_categories_are_disjoint_and_cache_writes_are_total_rates() {
    let (state,_dir)=fixture();let snap=snapshot(&state,"gpt-6.1-sol").unwrap();
    // Keep this request below the long-context threshold.
    close(snap.estimate(&metrics(100000,10000,20000,10000)).unwrap().0,0.267);
    close(snap.estimate(&metrics(1000,0,0,1000)).unwrap().0,0.0025);
    close(snap.estimate(&metrics(1000,0,1000,0)).unwrap().0,0.0001);
    close(snap.estimate(&metrics(0,0,0,0)).unwrap().0,0.0);
}
#[test] fn long_context_threshold_is_per_request_and_tiers_are_exact() {
    let (state,_dir)=fixture();let snap=snapshot(&state,"gpt-6.1-sol").unwrap();
    close(snap.estimate(&metrics(272000,0,0,0)).unwrap().0,0.544);
    close(snap.estimate(&metrics(272001,100000,100001,100000)).unwrap().0,2.3080002);
    let short=snap.estimate(&metrics(262144,0,0,0)).unwrap().0;
    assert!(snap.estimate(&metrics(524288,0,0,0)).unwrap().0>short*2.0);
    let mut fast=metrics(1000,100,0,0);fast["service_tier"]=json!("priority");close(snap.estimate(&fast).unwrap().0,0.006);
    fast["service_tier"]=json!("unknown-tier");assert!(snap.estimate(&fast).is_none());
}
#[test] fn missing_cache_uses_explicit_conservative_assumptions_and_malformed_data_is_rejected() {
    let (state,_dir)=fixture();let mut snap=snapshot(&state,"gpt-6.1-sol").unwrap();
    let m=json!({"model":"gpt-6.1-sol","usage":{"input_tokens":1000,"output_tokens":100}});
    let (cost,basis)=snap.estimate(&m).unwrap();close(cost,0.0035);assert_eq!(basis["assumptions"].as_array().unwrap().len(),3);
    snap.book.missing_cache_policy="reject".into();assert!(snap.estimate(&m).is_none());
    for invalid in [json!(-1),json!("10"),json!(1001)] {let mut m=metrics(1000,100,0,0);m["usage"]["cache_read_tokens"]=invalid;assert!(snap.estimate(&m).is_none());}
    let mut m=metrics(1000,100,900,200);assert!(snap.estimate(&m).is_none());m["usage"]["input_tokens"]=Value::Null;assert!(snap.estimate(&m).is_none());
}
#[test] fn configuration_is_validated_and_requests_keep_their_original_rate_snapshot() {
    let (state,_dir)=fixture();let before=config(&state).unwrap();let frozen=snapshot(&state,"gpt-6.1-sol").unwrap();let original=frozen.estimate(&metrics(1000,100,0,0)).unwrap().0;
    let mut book=defaults();book.rates[0].input_usd_per_million=8.0;let after=save(&state,&serde_json::to_string(&book).unwrap(),before["revision"].as_str().unwrap()).unwrap();assert_ne!(before["revision"],after["revision"]);
    close(frozen.estimate(&metrics(1000,100,0,0)).unwrap().0,original);assert!(snapshot(&state,"gpt-6.1-sol").unwrap().estimate(&metrics(1000,100,0,0)).unwrap().0>original);
    assert!(save(&state,&before["json"].as_str().unwrap(),before["revision"].as_str().unwrap()).is_err());
    book.rates[0].input_usd_per_million=-1.0;assert!(book.validate().is_err());book=defaults();book.rates.push(book.rates[0].clone());assert!(book.validate().is_err());
    assert!(parse("{broken").is_err());book=defaults();book.source="https://user:password@example.com".into();assert!(book.validate().is_err());
}
#[test] fn reported_zero_and_unknown_models_are_never_replaced_with_fabricated_costs() {
    let (state,_dir)=fixture();let snap=snapshot(&state,"gpt-6.1-sol").unwrap();let mut m=metrics(1000,100,0,0);m["cost_usd"]=json!(0);snap.apply(&mut m);assert_eq!(m["cost_usd"],0);assert_eq!(m["cost_source"],"reported");
    let mut m=metrics(1000,100,0,0);m["model"]=json!("gpt-6.1-sol-unknown");snap.apply(&mut m);assert!(m.get("cost_usd").is_none());
    assert!(snapshot(&state,"other-model").unwrap().estimate(&metrics(1000,100,0,0)).is_none());
    let mut zero=metrics(0,0,0,0);snap.apply(&mut zero);assert_eq!(zero["cost_source"],"estimated_openai");assert_eq!(zero["cost_usd"],0.0);
}
#[test] fn estimates_are_persisted_once_separately_from_reported_costs_and_count_towards_budget() {
    let (state,_dir)=fixture();let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();let budget=crate::autonomy::Budget::start(&state,&conv).unwrap();
    crate::usage::start(&state,"estimate",Some(&conv),"openai_chat").unwrap();let mut m=metrics(100000,100000,0,0);snapshot(&state,"gpt-6.1-sol").unwrap().apply(&mut m);
    crate::usage::finish(&state,"estimate","success",Some(&m)).unwrap();crate::usage::finish(&state,"estimate","error",None).unwrap();
    let totals=crate::usage::summary(&state,Some(&conv)).unwrap();assert_eq!(totals["estimated_cost_requests"],1);assert_eq!(totals["reported_cost_requests"],0);close(totals["cost_usd"].as_f64().unwrap(),1.2);
    let mut settings=crate::autonomy::Settings::default();settings.max_cost_usd=1.0;assert!(matches!(budget.check(&state,&conv,&settings).unwrap(),Some(crate::autonomy::Stop::Cost(_))));
    assert!(budget.has_estimates(&state,&conv).unwrap());
    let basis:String=state.with_read(|db|db.query_row("SELECT cost_basis FROM api_usage WHERE request_id='estimate'",[],|r|r.get(0))).unwrap();assert!(basis.contains("revision"));
}
fn record(state:&AppState,name:&str,purpose:&str,provider:Option<&str>,cost:Option<f64>,model:&str) {
    state.with_db(|db|db.execute("INSERT INTO api_usage(request_id,purpose,provider,started_at,finished_at,status,model,input_tokens,output_tokens,cache_read_tokens,cache_creation_tokens,cost_usd) VALUES(?1,?2,?3,?4,?4,'success',?5,1000,100,0,0,?6)",params![name,purpose,provider,crate::store::now(),model,cost])).unwrap();
}
#[test] fn historical_backfill_is_scoped_reviewable_and_preserves_all_reported_costs() {
    let (state,_dir)=fixture();record(&state,"old","openai_chat",None,None,"gpt-6.1-sol");record(&state,"custom","custom_purpose",Some("openai"),None,"gpt-6.1-sol");record(&state,"router","openai_chat",Some("openrouter"),None,"gpt-6.1-sol");record(&state,"paid","openai_chat",Some("openai"),Some(0.0),"gpt-6.1-sol");record(&state,"unknown","openai_chat",None,None,"unknown");
    let p=preview(&state).unwrap();assert_eq!(p["eligible"],2);assert_eq!(p["unpriced"],1);
    record(&state,"later","openai_chat",None,None,"gpt-6.1-sol");let ids=serde_json::from_value(p["request_ids"].clone()).unwrap();let result=backfill(&state,ids,p["revision"].as_str().unwrap()).unwrap();assert_eq!(result["updated"],2);
    assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage WHERE cost_usd IS NULL AND request_id IN ('router','later','unknown')",[],|r|r.get::<_,i64>(0))).unwrap(),3);
    close(state.with_read(|db|db.query_row("SELECT cost_usd FROM api_usage WHERE request_id='paid'",[],|r|r.get::<_,f64>(0))).unwrap(),0.0);
    let totals=crate::usage::summary(&state,None).unwrap();assert_eq!(totals["estimated_cost_requests"],2);assert_eq!(totals["reported_cost_requests"],1);
    let mut book=defaults();book.enabled=false;save(&state,&serde_json::to_string(&book).unwrap(),p["revision"].as_str().unwrap()).unwrap();assert!(backfill(&state,vec!["later".into()],p["revision"].as_str().unwrap()).is_err());
}
#[test] fn migration_adds_columns_without_pricing_old_requests_or_overwriting_a_custom_book() {
    let (state,dir)=fixture();record(&state,"old","openai_chat",None,None,"gpt-6.1-sol");record(&state,"reported","ask",None,Some(3.5),"m");
    state.with_db(|db|db.execute_batch("ALTER TABLE api_usage DROP COLUMN provider; ALTER TABLE api_usage DROP COLUMN service_tier; ALTER TABLE api_usage DROP COLUMN cost_source; ALTER TABLE api_usage DROP COLUMN cost_basis; PRAGMA user_version=22;")).unwrap();drop(state);
    let state=AppState::open(&dir.path().join("test.db")).unwrap();assert_eq!(state.with_read(crate::migrations::version).unwrap(),crate::migrations::CURRENT);
    assert!(state.with_read(|db|db.query_row("SELECT cost_usd FROM api_usage WHERE request_id='old'",[],|r|r.get::<_,Option<f64>>(0))).unwrap().is_none());
    assert_eq!(state.with_read(|db|db.query_row("SELECT cost_source FROM api_usage WHERE request_id='reported'",[],|r|r.get::<_,String>(0))).unwrap(),"reported");
    let before=config(&state).unwrap();let mut book=defaults();book.enabled=false;save(&state,&serde_json::to_string(&book).unwrap(),before["revision"].as_str().unwrap()).unwrap();state.with_db(install).unwrap();assert!(!parse(config(&state).unwrap()["json"].as_str().unwrap()).unwrap().enabled);
}

#[tokio::test] async fn real_request_path_records_estimates_on_success_and_provider_contract_errors() {
    use crate::openrouter::{self,Provider,LocalTurn,ToolChoice};
    use crate::test_http::{Fixture,Reply};use std::sync::{Arc,atomic::AtomicBool};
    let (state,_dir)=fixture();openrouter::save(&state,Provider::OpenAi,"gpt-6.1-sol","fixture-token",false).unwrap();
    let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();state.append(&conv,"user","Odpowiedz","success").unwrap();
    let good=json!({"status":"completed","model":"gpt-6.1-sol","service_tier":"default","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"OK"}]}],"usage":{"input_tokens":1000,"output_tokens":100,"total_tokens":1100,"input_tokens_details":{"cached_tokens":200,"cache_write_tokens":100}}});
    let mut failed=good.clone();failed["status"]=json!("failed");
    let server=Fixture::start(vec![Reply::json(good),Reply::json(failed)]).await;
    let schema=json!({"type":"object","properties":{"proposal":{"anyOf":[crate::core::tagged_schema("final",json!({"text":{"type":"string"}}),&["text"])]}},"required":["proposal"],"additionalProperties":false});
    for success in [true,false] {
        let result=openrouter::local_response(&state,&conv,Provider::OpenAi,Arc::new(AtomicBool::new(false)),&server.base,LocalTurn{instructions:"test",browser:None,schema:schema.clone(),choice:ToolChoice::Auto,state_note:""}).await;
        assert_eq!(result.is_ok(),success);
    }
    let totals=crate::usage::summary(&state,Some(&conv)).unwrap();assert_eq!(totals["estimated_cost_requests"],2);close(totals["cost_usd"].as_f64().unwrap(),0.00534);
    assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage WHERE provider='openai' AND cost_source='estimated_openai' AND status='error'",[],|r|r.get::<_,i64>(0))).unwrap(),1);
    let rows=crate::usage::dashboard(&state,7).unwrap();assert_eq!(rows["rows"][0]["provider"],"openai");assert_eq!(rows["rows"][0]["costEstimated"],2);assert_eq!(rows["rows"][0]["costReported"],0);server.finish().await;
}

#[test] fn a_historical_backfill_does_not_consume_the_budget_of_a_new_stage_plan() {
    use crate::stage_plan::{self,Draft,Stage};use crate::core::{self,Exec,Proposal};use std::sync::atomic::AtomicBool;
    let (state,dir)=fixture();let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();state.append(&conv,"user","Plan","success").unwrap();stage_plan::enable(&state,&conv,true).unwrap();
    record(&state,"old","openai_chat",None,None,"gpt-6.1-sol");state.with_db(|db|db.execute("UPDATE api_usage SET conversation_id=?1,started_at='2026-01-01T00:00:00Z',input_tokens=1000000,output_tokens=1000000 WHERE request_id='old'",[&conv])).unwrap();
    let d=Draft{explanation:"test".into(),target:"local".into(),working_directory:String::new(),stages:vec![Stage{title:"test".into(),command:"echo OK".into(),verify_command:"echo VERIFIED".into(),timeout_seconds:20}]};
    core::apply_proposal(&state,&conv,Proposal::StagePlan{explanation:d.explanation,target:d.target,working_directory:d.working_directory,stages:d.stages},true,&Exec{cwd:&dir.path().to_string_lossy(),step:0,cancel:&AtomicBool::new(false),provider:None,model:None}).unwrap();
    let p=preview(&state).unwrap();backfill(&state,vec!["old".into()],p["revision"].as_str().unwrap()).unwrap();let card:String=state.with_read(|db|db.query_row("SELECT id FROM tool_runs WHERE conversation_id=?1 AND status='pending_approval'",[conv],|r|r.get(0))).unwrap();assert!(stage_plan::check(&state,&card).unwrap().is_some());
}
#[test] fn provider_tracking_keeps_proxy_on_the_existing_dashboard_provider() {
    use std::sync::{Arc,atomic::AtomicBool};
    let (state,_dir)=fixture();let mut request=crate::reliability::Attempt::start(&state,None,crate::reliability::AttemptSpec{provider:"proxy",action:"request",model:Some("m"),request_id:"proxy-request".into(),purpose:"custom-purpose"},Arc::new(AtomicBool::new(false))).unwrap();
    request.finish(None,Some(&json!({"model":"m","cost_usd":0.1,"usage":{"input_tokens":1,"output_tokens":1,"total_tokens":2}})),json!({})).unwrap();
    let dashboard=crate::usage::dashboard(&state,7).unwrap();assert_eq!(dashboard["rows"][0]["provider"],"claude");assert_eq!(dashboard["rows"][0]["costReported"],1);assert_eq!(dashboard["rows"][0]["costEstimated"],0);
}
