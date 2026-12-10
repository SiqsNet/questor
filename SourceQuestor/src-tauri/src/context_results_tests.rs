use super::*;

#[test] fn optional_library_cannot_displace_live_results_and_retry_uses_the_task_topic() {
    let (state,conv,_dir)=fixture();
    state.append(&conv,"user","Sprawdź crontab i skrypty subskrypcji","success").unwrap();
    state.append(&conv,"user","ponow operacje","success").unwrap();
    add(&state,&conv,91,"cat scripts",&"s".repeat(10710));
    add(&state,&conv,92,r#"{"kind":"read_result","result_id":"Rr91","field":"stdout","offset":0,"max_chars":4000}"#,&"p".repeat(4481));
    state.with_db(|db|db.execute("UPDATE tool_runs SET kind='diagnostics' WHERE id='r92'",[])).unwrap();
    assert!(crate::knowledge::topic_query(&state,&conv,"ponow operacje").unwrap().contains("crontab"));
    let tight=assemble(&state,&conv,None,24921).unwrap();assert!(tight.transcript.contains("partial_read_required"));assert!(tight.estimated_tokens<=tight.input_budget);
    let (limit,plan)=library_allowance(&state,&conv,14000).unwrap();
    assert!(limit<=4096);assert!(plan["mandatory_tokens"].as_u64().unwrap()>1000);
    let library=bounded_text(&"ą dokument ".repeat(24000),limit);
    assert!(estimate_tokens(&library)<=limit);
    let a=assemble(&state,&conv,None,14000+estimate_tokens(&library)).unwrap();
    assert!(a.transcript.contains("ponow operacje"));assert!(a.transcript.contains("Rr92"));
    assert_eq!(state.with_read(|db|db.query_row("SELECT length(stdout) FROM tool_runs WHERE id='r91'",[],|r|r.get::<_,i64>(0))).unwrap(),10710);
}

#[test] fn library_percentage_zero_and_actual_explicit_read_extension_are_respected() {
    let (state,conv,_dir)=fixture();
    let mut settings=crate::autonomy::Settings::default();settings.library_percent=1;
    state.with_db(|db|db.execute("INSERT INTO settings(key,value) VALUES('autonomy',?1)",[serde_json::to_string(&settings).unwrap()])).unwrap();
    let (cap,_)=library_allowance(&state,&conv,2000).unwrap();assert_eq!(cap,266);
    settings.library_percent=0;
    state.with_db(|db|db.execute("UPDATE settings SET value=?1 WHERE key='autonomy'",[serde_json::to_string(&settings).unwrap()])).unwrap();
    assert_eq!(library_allowance(&state,&conv,2000).unwrap().0,0);
    assert_eq!(policy(&state,&conv).unwrap().working_tokens,32768);
    add(&state,&conv,93,r#"{"kind":"read_reference","id":"doc","offset":0}"#,"loaded");
    state.with_db(|db|db.execute("UPDATE tool_runs SET kind='diagnostics' WHERE id='r93'",[])).unwrap();
    assert_eq!(policy(&state,&conv).unwrap().working_tokens,49152);
    state.append(&conv,"user","Nowe zadanie","success").unwrap();
    assert_eq!(policy(&state,&conv).unwrap().working_tokens,32768);
}

#[test] fn bounded_library_text_counts_utf8_and_never_exceeds_its_limit() {
    for n in [0,32,64,128,4096] {let s=bounded_text(&"żółć 🦀\n".repeat(10000),n);assert!(s.is_empty() || estimate_tokens(&s)<=n);}
}

fn fixture()->(AppState,String,tempfile::TempDir) {
    let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("state.db")).unwrap();
    let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();state.append(&conv,"user","Zaktualizuj usługę, zachowaj backup","success").unwrap();(state,conv,dir)
}
fn add(state:&AppState,conv:&str,n:usize,script:&str,stdout:&str) {
    let m=state.append(conv,"assistant",&format!("krok {n}"),"success").unwrap();
    state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,stdout,kind,call_id,call_group) VALUES(?1,?2,?3,'krok',?4,'','success',?5,'now',?6,'ssh',?7,?8)",params![format!("r{n}"),m,conv,script,n as i64,stdout,format!("call{n}"),format!("group{n}")])).unwrap();
}

