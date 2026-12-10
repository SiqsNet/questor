use crate::store::{AppState,now,redact};
use rusqlite::{params,OptionalExtension};
use serde_json::{json,Value};

pub fn search_description(base:&str,raw:&str)->String {
    let meta:Value=serde_json::from_str(raw).unwrap_or_default();let mut result=base.to_string();
    if let Some(tags)=meta["tags"].as_array() {for tag in tags.iter().filter_map(Value::as_str) {result.push(' ');result.extend(tag.chars().take(80));}}
    if let Some(version)=meta["product_version"].as_str().filter(|s|!s.is_empty()) {result.push(' ');result.extend(version.chars().take(120));}
    result
}

pub fn warnings(kind:&str,content:&str)->Vec<Value> {
    if kind!="skill" {return vec![];}
    let (front,body)=crate::skills::split_frontmatter(content);let mut out=Vec::new();
    for line in front.unwrap_or_default().lines().filter(|l|!l.starts_with(char::is_whitespace)) {if let Some((key,_))=line.split_once(':') {let key=key.trim();if !key.is_empty()&&!key.starts_with('#')&&!["name","description","when_to_use","disable-model-invocation","user-invocable"].contains(&key) {out.push(json!({"kind":"ignored","field":key}));}}}
    let lower=body.to_lowercase();
    for (field,words) in [("exclusions",vec!["kiedy nie","nie używaj","when not"]),("inputs",vec!["dane","input"]),("steps",vec!["krok","steps","1."]),("output",vec!["wynik","output"]),("verification",vec!["weryfik","test","verif"]),("stop",vec!["przer","stop"])] {if !words.iter().any(|w|lower.contains(w)) {out.push(json!({"kind":"recommended","field":field}));}}
    out
}

pub fn install(db:&rusqlite::Connection)->rusqlite::Result<()> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('knowledge_documents') WHERE name='library_meta_json')",[],|r|r.get(0))?;
    if !exists {db.execute_batch("ALTER TABLE knowledge_documents ADD COLUMN library_meta_json TEXT NOT NULL DEFAULT '{}';")?;}Ok(())
}
pub fn save(state:&AppState,id:&str,mut meta:Value,scope:&str,content:Option<&str>,expected:&str,expected_revision:Option<&str>)->Result<(),String> {
    let fields=meta.as_object_mut().ok_or("Metadane muszą być obiektem")?;
    for key in fields.keys() {if !["schema_version","description","tags","source_url","product_version","reviewed_at","local_edits","import_revision"].contains(&key.as_str()) {return Err(format!("Nieznane pole metadanych: {key}"));}}
    for key in ["description","source_url","product_version","reviewed_at"] {if fields.get(key).is_some_and(|v|!v.is_string()||v.as_str().unwrap_or_default().chars().count()>2048) {return Err(format!("Nieprawidłowe pole {key}"));}}
    if let Some(tags)=fields.get("tags") {if !tags.is_array() || tags.as_array().unwrap().len()>32 || tags.as_array().unwrap().iter().any(|t|!t.is_string()||t.as_str().unwrap_or_default().chars().count()>80) {return Err("Do 32 tagów, każdy do 80 znaków".into());}}
    let url=fields.get("source_url").and_then(Value::as_str).unwrap_or_default();
    if !url.is_empty() && !(url.starts_with("https://")||url.starts_with("http://")) {return Err("Źródło URL: wymagane http:// lub https://".into());}
    if let Some(date)=fields.get("reviewed_at").and_then(Value::as_str).filter(|s|!s.is_empty()) {chrono::NaiveDate::parse_from_str(date,"%Y-%m-%d").map_err(|_|"Data przeglądu: RRRR-MM-DD")?;}
    if content.is_some_and(|c|c.len()>512*1024) {return Err("Materiał przekracza 512 KB".into());}
    let current=crate::knowledge::get(state,id)?;
    if current["builtin"]==true {return Err("Wbudowany materiał jest tylko do odczytu".into());}
    let old_scope=current["scope"].as_str().unwrap_or_default();
    let scope=if scope==old_scope {scope.to_string()} else if scope.is_empty(){String::new()}else{crate::core::normalize_directory(scope)?};
    fields.insert("schema_version".into(),json!(1));
    fields.insert("local_edits".into(),json!(content.is_some_and(|s|Some(s)!=current["content"].as_str()) || current["library_meta"]["local_edits"]==true));
    // The import revision is managed by the importer, never by editor input.
    fields.insert("import_revision".into(),current["library_meta"]["import_revision"].clone());
    let raw=redact(&meta.to_string());
    state.with_db(|db| {
        let tx=db.unchecked_transaction()?;
        if expected_revision.is_some_and(|r|crate::library::db_revision(&tx,id,old_scope).map_or(true,|actual|r!=actual)) {return Err(rusqlite::Error::InvalidParameterName("revision_changed: odśwież edytor przed zapisaniem".into()));}
        let old:String=tx.query_row("SELECT content FROM knowledge_documents WHERE id=?1",[id],|r|r.get(0))?;
        if old!=expected {return Err(rusqlite::Error::InvalidParameterName("revision_changed: odśwież edytor przed zapisaniem".into()));}
        tx.execute("UPDATE knowledge_documents SET library_meta_json=?2,scope=?3,content=?4,updated_at=?5 WHERE id=?1",params![id,raw,scope,content.map(redact).unwrap_or(old),now()])?;
        crate::skills::sync(&tx)?;tx.commit()
    })?;state.changed();Ok(())
}
pub fn conflict(db:&rusqlite::Connection,path:&str,incoming:&str)->rusqlite::Result<Option<Value>> {
    let existing=db.query_row("SELECT id,content,library_meta_json FROM knowledge_documents WHERE source_path=?1",[path],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional()?;
    Ok(existing.and_then(|(id,old,raw)| {let meta:Value=serde_json::from_str(&raw).unwrap_or_default();(meta["local_edits"]==true && old!=incoming).then(||json!({"id":id,"source_path":path,"current":old,"incoming":incoming}))}))
}
#[tauri::command]
pub fn save_library_material(state:tauri::State<'_,std::sync::Arc<AppState>>,id:String,meta:Value,scope:String,content:Option<String>,expected:String,expected_revision:String)->Result<(),String> {save(&state,&id,meta,&scope,content.as_deref(),&expected,Some(&expected_revision))}
