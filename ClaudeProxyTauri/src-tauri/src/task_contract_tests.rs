use super::*;
use std::sync::{Arc,atomic::AtomicBool};
fn setup()->(AppState,tempfile::TempDir,String,String){
 let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("test.sqlite3")).unwrap();
 let conv=state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
 let task=crate::task_runtime::begin_foreground(&state,&conv,Arc::new(AtomicBool::new(false))).unwrap();
 (state,dir,conv,task)
}
#[tokio::test]
async fn objective_survives_status_terminal_steering_and_restart(){
 let(state,dir,conv,task)=setup();
 crate::reliability::TASK_ID.scope(task.clone(),async{
 state.append(&conv,"user","Zmień skrypt raportu HTML. Bazę odczytuj tylko READ ONLY.","success").unwrap();
 state.append(&conv,"user","Skończyłeś? Teraz jesteś rootem. Nie restartuj usług.","success").unwrap();
 let ctx=context(&state,&conv).unwrap();assert!(ctx.contains("Zmień skrypt")&&ctx.contains("Nie restartuj usług")&&ctx.contains("nie są nowymi wymaganiami"));
 let reg=crate::task_state::Register{task_id:task.clone(),goal:"Zmień skrypt".into(),..Default::default()};
 let reg=crate::task_state::apply_patch(&state,reg,crate::task_state::parse_patch("{\"goal\":\"Tylko sprawdź status\",\"decisions_add\":[\"Bez zmian pliku\"]}").unwrap());
 assert_eq!(reg.goal,"Zmień skrypt");assert!(crate::task_state::render(&reg).contains("nie ograniczenia ani zgody użytkownika"));crate::task_state::save(&state,&conv,&reg).unwrap();
 }).await;
 drop(state);let state=AppState::open(&dir.path().join("test.sqlite3")).unwrap();
 crate::reliability::TASK_ID.scope(task.clone(),async{
 assert!(context(&state,&conv).unwrap().contains("Zmień skrypt"));assert_eq!(crate::task_state::load(&state,&conv).unwrap().unwrap().task_id,task);
 }).await;
}
#[tokio::test]
async fn continuation_keeps_goal_new_request_gets_its_own(){
 let(state,_dir,conv,task)=setup();
 crate::reliability::TASK_ID.scope(task.clone(),async{state.append(&conv,"user","Zmień raport HTML, dodaj kontakty z bazy.","success").unwrap();state.append(&conv,"user","Nie restartuj usług w tym zadaniu.","success").unwrap();}).await;
 crate::task_runtime::finish_foreground(&state,&task,Err("fixture")).unwrap();
 let next=crate::task_runtime::begin_foreground(&state,&conv,Arc::new(AtomicBool::new(false))).unwrap();
 crate::reliability::TASK_ID.scope(next.clone(),async{state.append(&conv,"user","Kontynuuj","success").unwrap();assert!(current(&state,&conv).unwrap().unwrap()["objective"].as_str().unwrap().contains("raport HTML"));assert!(context(&state,&conv).unwrap().contains("Nie restartuj usług"));}).await;
 crate::task_runtime::finish_foreground(&state,&next,Ok(())).unwrap();
 let fresh=crate::task_runtime::begin_foreground(&state,&conv,Arc::new(AtomicBool::new(false))).unwrap();
 crate::reliability::TASK_ID.scope(fresh,async{state.append(&conv,"user","Sprawdź miejsce na dysku","success").unwrap();assert_eq!(current(&state,&conv).unwrap().unwrap()["objective"],"Sprawdź miejsce na dysku");}).await;
}
fn result(state:&AppState,conv:&str,n:usize,body:&str){
 let message=state.append(conv,"assistant","Wynik operacji","success").unwrap();
 state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,stdout,stderr,exit_code) VALUES(?1,?2,?3,'test',?4,'','success',?5,?6,?7,'',0)",params![crate::store::id(),message,conv,format!("cat variant-{n}"),n,crate::store::now(),body])).unwrap();
}
const SAME:&str="pierwsza linia wyniku nie zmienia się w kolejnych poleceniach\ndruga linia wyniku również pozostaje taka sama przez kolejne próby\n";
#[tokio::test]
async fn different_commands_same_evidence_warn_then_stop_user_update_resets(){
 let(state,_dir,conv,task)=setup();
 crate::reliability::TASK_ID.scope(task,async{
 state.append(&conv,"user","Zmień raport","success").unwrap();
 for n in 0..5 {result(&state,&conv,n,SAME);check_progress(&state,&conv).unwrap();}
 assert!(state.messages(&conv).unwrap().to_string().contains("PROGRESS_CHECK"));
 for n in 5..7 {result(&state,&conv,n,SAME);}
 assert!(check_progress(&state,&conv).unwrap_err().starts_with("[NO_PROGRESS]"));
 state.append(&conv,"user","Kontynuuj od etapu zapisu","success").unwrap();check_progress(&state,&conv).unwrap();
 }).await;
}
#[tokio::test]
async fn genuinely_new_results_do_not_trigger_stagnation(){
 let(state,_dir,conv,task)=setup();
 crate::reliability::TASK_ID.scope(task,async{
 state.append(&conv,"user","Sprawdź raport","success").unwrap();
 for n in 0..15 {result(&state,&conv,n,&format!("{SAME}nowa obserwacja numer {n}, dodana do wyników"));check_progress(&state,&conv).unwrap();}
 }).await;
}
#[test]
fn output_limit_is_never_fallback_eligible(){
 assert_eq!(crate::reliability::classify("[MODEL_OUTPUT_LIMIT] truncated"),crate::reliability::FailureKind::OutputLimit);
 assert!(!crate::reliability::classify("[MODEL_OUTPUT_LIMIT] truncated").allows_fallback());
 assert!(!crate::reliability::classify("[NO_PROGRESS] repeated").allows_fallback());
}

