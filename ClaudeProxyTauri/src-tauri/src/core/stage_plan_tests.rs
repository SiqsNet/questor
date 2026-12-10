use super::*;
use crate::stage_plan::{self,Draft,Stage};
use std::sync::atomic::AtomicUsize;
fn fixture()->(Arc<AppState>,String,tempfile::TempDir) {
    let dir=tempfile::tempdir().unwrap();let state=Arc::new(AppState::open(&dir.path().join("test.db")).unwrap());let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();state.append(&conv,"user","Zrób plan","success").unwrap();stage_plan::enable(&state,&conv,true).unwrap();(state,conv,dir)
}
fn write(marker:&str)->String {if cfg!(windows){format!("Add-Content -LiteralPath '{marker}' -Value 'once'")}else{format!("printf 'once\\n' >> '{marker}'")}}
fn verify(marker:&str)->String {if cfg!(windows){format!("if (!(Test-Path -LiteralPath '{marker}')) {{exit 7}}; Write-Output 'VERIFIED'")}else{format!("test -f '{marker}' && printf 'VERIFIED\\n'")}}
fn draft(marker:&str,n:usize)->Draft {Draft{explanation:"Plan testowy".into(),target:"local".into(),working_directory:String::new(),stages:(0..n).map(|i|Stage{title:format!("Etap {i}"),command:write(marker),verify_command:verify(marker),timeout_seconds:20}).collect()}}
fn create(state:&AppState,conv:&str,dir:&std::path::Path,d:Draft)->Result<(),String> {
    let cwd=dir.to_string_lossy();apply_proposal(state,conv,Proposal::StagePlan{explanation:d.explanation,target:d.target,working_directory:d.working_directory,stages:d.stages},true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:Some(crate::openrouter::Provider::OpenAi),model:Some("fixture")})
}
fn pending(state:&AppState,conv:&str)->String {state.with_read(|db|db.query_row("SELECT id FROM tool_runs WHERE conversation_id=?1 AND status='pending_approval' ORDER BY rowid LIMIT 1",[conv],|r|r.get(0))).unwrap()}
fn status(state:&AppState,conv:&str)->String {stage_plan::view(state,conv).unwrap()["plans"][0]["status"].as_str().unwrap().into()}
#[test] fn schema_is_opt_in_strict_and_requires_a_bounded_verification_per_stage() {
    let (state,conv,dir)=fixture();stage_plan::enable(&state,&conv,false).unwrap();let mut s=schema(true,false,false);stage_plan::add_schema(&state,&conv,&mut s,true,false).unwrap();assert!(!s.to_string().contains("stage_plan"));
    assert!(create(&state,&conv,dir.path(),draft("probe",1)).is_err());stage_plan::enable(&state,&conv,true).unwrap();stage_plan::add_schema(&state,&conv,&mut s,true,false).unwrap();
    let registry=crate::tool_registry::ToolRegistry::from_schema(&s).unwrap();let d=draft("probe",1);let args=serde_json::to_string(&d).unwrap();let value=registry.normalize_call("cpt_stage_plan",&args).unwrap();assert!(decode_proposal(value).is_ok());
    let mut bad=d.clone();bad.stages[0].verify_command="rm -rf ~/test".into();assert!(bad.validate().is_err());bad=d.clone();bad.stages.clear();assert!(bad.validate().is_err());bad=d;bad.stages[0].timeout_seconds=0;assert!(bad.validate().is_err());
}
#[tokio::test] async fn stages_and_verifications_advance_without_model_calls_and_only_after_approval() {
    let (state,conv,dir)=fixture();let marker=dir.path().join("marker");create(&state,&conv,dir.path(),draft(&marker.to_string_lossy(),2)).unwrap();assert!(!marker.exists());
    let cancel=Arc::new(AtomicBool::new(false));
    for n in 0..4 {let card=pending(&state,&conv);let result=execute_card(&state,&card,&cancel).await.unwrap();assert_eq!(matches!(result,StepOutcome::Continue{..}),n==3);if n==0{assert!(execute_card(&state,&card,&cancel).await.is_err());assert_eq!(status(&state,&conv),"active");}}
    assert_eq!(status(&state,&conv),"completed");assert_eq!(std::fs::read_to_string(marker).unwrap().lines().count(),2);
    assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage",[],|r|r.get::<_,i64>(0))).unwrap(),0);
    let view=stage_plan::view(&state,&conv).unwrap();assert_eq!(view["plans"][0]["actions"].as_array().unwrap().len(),4);
    for provider in [crate::openrouter::Provider::OpenAi,crate::openrouter::Provider::OpenRouter] {let history=crate::context_budget::native_messages(&state,&conv,provider,None,0).unwrap();crate::context_budget::validate_native_sequence(&history,provider).unwrap();}
}
#[tokio::test] async fn failed_command_or_verification_never_starts_the_next_stage() {
    for verify_fails in [true,false] {
        let (state,conv,dir)=fixture();let marker=dir.path().join("marker");let mut d=draft(&marker.to_string_lossy(),2);
        if verify_fails {d.stages[0].verify_command="exit 7".into();}else{d.stages[0].command="exit 7".into();}
        create(&state,&conv,dir.path(),d).unwrap();let flag=Arc::new(AtomicBool::new(false));execute_card(&state,&pending(&state,&conv),&flag).await.unwrap();
        if verify_fails {execute_card(&state,&pending(&state,&conv),&flag).await.unwrap();assert_eq!(std::fs::read_to_string(marker).unwrap().lines().count(),1);}else{assert!(!marker.exists());}
        assert_eq!(status(&state,&conv),"failed");assert!(!stage_plan::pending(&state,&conv).unwrap());
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM tool_runs",[],|r|r.get::<_,i64>(0))).unwrap(),if verify_fails{2}else{1});
    }
}
#[tokio::test] async fn restart_between_side_effect_and_checkpoint_does_not_repeat_the_operation() {
    let (state,conv,dir)=fixture();let marker=dir.path().join("marker");create(&state,&conv,dir.path(),draft(&marker.to_string_lossy(),2)).unwrap();let card=pending(&state,&conv);
    execute_card_inner(&state,&card,&Arc::new(AtomicBool::new(false))).await.unwrap(); // crash before coordinator can create verification
    drop(state);let state=Arc::new(AppState::open(&dir.path().join("test.db")).unwrap());assert_eq!(status(&state,&conv),"unknown");
    assert!(execute_card(&state,&card,&Arc::new(AtomicBool::new(false))).await.is_err());assert!(!stage_plan::pending(&state,&conv).unwrap());assert_eq!(std::fs::read_to_string(marker).unwrap().lines().count(),1);
    assert!(create(&state,&conv,dir.path(),draft("probe",1)).is_err(),"restart must not permit automatic retry in the same user turn");
}
#[tokio::test] async fn changed_direction_or_card_or_budget_invalidates_the_remaining_plan() {
    for mode in ["user","folder","limit","steps","time"] {
        let (state,conv,dir)=fixture();let marker=dir.path().join("marker");create(&state,&conv,dir.path(),draft(&marker.to_string_lossy(),1)).unwrap();let card=pending(&state,&conv);
        match mode {
            "user"=>{state.append(&conv,"user","Zmień kierunek","success").unwrap();},
            "folder"=>{state.with_db(|db|db.execute("UPDATE tool_runs SET working_directory='changed' WHERE id=?1",[&card])).unwrap();},
            "limit"=>{state.with_db(|db|db.execute("UPDATE process_watches SET timeout_seconds=1 WHERE tool_run_id=?1",[&card])).unwrap();},
            "steps"=>{state.with_db(|db|db.execute("UPDATE stage_plans SET max_steps=0",[])).unwrap();},
            _=>{state.with_db(|db|db.execute("UPDATE stage_plans SET started_at=datetime('now','-1 day')",[])).unwrap();}
        }
        assert!(execute_card(&state,&card,&Arc::new(AtomicBool::new(false))).await.is_err(),"{mode}");assert!(!marker.exists());assert_eq!(status(&state,&conv),"stopped");assert!(!stage_plan::pending(&state,&conv).unwrap());
    }
}
#[test] fn reject_disable_and_cancel_stop_pending_plans_without_execution() {
    for mode in ["reject","disable","cancel"] {
        let (state,conv,dir)=fixture();let marker=dir.path().join("marker");create(&state,&conv,dir.path(),draft(&marker.to_string_lossy(),1)).unwrap();let card=pending(&state,&conv);
        match mode {"reject"=>reject(&state,&card).unwrap(),"disable"=>stage_plan::enable(&state,&conv,false).unwrap(),_=>cancel(&state,&conv).unwrap()}
        assert!(!marker.exists());assert_eq!(status(&state,&conv),"stopped");assert!(!stage_plan::pending(&state,&conv).unwrap());
    }
}
#[tokio::test] async fn autonomy_finishes_a_plan_with_only_one_final_model_step() {
    let (state,conv,dir)=fixture();let marker=dir.path().join("marker");create(&state,&conv,dir.path(),draft(&marker.to_string_lossy(),2)).unwrap();let count=Arc::new(AtomicUsize::new(0));let observed=count.clone();
    let budget=crate::autonomy::Budget::start(&state,&conv).unwrap();let result=crate::autonomy::drive_with(state.clone(),&conv,Arc::new(AtomicBool::new(false)),budget,move |_|{observed.fetch_add(1,Ordering::SeqCst);async{Ok(())}}).await.unwrap();
    assert_eq!(result.steps,4);assert_eq!(count.load(Ordering::SeqCst),1);assert_eq!(status(&state,&conv),"completed");
}
#[test] fn plan_payload_is_encrypted_and_public_snapshot_is_redacted() {
    let (state,conv,dir)=fixture();let secret="synthetic-plan-password-87654321";let mut d=draft("probe",1);d.stages[0].command=format!("$password='{secret}'; Write-Output 'ok'");create(&state,&conv,dir.path(),d).unwrap();
    let (payload,public):(Vec<u8>,String)=state.with_read(|db|db.query_row("SELECT payload,public_json FROM stage_plans",[],|r|Ok((r.get(0)?,r.get(1)?)))).unwrap();
    assert!(!String::from_utf8_lossy(&payload).contains(secret));assert!(!public.contains(secret));assert!(crate::secrets::unprotect(&payload).unwrap().contains(secret));assert!(!stage_plan::view(&state,&conv).unwrap().to_string().contains(secret));
}
#[tokio::test] async fn stopping_a_running_stage_never_creates_verification_or_repeats_changes() {
    let (state,conv,dir)=fixture();let marker=dir.path().join("marker");let mut d=draft(&marker.to_string_lossy(),2);
    d.stages[0].command.push_str(if cfg!(windows){"; Start-Sleep -Seconds 20"}else{"; sleep 20"});
    create(&state,&conv,dir.path(),d).unwrap();let card=pending(&state,&conv);let (mut guard,flag)=enter(state.clone(),&conv).unwrap();
    let stop=async{let until=std::time::Instant::now()+std::time::Duration::from_secs(12);while !marker.exists(){assert!(std::time::Instant::now()<until);tokio::time::sleep(std::time::Duration::from_millis(20)).await;}cancel(&state,&conv).unwrap();};
    let (result,_)=tokio::join!(execute_card(&state,&card,&flag),stop);assert!(matches!(result.unwrap(),StepOutcome::Stop));guard.finish(&Ok(())).unwrap();
    assert_eq!(status(&state,&conv),"stopped");assert!(!stage_plan::pending(&state,&conv).unwrap());assert_eq!(std::fs::read_to_string(marker).unwrap().lines().count(),1);
    assert!(create(&state,&conv,dir.path(),draft("probe",1)).is_err());
}
#[test] fn migration_22_keeps_existing_watches_and_adds_empty_plans() {
    let (state,conv,dir)=fixture();state.with_db(|db|db.execute_batch("DROP TABLE stage_plan_actions; DROP TABLE stage_plans; PRAGMA user_version=21;")).unwrap();drop(state);
    let state=AppState::open(&dir.path().join("test.db")).unwrap();assert_eq!(state.with_read(crate::migrations::version).unwrap(),crate::migrations::CURRENT);assert_eq!(stage_plan::view(&state,&conv).unwrap()["plans"],json!([]));
    assert!(state.with_read(|db|db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='process_watches')",[],|r|r.get::<_,bool>(0))).unwrap());
}
