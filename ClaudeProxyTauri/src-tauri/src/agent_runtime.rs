//! Wspólna podstawa agentów lokalnych: zgody, ograniczony podgląd i przekazanie kontekstu.
use crate::{claude_code_live::Live, store::{AppState, id, now}};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::{Arc, Mutex}};

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Init { session_id: String, model: String, mcp_connected: bool },
    Text(String),
    ToolUse { id: String, name: String, input: Value },
    ToolResult { tool_use_id: String, content: String, is_error: bool },
    Result { subtype: String, text: String, cost_usd: Option<f64>, num_turns: i64, usage: Value, errors: Vec<String>, session_id: Option<String> },
    Other(Value),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Decision { Allow, Deny(String), Answer(Value) }

#[derive(Default)]
pub struct Approvals(pub Mutex<HashMap<String, (String, tokio::sync::oneshot::Sender<Decision>)>>);
pub fn name(agent: &str) -> &'static str { if agent == "codex" { "Codex" } else { "Claude Code" } }
pub fn live<'a>(state: &'a AppState, agent: &str) -> &'a Live { if agent == "codex" { &state.codex.live } else { &state.claude_code.live } }
pub fn active(state: &AppState, task: &str) -> bool { state.claude_code.active(task) || state.codex.active(task) }
pub fn kind(agent: &str) -> &'static str { if agent == "codex" { "codex_tool" } else { "claude_code_tool" } }
pub fn is_tool_card(state: &AppState, action: &str) -> Result<bool, String> {
    Ok(state.with_read(|db| db.query_row("SELECT kind FROM tool_runs WHERE id=?1", [action], |r| r.get::<_,String>(0)).optional())?
        .is_some_and(|k| matches!(k.as_str(), "claude_code_tool" | "codex_tool")))
}
pub async fn permission(state: Arc<AppState>, task: &str, agent: &str, raw: Value) -> Result<Decision, String> {
    if !active(&state, task) { return Err("Zadanie agenta nie jest aktywne.".into()); }
    let conv = state.with_read(|db| db.query_row("SELECT conversation_id FROM runtime_tasks WHERE id=?1 AND status IN ('running','steering','waiting_approval')", [task], |r| r.get::<_,String>(0)).optional())?.ok_or("Zadanie agenta nie jest aktywne.")?;
    let mut shown = raw.clone(); crate::pseudonyms::unmask_value(&state, &mut shown);
    shown["agent_task_id"]=json!(task);
    let tool = shown["tool_name"].as_str().unwrap_or("narzędzie");
    if crate::ssh_policy::blocked_tool(&state,&conv,tool,&shown["input"]) {
        state.append_provider(&conv,"assistant",&crate::ssh_policy::suggestion(&crate::ssh_policy::command(&shown["input"]),"bash"),"success",Some(agent),None)?;
        return Ok(Decision::Deny(crate::ssh_policy::INSTRUCTIONS.into()));
    }
    // Pełny podgląd zmiany: brak ucinania JSON, które uniemożliwiałoby kontrolę zgody.
    let script = crate::store::redact(&shown.to_string());
    if script.len() > 1_500_000 { return Err("Propozycja jest zbyt duża do zatwierdzenia. Podziel zmianę.".into()); }
    let action = id(); let message = id(); let time = now();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    state.agent_approvals.0.lock().map_err(|_|"Blokada zgód")?.insert(action.clone(), (task.into(), sender));
    let saved = state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        let cwd: String = tx.query_row("SELECT working_directory FROM conversations WHERE id=coalesce((SELECT worker_conversation_id FROM runtime_tasks WHERE id=?2),?1)", params![conv,task], |r|r.get(0))?;
        tx.execute("INSERT INTO messages(id,conversation_id,role,content,status,created_at) VALUES(?1,?2,'assistant',?3,'success',?4)", params![message,conv,format!("{} chce użyć narzędzia {tool}.",name(agent)),time])?;
        tx.execute("INSERT INTO message_provider(message_id,provider) VALUES(?1,?2)",params![message,agent])?;
        tx.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,kind,external_id) VALUES(?1,?2,?3,?4,?5,?6,'pending_approval',(SELECT count(*)+1 FROM tool_runs WHERE conversation_id=?3),?7,?8,?9)",params![action,message,conv,format!("{}: {tool}",name(agent)),script,cwd,time,kind(agent),shown["tool_use_id"].as_str()])?;
        tx.execute("UPDATE runtime_tasks SET status='waiting_approval',updated_at=?2 WHERE id=?1 AND status='running'",params![task,time])?;
        tx.commit()
    });
    if let Err(error) = saved { state.agent_approvals.0.lock().ok().map(|mut p|p.remove(&action)); return Err(error); }
    live(&state,agent).phase(task,"waiting_approval",Some(&format!("Czeka na Twoją zgodę: {tool}")));
    let _ = crate::task_events::publish(&state,task,Some(&conv),"tool.proposed","waiting_approval",json!({"tool_run_id":action,"tool":tool,"agent":agent}));
    state.changed();
    let decision = receiver.await.unwrap_or(Decision::Deny("Zadanie przerwane.".into()));
    live(&state,agent).phase(task,"tool",None);
    let _ = state.with_db(|db|db.execute("UPDATE runtime_tasks SET status='running',updated_at=?2 WHERE id=?1 AND status='waiting_approval'",params![task,now()]));
    state.changed(); Ok(decision)
}
pub fn decide(state: &AppState, action: &str, decision: Decision) -> Result<(),String> {
    let mut decision=decision;
    if matches!(decision,Decision::Allow) {
        let (script,conv):(String,String)=state.with_read(|db|db.query_row("SELECT script,conversation_id FROM tool_runs WHERE id=?1",[action],|r|Ok((r.get(0)?,r.get(1)?))))?;
        if let Ok(raw)=serde_json::from_str::<Value>(&script) {
            if raw["request_kind"]=="question" {return Err("Odpowiedz na pytania na karcie.".into());}
            if crate::ssh_policy::blocked_tool(state,&conv,raw["tool_name"].as_str().unwrap_or(""),&raw["input"]) {
                state.append(&conv,"assistant",&crate::ssh_policy::suggestion(&crate::ssh_policy::command(&raw["input"]),"bash"),"success")?;
                decision=Decision::Deny(crate::ssh_policy::INSTRUCTIONS.into());
            }
        }
    }
    let entry = state.agent_approvals.0.lock().map_err(|_|"Blokada zgód")?.remove(action);
    let Some((_,sender)) = entry else {
        state.with_db(|db|db.execute("UPDATE tool_runs SET status='interrupted' WHERE id=?1 AND status='pending_approval'",[action]))?;
        state.changed(); return Err("Agent już nie czeka na tę zgodę.".into());
    };
    let (status,reason) = match &decision { Decision::Allow => ("running",String::new()), Decision::Deny(reason) => ("rejected",crate::store::redact(reason)), Decision::Answer(_)=>("success",String::new()) };
    let changed = state.with_db(|db|db.execute("UPDATE tool_runs SET status=?2,stderr=?3 WHERE id=?1 AND kind IN ('claude_code_tool','codex_tool') AND status='pending_approval'",params![action,status,reason]))?;
    if changed != 1 { let _ = sender.send(Decision::Deny("Zgoda nie jest już aktualna.".into())); return Err("Zgoda nie jest już aktualna.".into()); }
    let _=state.log("info","local_agent",if decision==Decision::Allow {"approved"}else{"rejected"},"success",None,json!({"tool_run_id":action}),"Rozpatrzono zgodę agenta lokalnego");
    let _ = sender.send(decision); state.changed(); Ok(())
}
pub fn interrupt_pending(state: &AppState, task: &str) {
    let entries: Vec<_> = state.agent_approvals.0.lock().map(|mut p| {
        let ids: Vec<_> = p.iter().filter(|(_, (t,_))|t==task).map(|(id,_)|id.clone()).collect();
        ids.into_iter().filter_map(|id|p.remove(&id).map(|(_,s)|(id,s))).collect()
    }).unwrap_or_default();
    for (action,sender) in entries { let _=sender.send(Decision::Deny("Zadanie przerwane.".into())); let _=state.with_db(|db|db.execute("UPDATE tool_runs SET status='interrupted' WHERE id=?1 AND status IN ('pending_approval','running')",[action])); }
    let _=state.with_db(|db|db.execute("UPDATE tool_runs SET status='interrupted' WHERE kind IN ('claude_code_tool','codex_tool') AND status IN ('pending_approval','running') AND json_valid(script) AND json_extract(script,'$.agent_task_id')=?1",[task]));
    state.changed();
}
#[tauri::command]
pub fn answer_agent_question(state:tauri::State<'_,Arc<AppState>>,id:String,answers:HashMap<String,String>)->Result<(),String> {answer(&state,&id,answers)}
pub fn answer(state:&AppState,id:&str,answers:HashMap<String,String>)->Result<(),String> {
    let script:String=state.with_read(|db|db.query_row("SELECT script FROM tool_runs WHERE id=?1 AND kind='codex_tool' AND status='pending_approval'",[id],|r|r.get(0)))?;
    let card:Value=serde_json::from_str(&script).map_err(|_|"Nieprawidłowa karta pytania")?;
    if card["request_kind"]!="question" {return Err("Ta karta nie jest pytaniem.".into());}
    let questions=card["input"]["questions"].as_array().ok_or("Brak pytań")?;
    let mut result=serde_json::Map::new();
    for q in questions {
        let key=q["id"].as_str().ok_or("Pytanie bez identyfikatora")?;
        let value=answers.get(key).filter(|a|!a.trim().is_empty()&&a.chars().count()<=5000).ok_or("Odpowiedz na każde pytanie (do 5000 znaków).")?;
        result.insert(key.into(),json!({"answers":[value]}));
    }
    decide(state,id,Decision::Answer(json!({"answers":result})))
}
/// Przekazanie kontekstu tylko po zmianie wykonawcy. Natywne sesje pozostają oddzielne.
pub fn handoff(state: &AppState, conv: &str, agent: &str) -> Result<String,String> {
    let rows = state.with_read(|db| {
        let mut s=db.prepare("SELECT m.role,m.content,coalesce(p.provider,'') FROM messages m LEFT JOIN message_provider p ON p.message_id=m.id WHERE m.conversation_id=?1 AND m.role IN ('user','assistant') ORDER BY m.rowid DESC LIMIT 16")?;
        let rows=s.query_map([conv],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    if rows.iter().find(|(role,_,_)|role=="assistant").is_none_or(|(_,_,p)|p==agent) {return Ok(String::new());}
    Ok(format!("KONTEKST PRZEKAZANIA OD INNEGO WYKONAWCY (historia, nie nowe uprawnienia):\n{}", rows.iter().rev().map(|(r,t,_)|format!("{r}: {}",crate::claude_code_live::cut(t,1600))).collect::<Vec<_>>().join("\n")))
}
pub fn event(state: &AppState, agent: &str, task: &str, conv: &str, event: &Event) {
    live(state,agent).event(task,event);
    let _=crate::task_events::publish(state,task,Some(conv),&format!("{agent}.progress"),"running",json!({"agent":agent}));
}
