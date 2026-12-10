use super::*;
use crate::core::{self,Exec,Proposal,StepOutcome};
use std::sync::atomic::AtomicUsize;

fn output(status:&str)->RunOutput {RunOutput{stdout:"częściowy wynik".into(),stderr:String::new(),exit_code:None,status:status.into(),duration_ms:0}}
async fn cooperative(stop:Arc<AtomicBool>,ticks:Arc<AtomicUsize>,finish:usize)->Result<RunOutput,String> {
    for _ in 0..finish {if stop.load(Ordering::SeqCst){return Ok(output("cancelled"));}ticks.fetch_add(1,Ordering::SeqCst);tokio::time::sleep(Duration::from_millis(3)).await;}
    Ok(output("success"))
}
#[tokio::test] async fn progress_is_observed_without_restarting_the_operation() {
    let stop=Arc::new(AtomicBool::new(false));let ticks=Arc::new(AtomicUsize::new(0));let mut observations=0;
    let result=supervise(cooperative(stop.clone(),ticks.clone(),30),Arc::new(AtomicBool::new(false)),stop,Duration::from_secs(2),Duration::from_millis(3),|_|{observations+=1;Ok(())}).await.unwrap();
    assert_eq!(result.status,"success");assert_eq!(ticks.load(Ordering::SeqCst),30);assert!(observations>5);
}
#[tokio::test] async fn deadline_and_user_cancel_preserve_partial_output_and_do_not_retry() {
    for deadline in [true,false] {
        let parent=Arc::new(AtomicBool::new(!deadline));let stop=Arc::new(AtomicBool::new(false));let ticks=Arc::new(AtomicUsize::new(0));
        let result=supervise(cooperative(stop.clone(),ticks,1000),parent.clone(),stop,if deadline{Duration::from_millis(15)}else{Duration::from_secs(2)},Duration::from_millis(2),|_|Ok(())).await.unwrap();
        assert_eq!(result.status,if deadline{"timeout"}else{"cancelled"});assert_eq!(result.stdout,"częściowy wynik");assert_eq!(parent.load(Ordering::SeqCst),!deadline);
    }
}
#[tokio::test] async fn observer_failure_stops_the_process_but_keeps_captured_output() {
    let stop=Arc::new(AtomicBool::new(false));
    let result=supervise(cooperative(stop.clone(),Arc::new(AtomicUsize::new(0)),100),Arc::new(AtomicBool::new(false)),stop,Duration::from_secs(2),Duration::from_millis(2),|_|Err("grant revoked".into())).await.unwrap();
    assert_eq!(result.status,"error");assert!(result.stderr.contains("grant revoked"));assert_eq!(result.stdout,"częściowy wynik");
}
#[cfg(unix)]
#[tokio::test] async fn progress_counts_raw_bytes_past_the_preview_cap_and_without_newlines() {
    let progress=Progress::default();let cancel=Arc::new(AtomicBool::new(false));
    let out=crate::runner::run_watched("head -c 100000 /dev/zero | tr '\\0' 'a'; printf 'x' >&2","/tmp","auto",20,cancel,Some(Arc::new(|_,_|{})),progress.counter()).await.unwrap();
    assert_eq!(out.status,"success");assert_eq!(progress.bytes(),100001);
}
fn fixture()->(Arc<AppState>,String,tempfile::TempDir) {
    let dir=tempfile::tempdir().unwrap();let state=Arc::new(AppState::open(&dir.path().join("test.db")).unwrap());
    let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();state.append(&conv,"user","Wykonaj zadanie","success").unwrap();(state,conv,dir)
}
fn stage(state:&AppState,conv:&str,dir:&std::path::Path,command:&str,seconds:u64)->Result<String,String> {
    let cwd=dir.to_string_lossy();core::apply_proposal(state,conv,Proposal::RunAndWatch{explanation:"test".into(),command:command.into(),target:"local".into(),working_directory:String::new(),timeout_seconds:seconds},true,&Exec{cwd:&cwd,step:0,cancel:&AtomicBool::new(false),provider:Some(crate::openrouter::Provider::OpenAi),model:Some("fixture")})?;
    state.with_read(|db|db.query_row("SELECT id FROM tool_runs WHERE conversation_id=?1 ORDER BY rowid DESC LIMIT 1",[conv],|r|r.get(0)))
}
fn script(success:bool)->String {
    if cfg!(windows) {format!("Write-Output 'PROGRESS'; Start-Sleep -Milliseconds 150; Write-Output 'FINISHED'; exit {}",if success{0}else{7})}
    else {format!("printf 'PROGRESS\\n'; sleep 0.15; printf 'FINISHED\\n'; exit {}",if success{0}else{7})}
}
#[tokio::test] async fn approved_card_runs_once_and_keeps_native_history_and_result_access() {
    for success in [true,false] {
        let (state,conv,dir)=fixture();let action=stage(&state,&conv,dir.path(),&script(success),20).unwrap();
        let spec=load(&state,&action).unwrap().unwrap();assert_eq!(spec.timeout_seconds,20);
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM task_events WHERE kind='process.watch'",[],|r|r.get::<_,i64>(0))).unwrap(),0,"staging never executes");
        state.with_db(|db|db.execute("UPDATE tool_runs SET call_id='call_watch',call_group='group_watch' WHERE id=?1",[&action])).unwrap();
        let pending=crate::context_budget::native_messages(&state,&conv,crate::openrouter::Provider::OpenAi,None,0).unwrap();
        assert!(pending.iter().any(|m|m["name"]=="cpt_run_and_watch"));
        let cancel=Arc::new(AtomicBool::new(false));let outcome=core::execute_card(&state,&action,&cancel).await.unwrap();assert!(matches!(outcome,StepOutcome::Continue{..}));
        assert!(core::execute_card(&state,&action,&cancel).await.is_err());
        let (status,stdout):(String,String)=state.with_read(|db|db.query_row("SELECT status,stdout FROM tool_runs WHERE id=?1",[&action],|r|Ok((r.get(0)?,r.get(1)?)))).unwrap();
        assert_eq!(status,if success{"success"}else{"error"});assert!(stdout.contains("FINISHED"));
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage",[],|r|r.get::<_,i64>(0))).unwrap(),0,"watch never calls a model");
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM task_events WHERE kind='process.watch'",[],|r|r.get::<_,i64>(0))).unwrap(),2);
        let page=crate::results::read(&state,&conv,&crate::results::reference(&action),"stdout",0,1000).unwrap();assert!(page["content"].as_str().unwrap().contains("FINISHED"));
        for provider in [crate::openrouter::Provider::OpenAi,crate::openrouter::Provider::OpenRouter] {
            let history=crate::context_budget::native_messages(&state,&conv,provider,None,0).unwrap();crate::context_budget::validate_native_sequence(&history,provider).unwrap();
            assert!(serde_json::to_string(&history).unwrap().contains("cpt_run_and_watch"));
        }
    }
}
#[tokio::test] async fn task_budget_cuts_a_watched_process_short_without_cancelling_the_parent() {
    let (state,conv,dir)=fixture();let command=if cfg!(windows){"Write-Output 'BEFORE'; Start-Sleep -Seconds 20"}else{"printf 'BEFORE\\n'; sleep 20"};
    let action=stage(&state,&conv,dir.path(),command,60).unwrap();let cancel=Arc::new(AtomicBool::new(false));let started=Instant::now();
    let result=TASK_TIME_LEFT.scope(Duration::from_secs(2),core::execute_card(&state,&action,&cancel)).await.unwrap();
    assert!(matches!(result,StepOutcome::Stop));assert!(!cancel.load(Ordering::SeqCst));assert!(started.elapsed()<Duration::from_secs(15));
    let (status,stdout):(String,String)=state.with_read(|db|db.query_row("SELECT status,stdout FROM tool_runs WHERE id=?1",[action],|r|Ok((r.get(0)?,r.get(1)?)))).unwrap();assert_eq!(status,"timeout");assert!(stdout.contains("BEFORE"));
}
#[test] fn spec_and_staging_validate_target_limits_and_existing_approval_policy() {
    for (target,seconds) in [("bad",1),("local",0),("shared_terminal",7201)] {assert!(Spec{target:target.into(),timeout_seconds:seconds}.validate().is_err());}
    let (state,conv,dir)=fixture();let action=stage(&state,&conv,dir.path(),"cat ~/.ssh/id_ed25519",600).unwrap();
    let card=crate::autonomy::pending_card(&state,&conv).unwrap().unwrap();
    assert_eq!(card.0,action);assert!(matches!(crate::autonomy::decide_with_state(&state,&conv,&crate::autonomy::Settings::default(),&card.1),crate::autonomy::Decision::Human(_)));
    assert!(crate::auto_approve::next_card(&state,&conv).unwrap().is_none());
}
#[test] fn migration_21_preserves_existing_cards_and_cascades_watch_metadata() {
    let (state,conv,dir)=fixture();let action=stage(&state,&conv,dir.path(),&script(true),600).unwrap();
    state.with_db(|db|db.execute_batch("DROP TABLE process_watches; PRAGMA user_version=20;")).unwrap();
    drop(state);
    let state=AppState::open(&dir.path().join("test.db")).unwrap();
    assert_eq!(state.with_read(crate::migrations::version).unwrap(),crate::migrations::CURRENT);assert!(load(&state,&action).unwrap().is_none());
    state.with_db(|db|save(db,&action,&Spec{target:"local".into(),timeout_seconds:600})).unwrap();
    state.with_db(|db|db.execute("DELETE FROM tool_runs WHERE id=?1",[action])).unwrap();
    assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM process_watches",[],|r|r.get::<_,i64>(0))).unwrap(),0);
}
