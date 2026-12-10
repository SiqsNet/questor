//! Podgląd pracy Claude Code na żywo: faza, krok, bieżące narzędzie, transkrypt i surowy stream-json.
//! Stan trzymany w pamięci (ostatnie zadania); trwałe są rozmowa robocza, task_events i logi.
//! Wszystkie teksty przechodzą przez `redact` przed zapisaniem w buforze.
use crate::agent_runtime::Event;
use serde_json::{json, Value};
use std::{collections::{HashMap, VecDeque}, sync::Mutex, time::{SystemTime, UNIX_EPOCH}};

pub const RAW_LINES: usize = 1000;
const RAW_LINE_CHARS: usize = 8000;
const TRANSCRIPT_ITEMS: usize = 400;
const KEEP_STREAMS: usize = 20;
const TERMINAL: &[&str] = &["finished", "error", "cancelled"];

pub fn now_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

/// Maskuje sekrety i obcina do `limit` znaków.
pub fn cut(text: &str, limit: usize) -> String {
    let clean = crate::store::redact(text);
    if clean.chars().count() <= limit { return clean; }
    clean.chars().take(limit).collect::<String>() + "…"
}

/// Krótki opis argumentów narzędzia Claude Code do paska statusu i osi czasu.
pub fn tool_summary(name: &str, input: &Value) -> String {
    let field = |key: &str| input[key].as_str().map(str::to_string);
    let text = match name {
        "Bash" => field("command"),
        "Read" | "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => field("file_path").or_else(|| field("notebook_path")),
        "Glob" | "Grep" => field("pattern").map(|p| match field("path") { Some(path) => format!("{p} w {path}"), None => p }),
        "WebFetch" => field("url"),
        "WebSearch" => field("query"),
        "Task" | "Agent" => field("description"),
        "TodoWrite" => Some("lista zadań".into()),
        _ => input.as_object().and_then(|o| o.values().find_map(|v| v.as_str().map(str::to_string))),
    };
    cut(&text.unwrap_or_default().replace(['\n', '\r'], " "), 160)
}

#[derive(Default)]
struct Stream {
    task_id: String,
    conversation_id: String,
    worker_conversation_id: String,
    tool_run_id: Option<String>,
    delegate: bool,
    started_ms: u64,
    updated_ms: u64,
    phase: String,
    model: String,
    steps: u32,
    current: String,
    message: String,
    cost_usd: Option<f64>,
    raw: VecDeque<String>,
    raw_total: u64,
    transcript: VecDeque<Value>,
}

impl Stream {
    fn push(&mut self, item: Value) {
        if self.transcript.len() >= TRANSCRIPT_ITEMS { self.transcript.pop_front(); }
        let mut item = item;
        item["at_ms"] = now_ms().into();
        self.transcript.push_back(item);
    }
    fn running(&self) -> bool { !TERMINAL.contains(&self.phase.as_str()) }
}

/// Które zadanie pokazać: po id zadania, karcie zlecenia albo rozmowie (nadrzędnej lub roboczej). Wygrywa najnowsze.
pub enum Selector<'a> { Task(&'a str), ToolRun(&'a str), Conversation(&'a str) }

#[derive(Default)]
pub struct Live(Mutex<HashMap<String, Stream>>);

impl Live {
    /// Zlecenie z karty `delegate`: postęp pokazujemy w rozmowie nadrzędnej przy tej karcie. Wołane przed `start`.
    pub fn link_delegate(&self, task_id: &str, parent_conversation: &str, tool_run_id: &str) {
        let Ok(mut map) = self.0.lock() else { return };
        let stream = map.entry(task_id.to_string()).or_default();
        stream.conversation_id = parent_conversation.to_string();
        stream.tool_run_id = Some(tool_run_id.to_string());
        stream.delegate = true;
    }

    /// Start procesu dla zadania w rozmowie `conversation` (robocza przy zleceniu). Zachowuje powiązanie ze zleceniem.
    pub fn start(&self, task_id: &str, conversation: &str) {
        self.start_named(task_id,conversation,"Claude Code");
    }

    pub fn start_codex(&self, task_id:&str, conversation:&str) {
        self.start_named(task_id,conversation,"Codex");
    }

    fn start_named(&self, task_id:&str, conversation:&str, name:&str) {
        let Ok(mut map) = self.0.lock() else { return };
        let link = map.remove(task_id).filter(|s| s.delegate).map(|s| (s.conversation_id, s.tool_run_id));
        if map.len() >= KEEP_STREAMS {
            let mut finished: Vec<(u64, String)> = map.iter().filter(|(_, s)| !s.running()).map(|(id, s)| (s.started_ms, id.clone())).collect();
            finished.sort();
            for (_, id) in finished.into_iter().take(map.len() + 1 - KEEP_STREAMS) { map.remove(&id); }
        }
        let now = now_ms();
        let (conversation_id, tool_run_id, delegate) = match link {
            Some((parent, tool_run)) => (parent, tool_run, true),
            None => (conversation.to_string(), None, false),
        };
        let mut stream = Stream { task_id: task_id.into(), conversation_id, worker_conversation_id: conversation.into(), tool_run_id, delegate,
            started_ms: now, updated_ms: now, phase: "starting".into(), ..Default::default() };
        stream.push(json!({"kind":"info","text":format!("Uruchamianie {name}…")}));
        map.insert(task_id.to_string(), stream);
    }

