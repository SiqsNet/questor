//! Persisted task observations. Events never contain executable instructions.
use crate::store::{now, redact, AppState};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

pub fn install(db:&Connection)->rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS task_events(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id TEXT NOT NULL,
        conversation_id TEXT,
        kind TEXT NOT NULL,
        status TEXT NOT NULL,
        timestamp_utc TEXT NOT NULL,
        details_json TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS task_events_task ON task_events(task_id,id);
    CREATE INDEX IF NOT EXISTS task_events_conversation ON task_events(conversation_id,id);")
}

fn safe_name(value:&str,limit:usize)->bool {
    !value.is_empty() && value.len()<=limit && value.bytes().all(|c|c.is_ascii_alphanumeric() || b"._:-/".contains(&c))
}

fn sanitize(value:&Value,depth:usize)->Value {
    if depth>=4 {return Value::String("[pominięto zagnieżdżone dane]".into());}
    match value {
        Value::String(text)=>Value::String(redact(&text.chars().take(512).collect::<String>())),
        Value::Array(items)=>Value::Array(items.iter().take(12).map(|item|sanitize(item,depth+1)).collect()),
        Value::Object(fields)=>{
            let mut result=Map::new();
            for (key,value) in fields.iter().take(24) {
                let lower=key.to_ascii_lowercase();
                if matches!(lower.as_str(),"token"|"api_key"|"access_token"|"refresh_token"|"password"|"authorization"|"prompt"|"script"|"stdout"|"stderr"|"content"|"text"|"messages"|"arguments"|"payload"|"secret") {
                    continue;
                }
                result.insert(key.chars().take(80).collect(),sanitize(value,depth+1));
            }
            Value::Object(result)
        }
        _=>value.clone()
    }
}

pub fn publish(state:&AppState,task_id:&str,conversation_id:Option<&str>,kind:&str,status:&str,details:Value)->Result<i64,String> {
    if !safe_name(task_id,200) || !safe_name(kind,100) || !safe_name(status,60) {return Err("Niepoprawne metadane zdarzenia zadania.".into());}
    let mut details=sanitize(&details,0);
    if details.to_string().len()>8192 {details=json!({"details_truncated":true});}
    let time=now();
    let id=state.with_db(|db| {
        let tx=db.unchecked_transaction()?;
        tx.execute("INSERT INTO task_events(task_id,conversation_id,kind,status,timestamp_utc,details_json) VALUES(?1,?2,?3,?4,?5,?6)",params![task_id,conversation_id,kind,status,time,details.to_string()])?;
        let id=tx.last_insert_rowid();
        tx.execute("DELETE FROM task_events WHERE id<?1",[id.saturating_sub(100_000)])?;
        tx.commit()?;Ok(id)
    })?;
    state.emit("task_event",json!({"id":id,"task_id":task_id,"conversation_id":conversation_id,"kind":kind,"status":status,"timestamp_utc":time,"details":details}));
    Ok(id)
}

pub fn query(state:&AppState,task_id:&str,after_id:i64,limit:i64)->Result<Value,String> {
    if !safe_name(task_id,200) {return Err("Niepoprawny identyfikator zadania.".into());}
    state.with_read(|db| {
        let mut stmt=db.prepare("SELECT id,task_id,conversation_id,kind,status,timestamp_utc,details_json FROM task_events WHERE task_id=?1 AND id>?2 ORDER BY id LIMIT ?3")?;
        let rows=stmt.query_map(params![task_id,after_id.max(0),limit.clamp(1,200)],|row| {
            let details:String=row.get(6)?;
            Ok(json!({"id":row.get::<_,i64>(0)?,"task_id":row.get::<_,String>(1)?,"conversation_id":row.get::<_,Option<String>>(2)?,"kind":row.get::<_,String>(3)?,"status":row.get::<_,String>(4)?,"timestamp_utc":row.get::<_,String>(5)?,"details":serde_json::from_str::<Value>(&details).unwrap_or(Value::Null)}))
        })?;
        Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn events_are_ordered_correlated_bounded_and_exclude_raw_content() {
        let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("test.sqlite3")).unwrap();
        state.with_db(install).unwrap();
        let first=publish(&state,"task-a",Some("conv-a"),"agent.turn.start","running",json!({"prompt":"PRIVATE_PROMPT","script":"PRIVATE_SCRIPT","model":"fixture","input_tokens":123,"nested":{"api_key":"PRIVATE_KEY","reason":"safe"}})).unwrap();
        let second=publish(&state,"task-a",Some("conv-a"),"agent.turn.end","completed",json!({"duration_ms":10})).unwrap();
        publish(&state,"task-b",Some("conv-b"),"agent.turn.start","running",json!({})).unwrap();
        let rows=query(&state,"task-a",0,1).unwrap();assert_eq!(rows.as_array().unwrap().len(),1);assert_eq!(rows[0]["id"],first);
        assert_eq!(rows[0]["details"]["input_tokens"],123);assert!(!rows.to_string().contains("PRIVATE"));
        assert_eq!(query(&state,"task-a",first,200).unwrap()[0]["id"],second);
        let huge="x".repeat(30_000);publish(&state,"task-a",None,"agent.error","error",json!({"reason":huge})).unwrap();
        assert!(query(&state,"task-a",second,200).unwrap().to_string().len()<1500);
        assert!(publish(&state,"task a",None,"event","running",json!({})).is_err());
    }
    #[test]
    fn event_cursor_survives_restart_and_enforces_page_limit() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("test.sqlite3");
        let state=AppState::open(&path).unwrap();state.with_db(install).unwrap();
        for index in 0..205 {publish(&state,"task-page",Some("conv"),"agent.llm.request","running",json!({"index":index})).unwrap();}
        let first=query(&state,"task-page",-100,999).unwrap();assert_eq!(first.as_array().unwrap().len(),200);
        let cursor=first[199]["id"].as_i64().unwrap();drop(state);
        let state=AppState::open(&path).unwrap();let next=query(&state,"task-page",cursor,100).unwrap();
        assert_eq!(next.as_array().unwrap().len(),5);assert!(next[0]["id"].as_i64().unwrap()>cursor);
        assert_eq!(query(&state,"other-task",0,100).unwrap(),json!([]));
    }
}
