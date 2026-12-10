use super::*;
use crate::core::{self,Exec,Proposal,StepOutcome};
#[derive(Debug,Clone)] struct Killer;
impl ChildKiller for Killer {
    fn kill(&mut self)->std::io::Result<()> {Ok(())}
    fn clone_killer(&self)->Box<dyn ChildKiller+Send+Sync> {Box::new(self.clone())}
}
#[tokio::test] async fn watched_shared_terminal_runs_once_and_keeps_partial_data_on_timeout_or_cancel() {
    for mode in ["success","timeout","cancelled"] {
        let dir=tempfile::tempdir().unwrap();let state=Arc::new(AppState::open(&dir.path().join("test.db")).unwrap());
        let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();state.append(&conv,"user","Długi proces","success").unwrap();
        let (input,rx)=mpsc::sync_channel(64);let mut screen=ScreenLog::default();screen.open();
        state.ssh_terminal.0.lock().unwrap().insert("watch".into(),Session{id:"watch".into(),conversation:conv.clone(),input,process:Box::new(Killer),authenticated:true,grant:Some(Grant{conversation:conv.clone(),token:"fixture-grant".into()}),capture:None,kind:SessionKind::ssh("fixture"),manual_only:false,screen});
        let cancel=Arc::new(AtomicBool::new(false));let cwd=dir.path().to_string_lossy();
        let proposal=Proposal::RunAndWatch{explanation:"nadzór".into(),command:"long-fixture-command".into(),target:"shared_terminal".into(),working_directory:String::new(),timeout_seconds:if mode=="timeout"{1}else{10}};
        core::apply_proposal(&state,&conv,proposal,true,&Exec{cwd:&cwd,step:0,cancel:&cancel,provider:Some(crate::openrouter::Provider::OpenAi),model:Some("fixture")}).unwrap();
        let action:String=state.with_read(|db|db.query_row("SELECT id FROM tool_runs WHERE conversation_id=?1",[&conv],|r|r.get(0))).unwrap();
        assert!(rx.try_recv().is_err());assert!(state.ssh_terminal.observed_bytes("foreign","fixture-grant").is_none());
        let simulate=async {
            let mut submitted=0;let until=Instant::now()+Duration::from_secs(5);
            while submitted<2 {
                assert!(Instant::now()<until,"missing command {submitted}");
                let Ok(Input::Keys(line))=rx.try_recv() else {tokio::time::sleep(Duration::from_millis(2)).await;continue;};
                let nonce=line.split("'CPT_BEGIN_' '").nth(1).unwrap().split('\'').next().unwrap();
                submitted+=1;
                {let mut sessions=state.ssh_terminal.0.lock().unwrap();let s=sessions.get_mut("watch").unwrap();let bytes=format!("\nCPT_BEGIN_{nonce}\nPROGRESS_{submitted}\n").into_bytes();s.screen.feed(&bytes);assert!(s.capture.as_mut().unwrap().feed(&bytes).is_none());}
                tokio::time::sleep(Duration::from_millis(110)).await;
                assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage",[],|r|r.get::<_,i64>(0))).unwrap(),0);
                if submitted==2 && mode!="success" {if mode=="cancelled"{cancel.store(true,Ordering::SeqCst);}break;}
                let mut sessions=state.ssh_terminal.0.lock().unwrap();let s=sessions.get_mut("watch").unwrap();let bytes=format!("\nCPT_END_{nonce}:0\n").into_bytes();s.screen.feed(&bytes);
                let result=s.capture.as_mut().unwrap().feed(&bytes).unwrap();let capture=s.capture.take().unwrap();capture.done.send(result).unwrap();
            }
            submitted
        };
        let (result,submitted)=tokio::join!(core::execute_card(&state,&action,&cancel),simulate);assert_eq!(submitted,2,"one probe and one process, no polling commands");
        if mode=="success" {assert!(matches!(result.unwrap(),StepOutcome::Continue{..}));assert!(state.ssh_terminal.observed_bytes(&conv,"fixture-grant").unwrap()>0);}
        else {assert!(matches!(result.unwrap(),StepOutcome::Stop));assert!(state.ssh_terminal.grant(&conv).is_none());}
        let (status,stdout):(String,String)=state.with_read(|db|db.query_row("SELECT status,stdout FROM tool_runs WHERE id=?1",[&action],|r|Ok((r.get(0)?,r.get(1)?)))).unwrap();assert_eq!(status,mode);assert!(stdout.contains("PROGRESS_2"),"{mode}: {stdout}");
    }
}
#[test] fn transport_cursor_is_monotonic_across_retention_and_share_boundaries() {
    let mut log=ScreenLog::default();log.feed(&vec![b'x';SCREEN_BYTES+100]);let cursor=log.observed;log.open();log.feed(b"next");assert_eq!(log.observed-cursor,4);log.close();assert!(log.text(100,1000).is_none());assert_eq!(log.observed,cursor+4);
}

