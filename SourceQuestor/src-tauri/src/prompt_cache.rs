//! A4: cache boundaries and bounded, content-free prefix telemetry (no paid probes).
use crate::store::AppState;
use serde_json::{json,Value};
use std::{collections::{hash_map::DefaultHasher,VecDeque},hash::{Hash,Hasher},sync::{Mutex,OnceLock}};

fn digest(value:&str)->u64 {let mut hash=DefaultHasher::new();value.hash(&mut hash);hash.finish()}
fn supports_breakpoints(model:&str)->bool {
    let Some(version)=model.strip_prefix("gpt-") else{return false;};
    let mut numbers=version.split(['.','-']);
    let major=numbers.next().and_then(|n|n.parse::<u32>().ok()).unwrap_or(0);
    let minor=numbers.next().and_then(|n|n.parse::<u32>().ok()).unwrap_or(0);
    major>=6 || (major==5 && minor>=6)
}

fn mark(item:&mut Value) {
    let field=if item["type"]=="function_call_output" {"output"} else if matches!(item["role"].as_str(),Some("user"|"developer")){"content"}else{return;};
    if let Some(text)=item[field].as_str() {
        item[field]=json!([{"type":"input_text","text":text,"prompt_cache_breakpoint":{"mode":"explicit"}}]);
    }
}

/// Keep the original messages; only append new ones. The key partitions accounting, it does not guarantee a cache hit.
pub fn prepare(body:&mut Value,conv:&str,history_boundary:Option<usize>) {
    let model=body["model"].as_str().unwrap_or_default().to_string();
    body["prompt_cache_key"]=json!(format!("quaestor-v1-{:016x}-{:016x}",digest(conv),digest(&model)));
    if !supports_breakpoints(&model) {return;}
    body["prompt_cache_options"]=json!({"mode":"implicit"});
    let Some(items)=body["input"].as_array_mut() else{return;};
    if let Some(developer)=items.first_mut().filter(|v|v["role"]=="developer") {mark(developer);}
    if let Some(end)=history_boundary.filter(|i|*i<items.len()) {
        // Preserve the last result/user boundary, never split a call/result group.
        if let Some(item)=items[..=end].iter_mut().rev().find(|v|v["role"]=="user"||v["type"]=="function_call_output") {mark(item);}
    }
}

fn normalized(item:&Value)->Value {
    let mut value=item.clone();
    for field in ["content","output"] {
        if let Some(blocks)=value[field].as_array() {
            if blocks.len()==1 && blocks[0]["type"]=="input_text" {
                if let Some(text)=blocks[0]["text"].as_str() {value[field]=json!(text);}
            }
        }
    }
    value
}

#[derive(Clone,Debug)]
struct Shape {header:u64,items:Vec<(u64,usize)>}
impl Shape {
    fn from(body:&Value)->Self {
        let header=digest(&json!({"model":body["model"],"tools":body["tools"],"tool_choice":body["tool_choice"],"parallel_tool_calls":body["parallel_tool_calls"]}).to_string());
        let items=body.get("input").or_else(||body.get("messages")).and_then(Value::as_array).into_iter().flatten().map(|v|{let text=normalized(v).to_string();(digest(&text),text.len())}).collect();
        Self{header,items}
    }
    fn common(&self,previous:&Self)->(usize,usize) {
        if self.header!=previous.header {return (0,0);}
        let pairs=self.items.iter().zip(&previous.items).take_while(|(a,b)|a.0==b.0).collect::<Vec<_>>();
        (pairs.len(),pairs.iter().map(|(a,_)|a.1).sum())
    }
}
type History=VecDeque<(String,Shape)>;
static HISTORY:OnceLock<Mutex<History>>=OnceLock::new();