#[tokio::test]
async fn all_user_constraints_survive_many_updates_without_model_truncation(){
 let(state,_dir,conv,task)=setup();crate::reliability::TASK_ID.scope(task,async{
 state.append(&conv,"user","Zmień raport. Nie usuwaj kopii bezpieczeństwa.","success").unwrap();
 state.append(&conv,"user",&format!("{} NIE RESTARTUJ BAZY {}","a".repeat(900),"b".repeat(900)),"success").unwrap();
 for _ in 0..12 {state.append(&conv,"user","Jaki status?","success").unwrap();}
 let ctx=context(&state,&conv).unwrap();assert!(ctx.contains("NIE RESTARTUJ BAZY")&&ctx.contains("Nie usuwaj kopii bezpieczeństwa"));
 }).await;
}
#[test]
fn migration_keeps_legacy_summary_as_model_data_and_is_idempotent(){
 let db=rusqlite::Connection::open_in_memory().unwrap();crate::task_state::install(&db).unwrap();
 db.execute("INSERT INTO task_state(conversation_id,goal,decisions,updated_at) VALUES('c','stary cel','[\"Nie zmieniać pliku\"]','now')",[]).unwrap();
 install(&db).unwrap();install(&db).unwrap();
 let row=db.query_row("SELECT goal,decisions,task_id FROM task_state",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();assert_eq!(row.0,"stary cel");assert!(row.1.contains("Nie zmieniać"));assert_eq!(row.2,"");
}
#[tokio::test]
async fn temporary_output_reserve_does_not_change_saved_policy(){
 let(state,_dir,conv,_)=setup();let before=crate::context_budget::policy(&state,&conv).unwrap();
 crate::context_budget::OUTPUT_RESERVE.scope(16384,async{let retry=crate::context_budget::policy(&state,&conv).unwrap();assert_eq!(retry.output_reserve,16384);assert_eq!(retry.working_tokens,before.working_tokens);}).await;
 assert_eq!(crate::context_budget::policy(&state,&conv).unwrap().output_reserve,before.output_reserve);
}

#[test] fn next_step_question_does_not_replace_the_task_goal(){assert!(followup("co dalej?"));assert!(followup("I co dalej!"));assert!(!followup("Zmień inny skrypt"));}

#[tokio::test]
async fn legacy_status_goal_is_skipped_without_losing_user_constraints(){
 let(state,_dir,conv,first)=setup();
 crate::reliability::TASK_ID.scope(first.clone(),async{state.append(&conv,"user","Dodaj kontakty do raportu HTML","success").unwrap();state.append(&conv,"user","Baza tylko do odczytu","success").unwrap();}).await;
 crate::task_runtime::finish_foreground(&state,&first,Ok(())).unwrap();
 let bad=crate::task_runtime::begin_foreground(&state,&conv,Arc::new(AtomicBool::new(false))).unwrap();
 crate::reliability::TASK_ID.scope(bad.clone(),async{state.append(&conv,"user","Status legacy","success").unwrap();state.append(&conv,"user","Nie restartuj usług","success").unwrap();}).await;
 state.with_db(|db|db.execute("UPDATE task_objectives SET objective='co dalej?' WHERE task_id=?1",[&bad])).unwrap();
 crate::task_runtime::finish_foreground(&state,&bad,Err("fixture")).unwrap();
 let next=crate::task_runtime::begin_foreground(&state,&conv,Arc::new(AtomicBool::new(false))).unwrap();
 crate::reliability::TASK_ID.scope(next,async{state.append(&conv,"user","Co dalej?","success").unwrap();let value=current(&state,&conv).unwrap().unwrap();assert_eq!(value["objective"],"Dodaj kontakty do raportu HTML");let ctx=context(&state,&conv).unwrap();assert!(ctx.contains("Baza tylko do odczytu")&&ctx.contains("Nie restartuj usług"));}).await;
}
