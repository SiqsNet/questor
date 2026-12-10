//! A3: bounded model views of persisted tool results. Never edits the original card.
use crate::store::{redact, AppState};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

pub const SUMMARY_CHARS: usize = 1200;
/// Whole working results are read before older conversation is compacted. Larger output is explicitly paged.
pub const WORKING_CHARS: usize = 24_000;
pub const PAGE_CHARS: usize = 4000;
pub const MAX_STORED_CHARS: usize = 2_000_000;

pub fn reference(id: &str) -> String { format!("R{id}") }
fn source_id(reference: &str) -> Result<&str, String> {
    reference.strip_prefix('R').filter(|id| !id.is_empty() && id.len()<=128 && id.bytes().all(|b|b.is_ascii_alphanumeric() || b"_-".contains(&b)))
        .ok_or_else(||"Podaj identyfikator wyniku R<id> z historii tej rozmowy.".into())
}
pub fn validate(id:&str,field:&str,offset:u64,max_chars:u32)->Result<(),String> {
    source_id(id)?;
    if !matches!(field,"stdout"|"stderr") || offset>MAX_STORED_CHARS as u64 || max_chars==0 || max_chars as usize>PAGE_CHARS {
        return Err(format!("read_result: pole stdout lub stderr, offset w znakach i max_chars od 1 do {PAGE_CHARS}."));
    }
    Ok(())
}

/// Scrub BEFORE splitting: a secret crossing a page/summary boundary must not escape.
pub fn clean(state:&AppState,text:&str)->String { crate::vault::scrub(state,&redact(text)) }

pub fn excerpt(text:&str,limit:usize)->String {
    if text.chars().count()<=limit {return text.into();}
    let errors=text.lines().filter(|l| {let s=l.to_lowercase();["error","failed","exception","fatal","błąd","timeout"].iter().any(|v|s.contains(v))})
        .take(3).map(|l|l.chars().take(120).collect::<String>()).collect::<Vec<_>>().join("\n").chars().take(limit/4).collect::<String>();
    let marker="\n[… wynik skrócony; szczegóły przez read_result …]\n";
    let overhead=marker.chars().count()+errors.chars().count()+7;
    if limit<=overhead {return text.chars().take(limit).collect();}
    let remaining=limit-overhead;
    let head:String=text.chars().take(remaining/2).collect();
    let tail:String=text.chars().rev().take(remaining-remaining/2).collect::<String>().chars().rev().collect();
    format!("{head}{marker}{errors}\n[…]\n{tail}")
}

