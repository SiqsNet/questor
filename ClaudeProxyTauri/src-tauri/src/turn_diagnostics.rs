//! Szczegóły tury z istniejących logów; zakres wyznacza wiadomość, nie dane klienta.
use crate::store::AppState;
use serde_json::{json, Value};

pub fn for_message(state: &AppState, id: &str) -> Result<Value, String> {
    state.with_read(|db| {
        let (conv, end, role, content, status, row): (String,String,String,String,String,i64) = db.query_row(
            "SELECT conversation_id,created_at,role,content,status,rowid FROM messages WHERE id=?1", [id],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)))?;
        let start: Option<String> = db.query_row(
            "SELECT max(created_at) FROM messages WHERE conversation_id=?1 AND role='user' AND rowid<=?2",
            rusqlite::params![conv,row], |r|r.get(0))?;
        let mut stmt=db.prepare("SELECT timestamp_utc,category,action,status,message,details_json FROM technical_logs
            WHERE conversation_id=?1 AND timestamp_utc>=?2 AND timestamp_utc<=?3
            AND (action='fallback' OR (category='context' AND action='budget_plan') OR (category IN ('proxy','openai','openrouter','claude_code','codex') AND action NOT IN ('save_settings','settings')))
            ORDER BY id DESC LIMIT 100")?;
        let mut events=stmt.query_map(rusqlite::params![conv,start.unwrap_or_else(||end.clone()),end],|r| {
            let details: String=r.get(5)?;
            Ok(json!({"timestamp":r.get::<_,String>(0)?,"provider":r.get::<_,String>(1)?,
                "action":r.get::<_,String>(2)?,"status":r.get::<_,String>(3)?,"message":r.get::<_,String>(4)?,
                "details":serde_json::from_str::<Value>(&details).unwrap_or(Value::Null)}))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        events.reverse();
        Ok(json!({"message_id":id,"role":role,"status":status,"content":content,
            "error_type":if status=="error" || status=="cancelled" {Some(crate::reliability::classify(&content).code())}else{None},
            "events":events,"limit":100}))
    }).and_then(|value| serde_json::from_str(&crate::store::redact(&value.to_string())).map_err(|e|e.to_string()))
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn diagnostics_follow_the_message_turn_and_survive_reopen_without_secrets() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("diagnostics.sqlite3");
        let state=AppState::open(&path).unwrap();let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
        let other=state.create().unwrap()["id"].as_str().unwrap().to_string();
        let user=state.append(&conv,"user","Pytanie","success").unwrap();
        state.with_db(|db|db.execute("UPDATE messages SET created_at='2026-11-17T10:00:00.000Z' WHERE id=?1",[user])).unwrap();
        state.log("error","proxy","request","error",Some(&conv),json!({"error_type":"rate_limit","http_status":429,"model":"fixture-model"}),"HTTP 429: Bearer cp_fixture_token_for_diagnostics_12345").unwrap();
        state.log("error","proxy","request","error",Some(&other),json!({}),"OTHER_CONVERSATION").unwrap();
        let notice=state.append(&conv,"notice","Próba przejęcia przez OpenAI","success").unwrap();
        let detail=for_message(&state,&notice).unwrap();
        assert_eq!(detail["events"][0]["details"]["http_status"],429);
        assert!(!detail.to_string().contains("cp_fixture_token_for_diagnostics_12345"));
        assert!(!detail.to_string().contains("OTHER_CONVERSATION"));
        assert!(for_message(&state,"missing").is_err());
        state.with_db(|db|db.execute("INSERT INTO technical_logs(timestamp_utc,run_id,level,category,action,status,conversation_id,message,details_json) VALUES('2020-01-01','x','error','proxy','request','error',?1,'OLD_TURN','{}')",[&conv])).unwrap();
        drop(state);let state=AppState::open(&path).unwrap();
        assert!(!for_message(&state,&notice).unwrap().to_string().contains("OLD_TURN"));
    }
}
