//! Explicit GUI-only deletion of a chat's transient content. Billing and project memory survive.
use crate::store::AppState;
use serde_json::json;
use std::sync::Arc;

pub fn clear(state:&AppState,id:&str)->Result<(),String> {
    let _boundary=state.runtime.boundary.lock().map_err(|_|"Blokada zadania")?;
    if crate::task_runtime::has_live_tasks(state,id)? {return Err("Zakończ lub anuluj zadania przed wyczyszczeniem czatu.".into());}
    let active=state.active.lock().map_err(|_|"Blokada zadania")?;
    if active.as_ref().is_some_and(|a|a.conversation_id==id){return Err("Zakończ aktywną turę przed wyczyszczeniem czatu.".into());}
    state.with_db(|db|{
        let tx=db.unchecked_transaction()?;
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1)",[id],|r|r.get(0))?;
        if !exists{return Err(rusqlite::Error::InvalidParameterName("Rozmowa nie istnieje".into()));}
        let busy:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM tool_runs WHERE conversation_id=?1 AND status='running') OR EXISTS(SELECT 1 FROM app_actions WHERE conversation_id=?1 AND status='running') OR EXISTS(SELECT 1 FROM debates WHERE conversation_id=?1 AND status IN ('running','queued'))",[id],|r|r.get(0))?;
        if busy{return Err(rusqlite::Error::InvalidParameterName("Trwa wykonywanie zadania".into()));}
        for table in ["stage_plans","runtime_tasks","debates","context_folds","context_summaries","task_state","knowledge_usage","messages"] {
            tx.execute(&format!("DELETE FROM {table} WHERE conversation_id=?1"),[id])?;
        }
        tx.execute("UPDATE conversations SET claude_session_id=NULL,codex_thread_id=NULL,updated_at=?2 WHERE id=?1",rusqlite::params![id,crate::store::now()])?;
        tx.execute("DELETE FROM settings WHERE key=?1",[format!("conversation_auto_approve:{id}")])?;
        tx.commit()
    })?;
    state.ssh_terminal.close_conversation(id)?;
    state.browser.clear_conversation(id);
    drop(active);
    state.log("info","history","clear_chat","success",Some(id),json!({}),"Wyczyszczono wiadomości i kontekst czatu; pamięć projektu i koszty zachowane")?;
    state.changed();Ok(())
}

#[tauri::command]
pub fn clear_chat(state:tauri::State<'_,Arc<AppState>>,id:String)->Result<(),String>{clear(&state,&id)}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn clearing_resets_transient_state_and_sessions_but_keeps_costs_and_other_chats() {
        let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("chat.db")).unwrap();
        let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();let other=state.create().unwrap()["id"].as_str().unwrap().to_string();
        let msg=state.append(&conv,"user","OLD_HISTORY","success").unwrap();state.append(&other,"user","OTHER_HISTORY","success").unwrap();
        state.with_db(|db|{
            db.execute("UPDATE conversations SET claude_session_id='old',codex_thread_id='old-codex' WHERE id=?1",[&conv])?;
            db.execute("INSERT INTO task_state(conversation_id,goal,updated_at) VALUES(?1,'OLD_GOAL','now')",[&conv])?;
            db.execute("INSERT INTO context_folds(conversation_id,first_rowid,through_rowid,summary,created_at) VALUES(?1,1,1,'OLD_SUMMARY','now')",[&conv])?;
            db.execute("INSERT INTO api_usage(request_id,conversation_id,purpose,started_at,status,cost_usd) VALUES('bill',?1,'openai_chat','now','success',0.123)",[&conv])?;
            db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES('pending',?1,?2,'read','hostname','','pending_approval',1,'now')",rusqlite::params![msg,conv])?;
            Ok(())
        }).unwrap();
        clear(&state,&conv).unwrap();
        assert!(state.messages(&conv).unwrap().as_array().unwrap().is_empty());
        assert!(state.messages(&other).unwrap()[0]["content"]=="OTHER_HISTORY");
        assert!(crate::task_state::load(&state,&conv).unwrap().is_none());
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM context_folds WHERE conversation_id=?1",[&conv],|r|r.get::<_,i64>(0))).unwrap(),0);
        assert_eq!(state.with_read(|db|db.query_row("SELECT cost_usd FROM api_usage WHERE request_id='bill'",[],|r|r.get::<_,f64>(0))).unwrap(),0.123);
        assert!(state.with_read(|db|db.query_row("SELECT claude_session_id IS NULL AND codex_thread_id IS NULL FROM conversations WHERE id=?1",[&conv],|r|r.get::<_,bool>(0))).unwrap());
        assert!(clear(&state,"missing").is_err());
        assert_eq!(state.with_read(|db|db.query_row("PRAGMA quick_check",[],|r|r.get::<_,String>(0))).unwrap(),"ok");
    }
    #[test] fn clearing_refuses_running_actions_without_deleting_messages() {
        let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("chat.db")).unwrap();
        let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();let msg=state.append(&conv,"assistant","RUNNING","success").unwrap();
        state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES('run',?1,?2,'read','hostname','','running',1,'now')",rusqlite::params![msg,conv])).unwrap();
        assert!(clear(&state,&conv).is_err());assert_eq!(state.messages(&conv).unwrap().as_array().unwrap().len(),1);
    }
}