#[test] fn large_latest_result_fits_working_budget_and_full_output_is_still_readable() {
    let (state,conv,_dir)=fixture();let raw="HEAD\n".to_string()+&"x".repeat(24000)+"\nERROR: relevant\nTAIL";
    for n in 0..20 {add(&state,&conv,n,"docker logs service",&raw);}
    let a=assemble(&state,&conv,None,5000).unwrap();assert!(a.estimated_tokens<=a.input_budget);
    assert!(a.transcript.contains("Rr19")&&a.transcript.contains("ERROR: relevant")&&a.transcript.contains("TAIL"));
    assert!(a.transcript.contains(&"x".repeat(2000)));
    let saved:String=state.with_read(|db|db.query_row("SELECT stdout FROM tool_runs WHERE id='r19'",[],|r|r.get(0))).unwrap();assert_eq!(saved,raw);
    let page=crate::results::read(&state,&conv,"Rr19","stdout",0,4000).unwrap();assert_eq!(page["next_offset"],4000);
}

#[test] fn appending_results_preserves_text_boundaries_and_native_call_result_pairs() {
    let (state,conv,_dir)=fixture();add(&state,&conv,1,"pwd","FIRST_RESULT");
    let before=text_messages(&state,&conv,None,0).unwrap();add(&state,&conv,2,"hostname","SECOND_RESULT");
    let after=text_messages(&state,&conv,None,0).unwrap();assert_eq!(&after[..before.len()],before.as_slice());
    for provider in [crate::openrouter::Provider::OpenAi,crate::openrouter::Provider::OpenRouter] {
        let history=native_messages(&state,&conv,provider,None,0).unwrap();validate_native_sequence(&history,provider).unwrap();
        assert!(serde_json::to_string(&history).unwrap().contains("Rr2"));
    }
}

