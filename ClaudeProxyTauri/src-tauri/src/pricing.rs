//! Local, versioned OpenAI token estimates. Never substitutes estimates for provider bills.
use crate::store::AppState;
use rusqlite::{params,Connection,OptionalExtension};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{collections::HashSet,hash::{Hash,Hasher},sync::Arc};
const KEY:&str="openai_pricing_v1";
const LIMIT:usize=131072;

#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LongContext {pub threshold_input_tokens:u64,pub input_multiplier:f64,pub output_multiplier:f64}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rate {
    pub model:String,pub aliases:Vec<String>,pub service_tiers:Vec<String>,
    pub input_usd_per_million:f64,pub cached_input_usd_per_million:f64,
    pub cache_write_usd_per_million:f64,pub output_usd_per_million:f64,
    pub max_input_tokens:Option<u64>,pub long_context:Option<LongContext>,
}
impl Rate {fn matches(&self,model:&str)->bool {self.model==model || self.aliases.iter().any(|a|a==model)}}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    pub version:u32,pub enabled:bool,pub currency:String,pub unit:String,pub verified_on:String,pub source:String,
    pub default_service_tier:String,pub missing_cache_policy:String,pub rates:Vec<Rate>,
}
fn valid_name(name:&str)->bool {!name.is_empty() && name.len()<=160 && name.bytes().all(|c|c.is_ascii_alphanumeric() || b"-_./:".contains(&c))}
fn valid_money(n:f64)->bool {n.is_finite() && (0.0..=1_000_000.0).contains(&n)}
impl Book {
    pub fn validate(&self)->Result<(),String> {
        if self.version!=1 || self.currency!="USD" || self.unit!="per_million_tokens" || self.rates.len()>128 || !valid_name(&self.default_service_tier) || !matches!(self.missing_cache_policy.as_str(),"conservative"|"reject") {return Err("Cennik: version=1, currency=USD, unit=per_million_tokens, do 128 stawek, missing_cache_policy conservative/reject.".into());}
        chrono::NaiveDate::parse_from_str(&self.verified_on,"%Y-%m-%d").map_err(|_|"verified_on wymaga daty RRRR-MM-DD")?;
        let source=reqwest::Url::parse(&self.source).map_err(|_|"source wymaga adresu HTTPS")?;
        if source.scheme()!="https" || !source.username().is_empty() || source.password().is_some() || self.source.len()>500 {return Err("source: HTTPS bez poświadczeń, do 500 znaków.".into());}
        let mut names=HashSet::new();
        for r in &self.rates {
            if !valid_name(&r.model) || r.aliases.len()>16 || r.service_tiers.is_empty() || r.service_tiers.len()>8 || ![r.input_usd_per_million,r.cached_input_usd_per_million,r.cache_write_usd_per_million,r.output_usd_per_million].into_iter().all(valid_money) {return Err("Niepoprawny model, lista trybów lub stawka (0–1000000 USD/1 mln).".into());}
            for name in std::iter::once(&r.model).chain(&r.aliases) {for tier in &r.service_tiers {if !valid_name(name)||!valid_name(tier)||!names.insert((name.clone(),tier.clone())) {return Err("Powtórzony lub niepoprawny model/alias/tryb usługi.".into());}}}
            if r.max_input_tokens.is_some_and(|n|n==0||n>1_000_000_000) {return Err("Niepoprawny max_input_tokens.".into());}
            if let Some(long)=&r.long_context {if long.threshold_input_tokens==0 || ![long.input_multiplier,long.output_multiplier].into_iter().all(|n|n.is_finite() && (1.0..=100.0).contains(&n)) || r.max_input_tokens.is_some_and(|n|n<=long.threshold_input_tokens) {return Err("Niepoprawny próg lub mnożniki długiego kontekstu.".into());}}
        }Ok(())
    }
}
pub fn defaults()->Book {
    let mut rates=Vec::new();
    for (model,input,output,cache,write) in [("gpt-6.1-sol",2.0,10.0,0.10,2.50),("gpt-6.2-sol",2.0,10.0,0.10,2.50),("gpt-6.2-astra",8.0,40.0,0.40,10.0),("gpt-6-luna",0.10,0.50,0.01,0.125)] {
        for fast in [false,true] {let m=if fast{2.0}else{1.0};rates.push(Rate{model:model.into(),aliases:Vec::new(),service_tiers:if fast{vec!["priority".into(),"fast".into()]}else{vec!["default".into(),"standard".into()]},input_usd_per_million:input*m,cached_input_usd_per_million:cache*m,cache_write_usd_per_million:write*m,output_usd_per_million:output*m,max_input_tokens:Some(if matches!(model,"gpt-6.1-sol"|"gpt-6-luna"){1_050_000}else{272000}),long_context:if matches!(model,"gpt-6.1-sol"|"gpt-6-luna"){Some(LongContext{threshold_input_tokens:272000,input_multiplier:2.0,output_multiplier:1.5})}else{None}});}
    }
    Book{version:1,enabled:true,currency:"USD".into(),unit:"per_million_tokens".into(),verified_on:"2026-11-23".into(),source:"https://developers.openai.com/api/docs/pricing".into(),default_service_tier:"default".into(),missing_cache_policy:"conservative".into(),rates}
}
fn default_json()->String {serde_json::to_string_pretty(&defaults()).expect("static price book")}
fn revision(text:&str)->String {let mut h=std::collections::hash_map::DefaultHasher::new();text.hash(&mut h);format!("{:016x}",h.finish())}
fn raw(db:&Connection)->rusqlite::Result<String> {Ok(db.query_row("SELECT value FROM settings WHERE key=?1",[KEY],|r|r.get(0)).optional()?.unwrap_or_else(default_json))}
pub fn install(db:&Connection)->rusqlite::Result<()> {
    for (name,kind) in [("provider","TEXT"),("service_tier","TEXT"),("cost_source","TEXT"),("cost_basis","TEXT")] {let exists=db.prepare("PRAGMA table_info(api_usage)")?.query_map([],|r|r.get::<_,String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?.iter().any(|n|n==name);if !exists {db.execute_batch(&format!("ALTER TABLE api_usage ADD COLUMN {name} {kind};"))?;}}
    db.execute("UPDATE api_usage SET cost_source='reported' WHERE cost_usd IS NOT NULL AND cost_source IS NULL",[])?;
    db.execute("INSERT OR IGNORE INTO settings(key,value) VALUES(?1,?2)",params![KEY,default_json()])?;Ok(())
}
pub fn config(state:&AppState)->Result<Value,String> {let text=state.with_read(raw)?;Ok(json!({"json":text,"revision":revision(&text),"default_json":default_json()}))}
/// Add Luna only where no user-defined Luna model or alias exists. Never reprice history.
pub fn install_luna(db:&Connection)->rusqlite::Result<()> {
    let text=raw(db)?;
    let Ok(mut book)=parse(&text) else {return Ok(());};
    if book.rates.iter().any(|r|r.matches("gpt-6-luna")) || book.rates.len()>126 {return Ok(());}
    book.rates.extend(defaults().rates.into_iter().filter(|r|r.model=="gpt-6-luna"));
    if book.validate().is_err() {return Ok(());}
    db.execute("UPDATE settings SET value=?2 WHERE key=?1",params![KEY,serde_json::to_string_pretty(&book).expect("validated book")])?;
    Ok(())
}
fn parse(text:&str)->Result<Book,String> {if text.len()>LIMIT {return Err("Cennik przekracza 128 KB.".into());}let book:Book=serde_json::from_str(text).map_err(|e|format!("Niepoprawny JSON cennika: {e}"))?;book.validate()?;Ok(book)}
pub fn save(state:&AppState,text:&str,expected:&str)->Result<Value,String> {
    let book=parse(text)?;let pretty=serde_json::to_string_pretty(&book).map_err(|_|"Nie można zapisać cennika")?;
    state.with_db(|db|{let tx=db.unchecked_transaction()?;if revision(&raw(&tx)?)!=expected {return Err(rusqlite::Error::InvalidParameterName("Cennik zmienił się w innym oknie. Wczytaj go ponownie.".into()));}tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![KEY,pretty])?;tx.commit()})?;
    state.emit("pricing_changed",json!({}));config(state)
}
#[derive(Clone)]
pub struct Snapshot {book:Book,revision:String}
pub fn snapshot(state:&AppState,requested_model:&str)->Result<Snapshot,String> {let text=state.with_read(raw)?;let mut book=parse(&text)?;book.rates.retain(|r|r.matches(requested_model));Ok(Snapshot{book,revision:revision(&text)})}
fn count(usage:&Value,key:&str)->Option<Option<u64>> {match usage.get(key){None|Some(Value::Null)=>Some(None),Some(v)=>Some(Some(v.as_u64().filter(|n|*n<=1_000_000_000)?))}}
impl Snapshot {
    pub fn estimate(&self,metrics:&Value)->Option<(f64,Value)> {
        if !self.book.enabled {return None;}
        let model=metrics["model"].as_str()?;let usage=&metrics["usage"];
        let input=count(usage,"input_tokens")??;let output=count(usage,"output_tokens")??;
        let read=count(usage,"cache_read_tokens")?;let write=count(usage,"cache_creation_tokens")?;
        let mut assumptions=Vec::new();let tier=metrics["service_tier"].as_str().unwrap_or_else(||{assumptions.push("service_tier_default_assumed");&self.book.default_service_tier});
        let rate=self.book.rates.iter().find(|r|r.matches(model)&&r.service_tiers.iter().any(|t|t==tier))?;
        if rate.max_input_tokens.is_some_and(|n|input>n) || read.unwrap_or(0).checked_add(write.unwrap_or(0))?>input {return None;}
        let ordinary=input-read.unwrap_or(0)-write.unwrap_or(0);
        let mut ordinary_rate=rate.input_usd_per_million;
        if ordinary>0 {
            if self.book.missing_cache_policy=="reject" && (read.is_none() || write.is_none()) {return None;}
            if read.is_none() {ordinary_rate=ordinary_rate.max(rate.cached_input_usd_per_million);assumptions.push("missing_cache_read_upper_rate");}
            if write.is_none() {ordinary_rate=ordinary_rate.max(rate.cache_write_usd_per_million);assumptions.push("missing_cache_write_upper_rate");}
        }
        let long=rate.long_context.as_ref().filter(|l|input>l.threshold_input_tokens);
        let input_multiplier=long.map_or(1.0,|l|l.input_multiplier);let output_multiplier=long.map_or(1.0,|l|l.output_multiplier);
        let cost=((ordinary as f64*ordinary_rate+read.unwrap_or(0) as f64*rate.cached_input_usd_per_million+write.unwrap_or(0) as f64*rate.cache_write_usd_per_million)*input_multiplier+output as f64*rate.output_usd_per_million*output_multiplier)/1_000_000.0;
        if !valid_money(cost) {return None;}
        Some((cost,json!({"kind":"openai_token_estimate_v1","revision":self.revision,"currency":"USD","unit":self.book.unit,"verified_on":self.book.verified_on,"source":self.book.source,"model":model,"service_tier":tier,"rate":rate,"input_tokens":input,"output_tokens":output,"cache_read_tokens":read,"cache_write_tokens":write,"unclassified_input_tokens":ordinary,"unclassified_rate":ordinary_rate,"input_multiplier":input_multiplier,"output_multiplier":output_multiplier,"assumptions":assumptions})))
    }
    pub fn apply(&self,metrics:&mut Value) {
        if metrics["cost_usd"].as_f64().is_some_and(valid_money) && metrics["cost_source"]!="estimated_openai" {metrics["cost_source"]=json!("reported");return;}
        if let Some((cost,basis))=self.estimate(metrics) {metrics["cost_usd"]=json!(cost);metrics["cost_source"]=json!("estimated_openai");metrics["cost_basis"]=basis;}
    }
}