pub fn log_request(state:&AppState,conv:&str,request_id:&str,provider:&str,purpose:&str,body:&Value) {
    let shape=Shape::from(body);
    let key=format!("{}:{conv}:{provider}:{purpose}:{}",state.run_id,body["model"]);
    let Ok(mut history)=HISTORY.get_or_init(Default::default).lock() else{return;};
    let position=history.iter().position(|(k,_)|*k==key);
    let prior=position.and_then(|i|history.remove(i));
    let (common,bytes)=prior.as_ref().map(|(_,previous)|shape.common(previous)).unwrap_or((0,0));
    let metrics=json!({"request_id":request_id,"provider":provider,"input_items":shape.items.len(),"common_prefix_items":common,"common_prefix_utf8_bytes":bytes,"comparison":"previous_request_same_conversation_model_and_purpose","measurement":"normalized_message_boundaries_not_provider_cache_hits","previous_available":prior.is_some(),"cache_key_present":body.get("prompt_cache_key").is_some()});
    history.push_back((key,shape));while history.len()>128 {history.pop_front();}drop(history);
    let _=state.log("info","context","cache_prefix","measured",Some(conv),metrics,"Zmierzono stabilność prefiksu żądania (bez treści)");
}

pub fn log_usage(state:&AppState,conv:&str,request_id:&str,metrics:&Value) {
    let usage=&metrics["usage"];
    let input=usage["input_tokens"].as_u64();let cached=usage["cache_read_tokens"].as_u64();
    let ratio=input.zip(cached).filter(|(i,_)|*i>0).map(|(i,c)|c as f64/i as f64);
    let _=state.log("info","context","cache_usage","reported",Some(conv),json!({"request_id":request_id,"input_tokens":input,"cache_read_tokens":cached,"cache_creation_tokens":usage["cache_creation_tokens"],"cache_read_ratio":ratio}),"Zużycie cache zgłoszone przez dostawcę");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn baseline_flat_transcript_loses_history_boundaries_but_appending_messages_preserves_them() {
        let flat1=json!({"model":"gpt-6.1-sol","input":[{"role":"developer","content":"rules"},{"role":"user","content":"history A"},{"role":"user","content":"step 1"}]});
        let flat2=json!({"model":"gpt-6.1-sol","input":[{"role":"developer","content":"rules"},{"role":"user","content":"history A + B"},{"role":"user","content":"step 2"}]});
        assert_eq!(Shape::from(&flat2).common(&Shape::from(&flat1)).0,1);
        let split1=json!({"model":"gpt-6.1-sol","input":[{"role":"developer","content":"rules"},{"role":"user","content":"history A"},{"role":"user","content":"result A"},{"role":"user","content":"step 1"}]});
        let split2=json!({"model":"gpt-6.1-sol","input":[{"role":"developer","content":"rules"},{"role":"user","content":"history A"},{"role":"user","content":"result A"},{"role":"user","content":"result B"},{"role":"user","content":"step 2"}]});
        assert_eq!(Shape::from(&split2).common(&Shape::from(&split1)).0,3);
    }
    #[test] fn cache_key_is_stable_partitioned_and_markers_do_not_change_text_or_pairing() {
        let mut body=json!({"model":"gpt-6.1-sol","input":[{"role":"developer","content":"rules"},{"type":"function_call","call_id":"c1","name":"cpt_ssh_session","arguments":"{}"},{"type":"function_call_output","call_id":"c1","output":"result"},{"role":"user","content":"variable screen"}]});
        let before=Shape::from(&body);prepare(&mut body,"conv-a",Some(2));
        assert_eq!(before.common(&Shape::from(&body)).0,4);
        assert_eq!(body["input"][2]["output"][0]["prompt_cache_breakpoint"]["mode"],"explicit");
        crate::context_budget::validate_native_sequence(body["input"].as_array().unwrap(),crate::openrouter::Provider::OpenAi).unwrap();
        let key=body["prompt_cache_key"].clone();let mut other=body.clone();prepare(&mut other,"conv-a",Some(2));assert_eq!(key,other["prompt_cache_key"]);
        prepare(&mut other,"conv-b",Some(2));assert_ne!(key,other["prompt_cache_key"]);
        let mut old=json!({"model":"gpt-5.4-mini","input":[{"role":"developer","content":"rules"}]});prepare(&mut old,"conv-a",None);assert!(old.get("prompt_cache_options").is_none());assert!(old["input"][0]["content"].is_string());
    }
}
