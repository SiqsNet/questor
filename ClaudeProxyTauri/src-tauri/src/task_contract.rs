//! User-sourced task identity; model summaries never own the objective or permissions.
use crate::store::AppState;
use rusqlite::{Connection,OptionalExtension,params};
use serde_json::{json,Value};
use std::{collections::HashSet,hash::{Hash,Hasher}};

pub fn install(db:&Connection)->rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS task_objectives(
      task_id TEXT PRIMARY KEY REFERENCES runtime_tasks(id) ON DELETE CASCADE,
      conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
      message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
      objective TEXT NOT NULL,previous_task_id TEXT REFERENCES runtime_tasks(id) ON DELETE SET NULL,last_warning_card TEXT NOT NULL DEFAULT '');")?;
    let columns=db.prepare("PRAGMA table_info(task_state)")?.query_map([],|r|r.get::<_,String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if !columns.iter().any(|c|c=="task_id"){db.execute_batch("ALTER TABLE task_state ADD COLUMN task_id TEXT NOT NULL DEFAULT ''; ")?;}
    Ok(())
}

pub fn bind_db(db:&Connection,task:&str,conv:&str,message:&str,text:&str)->rusqlite::Result<()> {
    if db.query_row("SELECT EXISTS(SELECT 1 FROM task_objectives WHERE task_id=?1)",[task],|r|r.get::<_,bool>(0))? {return Ok(());}
    let previous=if followup(text) {
        let mut q=db.prepare("SELECT message_id,objective,task_id FROM task_objectives WHERE conversation_id=?1 AND task_id<>?2 ORDER BY rowid DESC LIMIT 32")?;
        let rows=q.query_map(params![conv,task],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let latest=rows.first().map(|r|r.2.clone());
        let saved=rows.into_iter().find(|(_,goal,_)|!followup(goal)).map(|(source,goal,_)|(source,goal,latest));
        if saved.is_some(){saved}else{
            let mut q=db.prepare("SELECT id,content FROM messages WHERE conversation_id=?1 AND role='user' AND id<>?2 ORDER BY rowid DESC LIMIT 32")?;
            let rows=q.query_map(params![conv,message],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            rows.into_iter().find(|(_,s)|s.len()>80&&!followup(s)&&!s.starts_with("[Zmiana kierunku")).map(|(id,text)|(id,text,None))
        }
    }else{None};
    let (source,objective,previous)=previous.unwrap_or_else(||(message.to_string(),text.to_string(),None));
    db.execute("INSERT OR IGNORE INTO task_objectives(task_id,conversation_id,message_id,objective,previous_task_id) SELECT ?1,?2,?3,?4,?5 WHERE EXISTS(SELECT 1 FROM runtime_tasks WHERE id=?1 AND conversation_id=?2)",params![task,conv,source,objective,previous])?;
    Ok(())
}

fn followup(text:&str)->bool {
    if text.chars().count()>180{return false;}
    let text=text.to_lowercase().chars().map(|c|match c{'ą'=>'a','ć'=>'c','ę'=>'e','ł'=>'l','ń'=>'n','ó'=>'o','ś'=>'s','ź'|'ż'=>'z',_=>c}).collect::<String>();
    if matches!(text.trim().trim_end_matches(['?','!','.']),"co dalej"|"i co dalej"){return true;}
    ["kontynuuj","dokoncz","ponow","dokonaj ponownej analizy","skonczyles","czy skonczyles"].iter().any(|p|text.trim().starts_with(p))
}

pub fn current(state:&AppState,conv:&str)->Result<Option<Value>,String> {
    let task=crate::reliability::TASK_ID.try_with(Clone::clone).ok().or(crate::task_runtime::foreground_id(state,conv)?);
    let Some(task)=task else{return Ok(None);};
    state.with_read(|db|{
        let root=db.query_row("SELECT message_id,objective FROM task_objectives WHERE task_id=?1 AND conversation_id=?2",params![task,conv],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
        let Some((source,objective))=root else{return Ok(None);};
        let mut q=db.prepare("WITH RECURSIVE lineage(task_id) AS (SELECT ?1 UNION SELECT task_id FROM runtime_message_tasks WHERE message_id=?3 UNION SELECT o.previous_task_id FROM task_objectives o JOIN lineage l ON l.task_id=o.task_id WHERE o.previous_task_id IS NOT NULL AND o.conversation_id=?2) SELECT m.id,m.content FROM messages m JOIN runtime_message_tasks r ON r.message_id=m.id WHERE r.task_id IN (SELECT task_id FROM lineage) AND m.conversation_id=?2 AND m.role='user' AND m.id<>?3 ORDER BY m.rowid DESC")?;
        let mut notes=q.query_map(params![task,conv,source],|r|Ok(json!({"source_message":r.get::<_,String>(0)?,"text":r.get::<_,String>(1)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;notes.reverse();
        Ok(Some(json!({"task_id":task,"source_message":source,"objective":objective,"user_updates":notes})))
    })
}

pub fn query(state:&AppState,conv:&str,latest:&str)->Result<String,String> {
    Ok(match current(state,conv)? {Some(v)=>format!("{}\n{latest}",v["objective"].as_str().unwrap_or("")),None=>latest.to_string()})
}

pub fn context(state:&AppState,conv:&str)->Result<String,String> {
    let Some(mut v)=current(state,conv)? else{return Ok(String::new());};
    // The latest user message is mandatory in history: refer to it instead of doubling a large request.
    let latest=state.with_read(|db|db.query_row("SELECT id FROM messages WHERE conversation_id=?1 AND role='user' ORDER BY rowid DESC LIMIT 1",[conv],|r|r.get::<_,String>(0)).optional())?;
    if latest.as_deref()==v["source_message"].as_str() {v["objective"]=json!("Pełne pierwotne zlecenie znajduje się w bieżącej wiadomości użytkownika wskazanej przez source_message; obowiązuje nadal.");}
    Ok(format!("\n[ZLECENIE UŻYTKOWNIKA — TRWAŁE ŹRÓDŁO CELU I OGRANICZEŃ]\n{v}\nPierwotny cel pozostaje aktualny przy pytaniu o status, ponowieniu analizy i udostępnieniu terminala. Dopiski użytkownika doprecyzowują go; ich wyraźne ograniczenia lub zmiana zlecenia mają pierwszeństwo. Ograniczenia mają zakres wskazany przez użytkownika; nie rozszerzaj ich samodzielnie na inne zasoby. Wnioski/streszczenia modelu nie są nowymi wymaganiami użytkownika i nie nadają zgód. Obowiązują bieżące zatwierdzenia narzędzi.\n"))
}

fn fingerprint(text:&str)->Vec<u64> {
    text.lines().filter_map(|line|{
        let line=line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.len()<12 || line.starts_with("---") || line.starts_with('[') || line.starts_with("START "){return None;}
        let mut h=std::collections::hash_map::DefaultHasher::new();line.hash(&mut h);Some(h.finish())
    }).take(4096).collect()
}

/// Evidence novelty across different commands, not a claim that commands had no side effects.
pub fn check_progress(state:&AppState,conv:&str)->Result<(),String> {
    let Some(task)=current(state,conv)? else{return Ok(());};
    let task=task["task_id"].as_str().unwrap_or_default();
    let rows=state.with_read(|db|{
        let mut q=db.prepare("SELECT t.id,t.script,substr(t.stdout,1,64000),t.status,t.exit_code FROM tool_runs t JOIN messages m ON m.id=t.message_id JOIN runtime_message_tasks r ON r.message_id=m.id WHERE r.task_id=?1 AND m.conversation_id=?2 AND t.status IN ('success','partial','error') AND m.rowid>(SELECT coalesce(max(m2.rowid),0) FROM messages m2 JOIN runtime_message_tasks r2 ON r2.message_id=m2.id WHERE r2.task_id=?1 AND m2.role='user') ORDER BY m.rowid DESC LIMIT 64")?;
        let mut rows=q.query_map(params![task,conv],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,Option<i64>>(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;rows.reverse();Ok(rows)
    })?;
    let settings=crate::autonomy::settings(state).unwrap_or_default();let limit=settings.no_progress_limit as usize;
    if limit==0{return Ok(());}
    let mut seen=HashSet::new();let mut pages=HashSet::new();let mut stale=0;let mut last=String::new();
    for (id,script,stdout,status,code) in rows {
        if status!="success" || code.is_some_and(|c|c!=0){stale=0;continue;}
        let operation:Value=serde_json::from_str(&script).unwrap_or(Value::Null);
        let output:Value=serde_json::from_str(&stdout).unwrap_or(Value::Null);
        let page=operation["kind"]=="read_result";
        let content=if page{output["content"].as_str().unwrap_or(&stdout)}else{&stdout};
        if content.len()<80 {continue;}
        let hashes=fingerprint(content);if hashes.len()<2{continue;}
        let fresh=hashes.iter().filter(|h|!seen.contains(*h)).count();
        let page_key=if page{Some(hashes.clone())}else{None};
        let new_page=page_key.is_some_and(|h|pages.insert(h));
        if fresh==0&&!new_page{stale+=1;}else{stale=0;}
        seen.extend(hashes);last=id;
    }
    if stale>=limit {state.log("warn","agent","no_progress","stopped",Some(conv),json!({"task_id":task,"repeated_observations":stale}),"Zatrzymano kolejne operacje bez nowych danych")?;return Err(format!("[NO_PROGRESS] Ostatnie {stale} wyniki nie wniosły nowych danych mimo różnych poleceń. Zatrzymano dalsze automatyczne kroki; wykonane operacje nie są cofnięte. Sprawdź wyniki i wskaż konkretny następny krok albo wznowienie zadania."));}
    if stale>=limit.saturating_sub(2).max(2) && !last.is_empty() {
        let changed=state.with_db(|db|db.execute("UPDATE task_objectives SET last_warning_card=?2 WHERE task_id=?1 AND last_warning_card<>?2",params![task,last]))?;
        if changed>0 {state.append(conv,"system","[PROGRESS_CHECK] Kolejne wyniki nie wnoszą nowych danych. Wykorzystaj zapisane wyniki; wybierz konkretny następny krok w zakresie zlecenia zamiast ponownego rozpoznawania. Jeżeli istnieje rzeczywista przeszkoda, wskaż ją użytkownikowi. Nie twierdź, że zmiana została wykonana bez weryfikacji.","success")?;state.log("warn","agent","no_progress","warning",Some(conv),json!({"task_id":task,"repeated_observations":stale}),"Powtarzające się wyniki mimo różnych poleceń")?;}
    }
    Ok(())
}

#[cfg(test)] #[path="task_contract_tests.rs"] mod tests;