#[tokio::test] async fn staged_ssh_plan_checks_grants_again_before_verification() {
    async fn complete(sessions:&TerminalSessions,rx:&mpsc::Receiver<Input>) {
        for _ in 0..2 {
            let until=Instant::now()+Duration::from_secs(5);
            let line=loop {assert!(Instant::now()<until);if let Ok(Input::Keys(line))=rx.try_recv(){break line;}tokio::time::sleep(Duration::from_millis(2)).await;};
            let nonce=line.split("'CPT_BEGIN_' '").nth(1).unwrap().split('\'').next().unwrap();
            let mut slot=sessions.0.lock().unwrap();let session=slot.get_mut("plan").unwrap();let bytes=format!("\nCPT_BEGIN_{nonce}\nOK\nCPT_END_{nonce}:0\n");
            let result=session.capture.as_mut().unwrap().feed(bytes.as_bytes()).unwrap();session.capture.take().unwrap().done.send(result).unwrap();
        }
    }
    for revoke in [true,false] {
        let dir=tempfile::tempdir().unwrap();let state=Arc::new(AppState::open(&dir.path().join("test.db")).unwrap());let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();state.append(&conv,"user","Plan SSH","success").unwrap();crate::stage_plan::enable(&state,&conv,true).unwrap();
        let (input,rx)=mpsc::sync_channel(64);state.ssh_terminal.0.lock().unwrap().insert("plan".into(),Session{id:"plan".into(),conversation:conv.clone(),input,process:Box::new(Killer),authenticated:true,grant:Some(Grant{conversation:conv.clone(),token:"plan-grant".into()}),capture:None,kind:SessionKind::ssh("fixture"),manual_only:false,screen:ScreenLog::default()});
        let cwd=dir.path().to_string_lossy();let flag=Arc::new(AtomicBool::new(false));
        core::apply_proposal(&state,&conv,Proposal::StagePlan{explanation:"Plan SSH".into(),target:"shared_terminal".into(),working_directory:String::new(),stages:vec![crate::stage_plan::Stage{title:"Etap".into(),command:"operation".into(),verify_command:"check".into(),timeout_seconds:10}]},true,&Exec{cwd:&cwd,step:0,cancel:&flag,provider:Some(crate::openrouter::Provider::OpenAi),model:Some("fixture")}).unwrap();
        let pending=||state.with_read(|db|db.query_row("SELECT id FROM tool_runs WHERE conversation_id=?1 AND status='pending_approval'",[&conv],|r|r.get::<_,String>(0))).unwrap();
        let action=pending();let (result,_)=tokio::join!(core::execute_card(&state,&action,&flag),complete(&state.ssh_terminal,&rx));assert!(matches!(result.unwrap(),StepOutcome::Stop));
        let verify=pending();if revoke {state.ssh_terminal.share("plan",None).unwrap();assert!(core::execute_card(&state,&verify,&flag).await.is_err());assert!(rx.try_recv().is_err());}
        else {let (result,_)=tokio::join!(core::execute_card(&state,&verify,&flag),complete(&state.ssh_terminal,&rx));assert!(matches!(result.unwrap(),StepOutcome::Continue{..}));}
        assert_eq!(crate::stage_plan::view(&state,&conv).unwrap()["plans"][0]["status"],if revoke{"stopped"}else{"completed"});
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage",[],|r|r.get::<_,i64>(0))).unwrap(),0);
    }
}