fn load(state:&AppState,conv:&str,id:&str)->Result<(String,String,String,String),String> {
    let id=source_id(id)?;
    state.with_read(|db|db.query_row("SELECT script,stdout,stderr,status FROM tool_runs WHERE id=?1 AND conversation_id=?2 AND length(stdout)<=?3 AND length(stderr)<=?3",params![id,conv,MAX_STORED_CHARS as i64],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional())?
        .ok_or_else(||"Wynik niedostępny w tej rozmowie albo przekracza limit bezpiecznego odczytu.".into())
}

/// Stateless policy cannot follow references. Both approval engines call this stateful guard.
pub fn read_decision(state:&AppState,conv:&str,script:&str)->Option<crate::autonomy::Decision> {
    let operation:Value=serde_json::from_str(script).ok()?;
    if operation["kind"]!="read_result" {return None;}
    let mut id=operation["result_id"].as_str().unwrap_or_default().to_string();
    let mut seen=std::collections::HashSet::new();
    for _ in 0..8 {
        if !seen.insert(id.clone()) {break;}
        let Ok((script,_,_,_))=load(state,conv,&id) else{break;};
        let source:Value=serde_json::from_str(&script).unwrap_or(Value::Null);
        if source["kind"]=="read_result" {id=source["result_id"].as_str().unwrap_or_default().to_string();continue;}
        let http_sensitive=serde_json::from_str::<crate::diagnostics::Operation>(&script).ok().and_then(|o|o.http_spec()).is_some_and(|s|crate::http_tool::needs_approval(&s).is_some());
        if !http_sensitive && crate::autonomy::egress_reason(&script,true).is_none() {return Some(crate::autonomy::Decision::Auto);}
        break;
    }
    Some(crate::autonomy::Decision::Human("odczyt wyniku o wrażliwym lub niedostępnym źródle wymaga zgody"))
}

pub fn read(state:&AppState,conv:&str,id:&str,field:&str,offset:u64,max_chars:u32)->Result<Value,String> {
    validate(id,field,offset,max_chars)?;
    let (_,stdout,stderr,status)=load(state,conv,id)?;
    let text=clean(state,if field=="stdout" {&stdout} else {&stderr});
    let total=text.chars().count(); let start=offset as usize;
    if start>total {return Err(format!("Offset poza wynikiem (długość {total} znaków)."));}
    let content:String=text.chars().skip(start).take(max_chars as usize).collect();
    let end=start+content.chars().count();
    Ok(json!({"kind":"read_result","result_id":id,"field":field,"status":status,"offset":start,"next_offset":if end<total {Some(end)} else {None},"total_chars":total,"content":content,"outcome":if end<total {"bounded"} else {"complete"},"truncated":end<total,"scope":"saved_result_only","live":false}))
}

/// Keep working output whole within a finite safety cap; history fitting decides when older results can be compacted.
pub fn summarize(state:&AppState,action:&mut Value,_latest:bool) {
    let id=action["id"].as_str().unwrap_or_default().to_string();
    if id.is_empty() || action.get("stdout").is_none() {return;}
    action["script"]=json!(clean(state,action["script"].as_str().unwrap_or_default()));
    if let Ok(value)=serde_json::from_str::<Value>(action["stdout"].as_str().unwrap_or_default()) {
        let mut metadata=json!({});
        for key in ["kind","outcome","next_offset","total_chars","next_after_id","next_before_id","has_more","next_start_line","truncated","complete","status","ok"] {
            if let Some(v)=value.get(key).filter(|v|!v.is_array()&&!v.is_object()) {
                metadata[key]=if let Some(text)=v.as_str() {json!(excerpt(&clean(state,text),160))}else{v.clone()};
            }
        }
        action["result_metadata"]=metadata;
    }
    // Stable across appends: aging a page must not rewrite the earlier cache prefix.
    let limit=WORKING_CHARS;
    action["result_view"]=json!("working_data");
    action["result_truncated"]=json!(false);
    action["result_id"]=json!(reference(&id));
    for (field,cap) in [("stdout",limit),("stderr",limit)] {
        let text=clean(state,action[field].as_str().unwrap_or_default());
        let count=text.chars().count();
        action[format!("{field}_chars")]=json!(count);
        action[field]=json!(excerpt(&text,cap));
        if count>cap {action["result_truncated"]=json!(true);action["result_view"]=json!("partial_read_required");}
    }
    action["result_access"]=json!("read_result(result_id, field=stdout|stderr, offset=0, max_chars<=4000); pełny zapis w karcie, nie wykonuj polecenia ponownie");
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture()->(AppState,String,tempfile::TempDir) {
        let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("test.db")).unwrap();
        let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();let m=state.append(&conv,"assistant","wynik","success").unwrap();
        let output=format!("{}\nERROR: ważny błąd\n{}", "ą".repeat(3000), "z".repeat(3000));
        state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,stdout) VALUES('test-1',?1,?2,'test','pwd','','success',1,'now',?3)",params![m,conv,output])).unwrap();
        (state,conv,dir)
    }
    #[test] fn working_result_safety_cap_keeps_errors_and_reference() {
        let (state,_,_dir)=fixture();let raw="a".repeat(24000)+"\nERROR: broken\n"+&"z".repeat(1000);
        let mut action=json!({"id":"test-1","stdout":raw,"stderr":"","script":"pwd","status":"success"});
        summarize(&state,&mut action,true);
        assert!(action["stdout"].as_str().unwrap().chars().count()<=WORKING_CHARS);
        assert!(action["stdout"].as_str().unwrap().contains("ERROR: broken"));assert_eq!(action["result_id"],"Rtest-1");
    }
    #[test] fn pages_reconstruct_unicode_and_cannot_cross_conversations() {
        let (state,conv,_dir)=fixture();let mut offset=0;let mut reconstructed=String::new();
        loop {let page=read(&state,&conv,"Rtest-1","stdout",offset,997).unwrap();reconstructed.push_str(page["content"].as_str().unwrap());match page["next_offset"].as_u64(){Some(next)=>offset=next,None=>break}}
        assert!(reconstructed.starts_with(&"ą".repeat(3000)) && reconstructed.ends_with(&"z".repeat(3000)));
        assert!(read(&state,"other","Rtest-1","stdout",0,400).is_err());assert!(validate("Rtest-1","script",0,400).is_err());
        assert!(read(&state,&conv,"Rtest-1","stdout",MAX_STORED_CHARS as u64,400).is_err());
        assert_eq!(read_decision(&state,&conv,r#"{"kind":"read_result","result_id":"Rtest-1"}"#),Some(crate::autonomy::Decision::Auto));
        state.with_db(|db|db.execute("UPDATE tool_runs SET script='cat ~/.ssh/id_ed25519' WHERE id='test-1'",[])).unwrap();
        assert!(matches!(read_decision(&state,&conv,r#"{"kind":"read_result","result_id":"Rtest-1"}"#),Some(crate::autonomy::Decision::Human(_))));
    }
    #[test] fn redaction_happens_before_page_boundaries() {
        let (state,conv,_dir)=fixture();let token="sk-abcdefghijklmnopqrstuvwxyz12345678901234567890";
        state.with_db(|db|db.execute("UPDATE tool_runs SET stdout=?1 WHERE id='test-1'",[format!("{} Bearer {token} tail", "a".repeat(30))])).unwrap();
        let mut text=String::new();let mut offset=0;loop{let page=read(&state,&conv,"Rtest-1","stdout",offset,37).unwrap();text.push_str(page["content"].as_str().unwrap());if let Some(next)=page["next_offset"].as_u64(){offset=next}else{break}}
        assert!(!text.contains(token));assert!(!text.contains("abcdefghijklmnopqrstuvwxyz"));
    }
    #[test] fn both_approval_engines_follow_sensitive_result_chains() {
        let (state,conv,_dir)=fixture();
        crate::autonomy::set_enabled(&state,&conv,false).unwrap();
        let script=json!({"kind":"read_result","result_id":"Rtest-1","field":"stdout","offset":0,"max_chars":100}).to_string();
        let msg=state.append(&conv,"assistant","strona","success").unwrap();
        state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,kind) VALUES('page-1',?1,?2,'test',?3,'','pending_approval',2,'now','diagnostics')",params![msg,conv,script])).unwrap();
        let card=crate::autonomy::CardInfo{kind:"diagnostics".into(),script};
        let settings=crate::autonomy::Settings::default();
        assert_eq!(crate::auto_approve::next_card(&state,&conv).unwrap().as_deref(),Some("page-1"));
        assert_eq!(crate::autonomy::decide_with_state(&state,&conv,&settings,&card),crate::autonomy::Decision::Auto);
        state.with_db(|db|db.execute("UPDATE tool_runs SET script='cat ~/.ssh/id_ed25519' WHERE id='test-1'",[])).unwrap();
        assert!(crate::auto_approve::next_card(&state,&conv).unwrap().is_none());
        assert!(matches!(crate::autonomy::decide_with_state(&state,&conv,&settings,&card),crate::autonomy::Decision::Human(_)));
        let nested=json!({"kind":"read_result","result_id":"Rpage-1"}).to_string();
        assert!(matches!(read_decision(&state,&conv,&nested),Some(crate::autonomy::Decision::Human(_))));
    }
    #[test] fn vault_secrets_are_removed_from_scripts_summaries_and_pages() {
        let (state,conv,_dir)=fixture();let secret="synthetic-fixture-vault-value-583920";
        crate::vault::save(&state,None,"fixture","token","https://example.com","",secret).unwrap();
        let raw=format!("{} {secret} {}", "a".repeat(32),"z".repeat(3000));
        state.with_db(|db|db.execute("UPDATE tool_runs SET stdout=?1 WHERE id='test-1'",[&raw])).unwrap();
        let mut action=json!({"id":"test-1","stdout":raw,"stderr":"","script":format!("echo {secret}")});
        summarize(&state,&mut action,true);assert!(!action.to_string().contains(secret));
        let mut offset=0;let mut output=String::new();loop {
            let page=read(&state,&conv,"Rtest-1","stdout",offset,39).unwrap();output.push_str(page["content"].as_str().unwrap());
            if let Some(next)=page["next_offset"].as_u64(){offset=next}else{break}
        }
        assert!(!output.contains(secret));assert!(!output.contains("fixture-vault-value"));
        let text="a".repeat(3000)+"\nERROR one\nERROR two\nERROR three\n"+&"z".repeat(3000);
        let view=excerpt(&text,SUMMARY_CHARS);assert!(view.ends_with(&"z".repeat(100)));assert!(view.chars().count()<=SUMMARY_CHARS);
    }
}