#[test] fn duplicate_skill_snapshot_is_included_once_and_updated_snapshot_is_not_hidden() {
    let (state,conv,_dir)=fixture();let script=r#"{"kind":"load_skill","name":"admin"}"#;
    add(&state,&conv,1,script,r#"{"content":"UNIQUE_SKILL_GUIDANCE","name":"admin"}"#);
    add(&state,&conv,2,script,r#"{"content":"UNIQUE_SKILL_GUIDANCE","name":"admin"}"#);
    add(&state,&conv,3,script,r#"{"content":"UPDATED_GUIDANCE","name":"admin"}"#);
    let transcript=assemble(&state,&conv,None,0).unwrap().transcript;
    assert_eq!(transcript.matches("UNIQUE_SKILL_GUIDANCE").count(),1);assert!(transcript.contains("duplicate_of")&&transcript.contains("UPDATED_GUIDANCE"));
}

#[test]
fn working_script_and_schema_keep_their_middle_while_older_conversation_shrinks(){
 let(state,conv,_dir)=fixture();
 for n in 0..18 {add(&state,&conv,n,"journalctl",&"old log line\n".repeat(900));}
 let script=format!("#!/bin/bash\n{}\nSQL_JOIN_MUST_SURVIVE\n{}\n", "echo old\n".repeat(190),"echo after\n".repeat(190));
 add(&state,&conv,51,"cat script.sh",&script);
 let schema=format!("schema start\n{}\nusers.email text users.phone text\n{}", "column name type\n".repeat(70),"other column type\n".repeat(70));
 add(&state,&conv,52,"cat schema.md",&schema);
 let assembled=assemble(&state,&conv,None,14000).unwrap();
 assert_eq!(assembled.kept.iter().find_map(|m|m.action.as_ref().filter(|a|a["id"]=="r51")).unwrap()["result_truncated"],false);
 assert_eq!(assembled.kept.iter().find_map(|m|m.action.as_ref().filter(|a|a["id"]=="r51")).unwrap()["stdout"],script,"whole script must stay available");assert_eq!(assembled.kept.iter().find_map(|m|m.action.as_ref().filter(|a|a["id"]=="r52")).unwrap()["stdout"],schema);assert!(assembled.transcript.contains("Starszy zapis rozmowy"));assert!(assembled.estimated_tokens<=assembled.input_budget);
 for provider in [crate::openrouter::Provider::OpenAi,crate::openrouter::Provider::OpenRouter]{let messages=native_messages(&state,&conv,provider,None,14000).unwrap();validate_native_sequence(&messages,provider).unwrap();let text=serde_json::to_string(&messages).unwrap();assert!(text.contains("SQL_JOIN_MUST_SURVIVE")&&text.contains("users.email text"));}
 assert_eq!(state.with_read(|db|db.query_row("SELECT stdout FROM tool_runs WHERE id='r51'",[],|r|r.get::<_,String>(0))).unwrap(),script);
}
#[test]
fn new_read_result_page_is_not_cut_back_to_1200(){
 let(state,conv,_dir)=fixture();
 for n in 0..12 {add(&state,&conv,n,"read older logs",&"old log\n".repeat(700));}
 let body=format!("{} MIDDLE_OF_FULL_PAGE {}","a".repeat(1900),"b".repeat(1900));
 let page=json!({"kind":"read_result","content":body,"offset":0,"next_offset":4000});
 add(&state,&conv,99,r#"{"kind":"read_result","result_id":"Rr1","offset":0,"max_chars":4000}"#,&page.to_string());
 let a=assemble(&state,&conv,None,14000).unwrap();assert!(a.transcript.contains("MIDDLE_OF_FULL_PAGE"));assert!(a.transcript.contains(&"a".repeat(1900)));assert!(a.estimated_tokens<=a.input_budget);
}
#[test]
fn oversized_work_is_explicitly_partial_and_full_source_remains_pageable(){
 let(state,conv,_dir)=fixture();let raw="żółć long shell output\n".repeat(6000);add(&state,&conv,77,"cat huge.txt",&raw);save_policy(&state,&conv,8192,1024).unwrap();
 let a=assemble(&state,&conv,None,1000).unwrap();assert!(a.transcript.contains("partial_read_required"));assert!(a.transcript.contains("Rr77"));assert!(a.estimated_tokens<=a.input_budget);
 let page=crate::results::read(&state,&conv,"Rr77","stdout",4000,4000).unwrap();assert_eq!(page["offset"],4000);assert!(page["next_offset"].is_number());assert_eq!(state.with_read(|db|db.query_row("SELECT stdout FROM tool_runs WHERE id='r77'",[],|r|r.get::<_,String>(0))).unwrap(),raw);
}
#[test]
fn folding_does_not_split_a_new_tool_batch(){
 let(state,conv,_dir)=fixture();for n in 0..6{add(&state,&conv,n,"cat part",&format!("data {n}"));}
 state.with_db(|db|db.execute("UPDATE tool_runs SET call_group='new-batch' WHERE id IN ('r2','r3','r4','r5')",[])).unwrap();
 let fold=foldable_range(&state,&conv,3).unwrap().unwrap();assert_eq!(fold.steps,2);assert!(!fold.material.contains("data 2"));
}

#[test] fn historical_command_excerpt_does_not_claim_stdout_was_cut(){
 let(state,conv,_dir)=fixture();add(&state,&conv,1,&"long_command_argument ".repeat(100),"COMPLETE OUTPUT");let(mut rows,_)=sources(&state,&conv).unwrap();let message=rows.iter_mut().find(|m|m.action.as_ref().is_some_and(|a|a["id"]=="r1")).unwrap();compact_action(message);let action=message.action.as_ref().unwrap();assert_eq!(action["stdout"],"COMPLETE OUTPUT");assert_eq!(action["result_truncated"],false);assert!(action["script_note"].is_string());
}