    fn with(&self, task_id: &str, change: impl FnOnce(&mut Stream)) {
        if let Ok(mut map) = self.0.lock() { if let Some(stream) = map.get_mut(task_id) { change(stream); stream.updated_ms = now_ms(); } }
    }

    /// Każda linia stdout procesu (także zdarzenia ignorowane przez parser) jest sygnałem życia i trafia do podglądu JSON.
    pub fn raw(&self, task_id: &str, line: &str) {
        let line = line.trim();
        if line.is_empty() { return; }
        self.with(task_id, |s| {
            if s.raw.len() >= RAW_LINES { s.raw.pop_front(); }
            s.raw.push_back(cut(line, RAW_LINE_CHARS));
            s.raw_total += 1;
        });
    }

    pub fn event(&self, task_id: &str, event: &Event) {
        self.with(task_id, |s| match event {
            Event::Init { model, .. } => {
                s.phase = "connected".into(); s.model = model.clone();
                s.push(json!({"kind":"info","text":format!("Połączono · model {model}")}));
            }
            Event::Text(text) => { s.phase = "thinking".into(); s.current.clear(); s.push(json!({"kind":"text","text":cut(text, 4000)})); }
            Event::ToolUse { name, input, .. } => {
                s.steps += 1; s.phase = "tool".into();
                let summary = tool_summary(name, input);
                s.current = if summary.is_empty() { name.clone() } else { format!("{name} {summary}") };
                s.push(json!({"kind":"tool","name":name,"summary":summary,"input":cut(&serde_json::to_string_pretty(input).unwrap_or_default(), 4000)}));
            }
            Event::ToolResult { content, is_error, .. } => {
                s.phase = "thinking".into();
                s.push(json!({"kind":"result","ok":!is_error,"text":cut(content, 2000)}));
            }
            Event::Result { subtype, num_turns, cost_usd, .. } => {
                s.cost_usd = *cost_usd;
                s.push(json!({"kind":"info","text":format!("Wynik: {subtype} · tur: {num_turns}{}", cost_usd.map(|c| format!(" · {c:.4} USD")).unwrap_or_default())}));
            }
            Event::Other(_) => {}
        });
    }

    /// Przyrostowy tekst z protokołu agenta; ten sam wpis jest domykany po item/completed.
    pub fn text(&self, task_id:&str, item_id:&str, text:&str, delta:bool) {
        self.with(task_id,|s| {
            if s.phase!="waiting_approval" {s.phase="thinking".into();}
            if let Some(item)=s.transcript.iter_mut().find(|i|i["stream_id"]==item_id) {
                let next=if delta {format!("{}{text}",item["text"].as_str().unwrap_or_default())}else{text.to_string()};
                // Zachowaj początek i aktualny koniec dłuższej wypowiedzi.
                let clean=crate::store::redact(&next);let chars:Vec<char>=clean.chars().collect();
                item["text"]=if chars.len()>8000 {json!(format!("{}\n…\n{}",chars[..2000].iter().collect::<String>(),chars[chars.len()-6000..].iter().collect::<String>()))}else{json!(clean)};
            }else{s.push(json!({"kind":"text","stream_id":item_id,"text":cut(text,8000)}));}
        });
    }

    /// Faza ustawiana spoza strumienia: czekanie na zgodę i powrót do pracy po decyzji.
    pub fn phase(&self, task_id: &str, phase: &str, note: Option<&str>) {
        self.with(task_id, |s| {
            if !s.running() { return; }
            s.phase = phase.into();
            if let Some(note) = note { s.push(json!({"kind":"info","text":cut(note, 300)})); }
        });
    }

    pub fn finish(&self, task_id: &str, phase: &str, message: &str, cost_usd: Option<f64>) {
        self.with(task_id, |s| {
            s.phase = phase.into(); s.current.clear(); s.message = cut(message, 1000);
            if cost_usd.is_some() { s.cost_usd = cost_usd; }
            s.push(json!({"kind": if phase == "finished" { "info" } else { "error" }, "text": s.message.clone()}));
        });
    }