struct Candidate {id:String,metrics:Value}
fn candidates(db:&Connection,ids:Option<&[String]>)->rusqlite::Result<Vec<Candidate>> {
    let mut q=db.prepare("SELECT request_id,model,input_tokens,output_tokens,cache_read_tokens,cache_creation_tokens,service_tier FROM api_usage WHERE cost_usd IS NULL AND finished_at IS NOT NULL AND (provider='openai' OR (provider IS NULL AND purpose GLOB 'openai_*')) ORDER BY rowid LIMIT 5000")?;
    let rows=q.query_map([],|r|Ok(Candidate{id:r.get(0)?,metrics:json!({"model":r.get::<_,Option<String>>(1)?,"usage":{"input_tokens":r.get::<_,Option<i64>>(2)?,"output_tokens":r.get::<_,Option<i64>>(3)?,"cache_read_tokens":r.get::<_,Option<i64>>(4)?,"cache_creation_tokens":r.get::<_,Option<i64>>(5)?},"service_tier":r.get::<_,Option<String>>(6)?})}))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(|r|ids.is_none_or(|ids|ids.contains(&r.id))).collect())
}
pub fn preview(state:&AppState)->Result<Value,String> {
    let text=state.with_read(raw)?;let book=parse(&text)?;let snap=Snapshot{book,revision:revision(&text)};let rows=state.with_read(|db|candidates(db,None))?;
    let mut ids=Vec::new();let mut cost=0.0;let mut assumptions=0;
    for row in &rows {if let Some((amount,basis))=snap.estimate(&row.metrics){ids.push(row.id.clone());cost+=amount;if basis["assumptions"].as_array().is_some_and(|v|!v.is_empty()){assumptions+=1;}}}
    Ok(json!({"revision":snap.revision,"request_ids":ids,"eligible":ids.len(),"unpriced":rows.len()-ids.len(),"estimated_usd":cost,"with_assumptions":assumptions,"limit":5000}))
}
pub fn backfill(state:&AppState,ids:Vec<String>,expected:&str)->Result<Value,String> {
    if ids.len()>5000 || ids.iter().any(|s|s.is_empty()||s.len()>200) {return Err("Przeliczenie obejmuje do 5000 identyfikatorów z podglądu.".into());}
    let text=state.with_read(raw)?;if revision(&text)!=expected {return Err("Cennik zmienił się od podglądu. Przygotuj nowy podgląd.".into());}
    let snap=Snapshot{book:parse(&text)?,revision:expected.into()};
    let (updated,total)=state.with_db(|db|{let tx=db.unchecked_transaction()?;
        if revision(&raw(&tx)?)!=expected{return Err(rusqlite::Error::InvalidParameterName("Cennik zmienił się od podglądu".into()));}
        let rows=candidates(&tx,Some(&ids))?;let mut updated=0;let mut total=0.0;
        for row in rows {if let Some((cost,mut basis))=snap.estimate(&row.metrics){basis["historical_recalculation"]=json!(true);updated+=tx.execute("UPDATE api_usage SET cost_usd=?2,cost_source='estimated_openai',cost_basis=?3,provider='openai' WHERE request_id=?1 AND cost_usd IS NULL AND finished_at IS NOT NULL",params![row.id,cost,basis.to_string()])?;total+=cost;}}
        tx.commit()?;Ok((updated,total))})?;
    state.emit("usage_changed",json!({}));Ok(json!({"updated":updated,"estimated_usd":total}))
}

#[tauri::command] pub fn openai_pricing(state:tauri::State<'_,Arc<AppState>>)->Result<Value,String>{config(&state)}
#[tauri::command] pub fn save_openai_pricing(state:tauri::State<'_,Arc<AppState>>,json:String,revision:String)->Result<Value,String>{save(&state,&json,&revision)}
#[tauri::command] pub fn preview_openai_costs(state:tauri::State<'_,Arc<AppState>>)->Result<Value,String>{preview(&state)}
#[tauri::command] pub fn backfill_openai_costs(state:tauri::State<'_,Arc<AppState>>,request_ids:Vec<String>,revision:String)->Result<Value,String>{backfill(&state,request_ids,&revision)}

#[cfg(test)] #[path="pricing_tests.rs"] mod tests;