    pub fn snapshot(&self, selector: Selector, include_raw: bool) -> Option<Value> {
        let map = self.0.lock().ok()?;
        let stream = map.values().filter(|s| match &selector {
            Selector::Task(id) => s.task_id == *id,
            Selector::ToolRun(id) => s.tool_run_id.as_deref() == Some(*id),
            Selector::Conversation(id) => s.conversation_id == *id || s.worker_conversation_id == *id,
        }).max_by_key(|s| s.started_ms)?;
        let mut value = json!({
            "task_id": stream.task_id, "conversation_id": stream.conversation_id, "worker_conversation_id": stream.worker_conversation_id,
            "tool_run_id": stream.tool_run_id, "delegate": stream.delegate, "phase": stream.phase, "running": stream.running(),
            "model": stream.model, "steps": stream.steps, "current": stream.current, "message": stream.message, "cost_usd": stream.cost_usd,
            "started_ms": stream.started_ms, "updated_ms": stream.updated_ms, "now_ms": now_ms(), "raw_total": stream.raw_total,
            "transcript": stream.transcript.iter().collect::<Vec<_>>(),
        });
        if include_raw { value["raw"] = json!(stream.raw.iter().collect::<Vec<_>>()); }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_transcript_names_the_actual_adapter_without_rewriting_agent_messages() {
        let live=Live::default();
        live.link_delegate("CODEX","PARENT","CARD");
        live.start_codex("CODEX","WORKER");
        let codex=live.snapshot(Selector::ToolRun("CARD"),false).unwrap();
        assert_eq!(codex["transcript"][0]["text"],"Uruchamianie Codex…");
        assert_eq!(codex["conversation_id"],"PARENT");
        live.event("CODEX",&Event::Text("Porównuję Codex i Claude Code".into()));
        assert_eq!(live.snapshot(Selector::Task("CODEX"),false).unwrap()["transcript"][1]["text"],"Porównuję Codex i Claude Code");
        live.start("CLAUDE","OTHER");
        assert_eq!(live.snapshot(Selector::Task("CLAUDE"),false).unwrap()["transcript"][0]["text"],"Uruchamianie Claude Code…");
    }

    #[test]
    fn tracks_phases_steps_and_transcript_and_masks_secrets() {
        let live = Live::default();
        live.link_delegate("T", "PARENT", "CARD");
        live.start("T", "WORKER");
        live.raw("T", r#"{"type":"system","subtype":"init","model":"claude-opus-5-5"}"#);
        live.event("T", &Event::Init { session_id: "s".into(), model: "claude-opus-5-5".into(), mcp_connected: true });
        live.event("T", &Event::Text("Sprawdzam kontenery".into()));
        live.event("T", &Event::ToolUse { id: "u1".into(), name: "Bash".into(), input: json!({"command":"docker ps -a"}) });
        let running = live.snapshot(Selector::ToolRun("CARD"), true).unwrap();
        assert_eq!(running["phase"], "tool");
        assert_eq!(running["steps"], 1);
        assert_eq!(running["current"], "Bash docker ps -a");
        assert_eq!(running["conversation_id"], "PARENT");
        assert_eq!(running["worker_conversation_id"], "WORKER");
        assert_eq!(running["raw"].as_array().unwrap().len(), 1);
        live.phase("T", "waiting_approval", Some("Czeka na zgodę: Bash"));
        assert_eq!(live.snapshot(Selector::Conversation("PARENT"), false).unwrap()["phase"], "waiting_approval");
        live.event("T", &Event::ToolResult { tool_use_id: "u1".into(), content: "token cp_abcdefghijklmnopqrstuvwxyz123456".into(), is_error: false });
        live.finish("T", "finished", "Zakończono", Some(0.12));
        let done = live.snapshot(Selector::Task("T"), false).unwrap();
        assert_eq!(done["running"], false);
        assert_eq!(done["cost_usd"], 0.12);
        assert!(done.get("raw").is_none());
        let text = done["transcript"].to_string();
        assert!(text.contains("Sprawdzam kontenery") && text.contains("docker ps -a") && !text.contains("cp_abcdefghijklmnopqrstuvwxyz123456"), "{text}");
        // Faza po zakończeniu się nie zmienia (spóźnione zgody nie wskrzeszają zadania).
        live.phase("T", "tool", None);
        assert_eq!(live.snapshot(Selector::Task("T"), false).unwrap()["phase"], "finished");
    }

    #[test]
    fn raw_buffer_and_stream_count_are_bounded() {
        let live = Live::default();
        for i in 0..(KEEP_STREAMS + 5) { let id = format!("T{i}"); live.start(&id, "C"); live.finish(&id, "finished", "ok", None); }
        assert!(live.0.lock().unwrap().len() <= KEEP_STREAMS);
        live.start("X", "C");
        for i in 0..(RAW_LINES + 50) { live.raw("X", &format!("{{\"n\":{i}}}")); }
        let snap = live.snapshot(Selector::Task("X"), true).unwrap();
        assert_eq!(snap["raw"].as_array().unwrap().len(), RAW_LINES);
        assert_eq!(snap["raw_total"], (RAW_LINES + 50) as u64);
        assert_eq!(snap["raw"][0], "{\"n\":50}");
    }

    #[test]
    fn tool_summary_picks_meaningful_argument() {
        assert_eq!(tool_summary("Edit", &json!({"file_path":"/srv/a.txt","old_string":"x"})), "/srv/a.txt");
        assert_eq!(tool_summary("Grep", &json!({"pattern":"error","path":"/var/log"})), "error w /var/log");
        assert_eq!(tool_summary("Bash", &json!({"command":"echo a\necho b"})), "echo a echo b");
    }
}
