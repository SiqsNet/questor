//! Integracja z lokalnym Claude Code (`claude -p`): ustawienia, proces, parser stream-json, zgody przez MCP.
//! Spec: docs/superpowers/specs/2026-11-12-claude-code-integracja-design.md
use crate::store::AppState;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const MODES: &[&str] = &["manual", "acceptEdits", "plan"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Platform { Auto, Windows, Linux }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub platform: Platform,
    pub binary: String,
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    pub allowed_tools: Vec<String>,
    pub add_dirs: Vec<String>,
    pub max_budget_usd: f64,
    pub timeout_minutes: u64,
    pub system_append: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false, platform: Platform::Auto, binary: String::new(), model: "claude-opus-5-5".into(),
            effort: "high".into(), permission_mode: "manual".into(), allowed_tools: Vec::new(), add_dirs: Vec::new(),
            max_budget_usd: 5.0, timeout_minutes: 30, system_append: String::new(),
        }
    }
}

impl Platform {
    fn key(&self) -> &'static str { match self { Self::Auto => "auto", Self::Windows => "windows", Self::Linux => "linux" } }
    fn parse(value: &str) -> Option<Self> { match value { "auto" => Some(Self::Auto), "windows" => Some(Self::Windows), "linux" => Some(Self::Linux), _ => None } }
    /// Platforma faktycznie używana do ścieżek i sposobu uruchomienia.
    pub fn effective(&self) -> Self {
        match self { Self::Auto => if cfg!(windows) { Self::Windows } else { Self::Linux }, other => other.clone() }
    }
}

const PREFIX: &str = "claude_code.";

pub fn config(state: &AppState) -> Result<Config, String> {
    let rows = state.with_read(|db| {
        let mut stmt = db.prepare("SELECT key,value FROM settings WHERE key LIKE 'claude_code.%'")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    let mut config = Config::default();
    for (key, value) in rows {
        let Some(name) = key.strip_prefix(PREFIX) else { continue };
        match name {
            "enabled" => config.enabled = value == "1",
            "platform" => if let Some(p) = Platform::parse(&value) { config.platform = p },
            "binary" => config.binary = value,
            "model" => config.model = value,
            "effort" => config.effort = value,
            "permission_mode" => config.permission_mode = value,
            "allowed_tools" => config.allowed_tools = serde_json::from_str(&value).unwrap_or_default(),
            "add_dirs" => config.add_dirs = serde_json::from_str(&value).unwrap_or_default(),
            "max_budget_usd" => if let Ok(v) = value.parse() { config.max_budget_usd = v },
            "timeout_minutes" => if let Ok(v) = value.parse() { config.timeout_minutes = v },
            "system_append" => config.system_append = value,
            _ => {}
        }
    }
    Ok(config)
}

fn validate(config: &Config) -> Result<(), String> {
    let model = config.model.trim();
    if model.is_empty() || model.len() > 100 || !model.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.[]".contains(&b)) {
        return Err("Model Claude Code: alias (opus, sonnet, haiku) albo pełna nazwa modelu.".into());
    }
    if !EFFORTS.contains(&config.effort.as_str()) { return Err("Effort: low, medium, high, xhigh albo max.".into()); }
    if !MODES.contains(&config.permission_mode.as_str()) { return Err("Tryb zgód: manual, acceptEdits albo plan.".into()); }
    if !(config.max_budget_usd > 0.0 && config.max_budget_usd <= 1000.0) { return Err("Limit kosztu musi być większy od 0 i nie większy niż 1000 USD.".into()); }
    if !(1..=240).contains(&config.timeout_minutes) { return Err("Limit czasu: od 1 do 240 minut.".into()); }
    if config.allowed_tools.len() > 100 || config.allowed_tools.iter().any(|t| t.is_empty() || t.len() > 200 || t.chars().any(|c| c.is_whitespace() || c.is_control())) {
        return Err("Dozwolone narzędzia: nazwy bez spacji, np. Read Edit Bash(git:*).".into());
    }
    if config.add_dirs.len() > 50 || config.add_dirs.iter().any(|d| d.trim().is_empty() || d.len() > 1024 || d.chars().any(char::is_control) || !std::path::Path::new(d.trim()).is_absolute()) {
        return Err("Dodatkowe foldery: pełne ścieżki, każda w osobnej linii.".into());
    }
    if config.binary.len() > 1024 || config.binary.chars().any(char::is_control) { return Err("Nieprawidłowa ścieżka programu claude.".into()); }
    if config.system_append.chars().count() > 20_000 { return Err("Dopisek do promptu systemowego: do 20 000 znaków.".into()); }
    Ok(())
}

pub fn save_config(state: &AppState, mut config: Config) -> Result<Config, String> {
    config.model = config.model.trim().to_string();
    config.binary = config.binary.trim().to_string();
    config.add_dirs = config.add_dirs.iter().map(|d| d.trim().to_string()).collect();
    validate(&config)?;
    let values: Vec<(&str, String)> = vec![
        ("enabled", if config.enabled { "1" } else { "0" }.into()),
        ("platform", config.platform.key().into()),
        ("binary", config.binary.clone()),
        ("model", config.model.clone()),
        ("effort", config.effort.clone()),
        ("permission_mode", config.permission_mode.clone()),
        ("allowed_tools", serde_json::to_string(&config.allowed_tools).map_err(|e| e.to_string())?),
        ("add_dirs", serde_json::to_string(&config.add_dirs).map_err(|e| e.to_string())?),
        ("max_budget_usd", config.max_budget_usd.to_string()),
        ("timeout_minutes", config.timeout_minutes.to_string()),
        ("system_append", config.system_append.clone()),
    ];
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        for (name, value) in &values {
            tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![format!("{PREFIX}{name}"), value])?;
        }
        tx.commit()
    })?;
    let _ = state.log("info", "settings", "claude_code", "success", None, json!({"enabled": config.enabled, "permission_mode": config.permission_mode, "model": config.model}), "Zapisano ustawienia Claude Code");
    state.changed();
    Ok(config)
}


// ---------- Program i środowisko ----------

use std::{collections::{BTreeMap, HashMap}, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Program `claude`: ścieżka z ustawień albo wyszukiwanie w PATH i w typowych miejscach instalacji.
pub fn resolve_binary(config: &Config) -> Result<PathBuf, String> {
    let explicit = config.binary.trim();
    if !explicit.is_empty() {
        let path = PathBuf::from(explicit);
        return if path.is_file() { Ok(path) } else { Err(format!("Nie znaleziono programu claude: {explicit}. Popraw ścieżkę w Ustawienia → Claude Code.")) };
    }
    let windows = config.platform.effective() == Platform::Windows;
    let names: &[&str] = if windows { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) { for name in names { candidates.push(dir.join(name)); } }
    }
    if let Some(home) = home() {
        candidates.push(home.join(".local").join("bin").join(names[0]));
        candidates.push(home.join(".claude").join("local").join(if windows { "claude.exe" } else { "claude" }));
        if !windows { candidates.push(home.join(".npm-global").join("bin").join("claude")); }
    }
    if windows {
        if let Some(appdata) = std::env::var_os("APPDATA") { candidates.push(PathBuf::from(appdata).join("npm").join("claude.cmd")); }
    } else {
        candidates.extend(["/usr/local/bin/claude", "/usr/bin/claude", "/opt/homebrew/bin/claude"].iter().map(PathBuf::from));
    }
    candidates.into_iter().find(|p| p.is_file())
        .ok_or_else(|| "Nie znaleziono programu claude. Zainstaluj Claude Code i zaloguj się (claude /login) albo podaj ścieżkę w Ustawienia → Claude Code.".into())
}

/// Środowisko procesu budowane od zera: bez kluczy API i sekretów aplikacji.
pub fn environment(config: &Config) -> BTreeMap<String, String> {
    let mut names: Vec<&str> = vec!["PATH", "LANG", "LC_ALL", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy",
        "CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN", "SSH_AUTH_SOCK", "GIT_SSH_COMMAND"];
    if config.platform.effective() == Platform::Windows {
        names.extend(["USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "ProgramData", "ProgramFiles", "ProgramFiles(x86)",
            "SystemRoot", "SystemDrive", "WINDIR", "COMSPEC", "PATHEXT", "TEMP", "TMP", "USERNAME", "USERDOMAIN", "OS", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE"]);
    } else {
        names.extend(["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"]);
    }
    let mut env = BTreeMap::new();
    for name in names {
        if let Ok(value) = std::env::var(name) { env.insert(name.to_string(), value); }
    }
    if !env.contains_key("LANG") && config.platform.effective() == Platform::Linux { env.insert("LANG".into(), "C.UTF-8".into()); }
    env.retain(|key, _| !key.to_ascii_uppercase().starts_with("ANTHROPIC_"));
    env
}

fn base_command(binary: &Path, config: &Config) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(binary);
    command.env_clear().envs(environment(config)).kill_on_drop(true);
    #[cfg(windows)] { command.creation_flags(0x08000000); }
    #[cfg(unix)] { command.process_group(0); }
    command
}

fn kill_tree(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(unix)] unsafe { libc::kill(-(pid as i32), libc::SIGKILL); }
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).creation_flags(0x08000000).output();
    }
}

fn tail(bytes: &[u8], limit: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim();
    let start = trimmed.char_indices().rev().nth(limit).map(|(i, _)| i).unwrap_or(0);
    crate::store::redact(&trimmed[start..])
}

/// Przycisk „Sprawdź”: wersja programu i krótka odpowiedź modelu bez narzędzi.
pub async fn check(state: &AppState) -> Result<Value, String> {
    let config = config(state)?;
    let binary = match resolve_binary(&config) { Ok(b) => b, Err(error) => return Ok(json!({"binary":null,"version":null,"login_ok":false,"model":null,"error":error})) };
    let run = |args: Vec<&str>, secs: u64| {
        let mut command = base_command(&binary, &config);
        command.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        async move { tokio::time::timeout(Duration::from_secs(secs), command.output()).await }
    };
    let version = match run(vec!["--version"], 15).await {
        Ok(Ok(out)) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Ok(Ok(out)) => return Ok(json!({"binary":binary,"version":null,"login_ok":false,"model":null,"error":format!("claude --version: {}", tail(&out.stderr, 300))})),
        Ok(Err(error)) => return Ok(json!({"binary":binary,"version":null,"login_ok":false,"model":null,"error":format!("Nie można uruchomić programu claude: {error}")})),
        Err(_) => return Ok(json!({"binary":binary,"version":null,"login_ok":false,"model":null,"error":"claude --version nie odpowiedział w 15 s."})),
    };
    let ping = run(vec!["-p", "Odpowiedz jednym słowem: pong", "--output-format", "json", "--max-turns", "1", "--tools", "", "--model", config.model.as_str()], 90).await;
    let (login_ok, model, error) = match ping {
        Ok(Ok(out)) => {
            let value: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
            let model = value["modelUsage"].as_object().and_then(|m| m.keys().next().cloned());
            if out.status.success() && value["is_error"] != true { (true, model, None) }
            else { (false, model, Some(format!("Claude Code nie odpowiedział poprawnie: {}", if value["result"].is_string() { crate::store::redact(value["result"].as_str().unwrap_or_default()) } else { tail(&out.stderr, 300) }))) }
        }
        Ok(Err(error)) => (false, None, Some(format!("Nie można uruchomić programu claude: {error}"))),
        Err(_) => (false, None, Some("Claude Code nie odpowiedział w 90 s.".into())),
    };
    let _ = state.log(if login_ok { "info" } else { "warning" }, "claude_code", "check", if login_ok { "success" } else { "error" }, None, json!({"version": version}), "Sprawdzono Claude Code");
    Ok(json!({"binary":binary,"version":version,"login_ok":login_ok,"model":model,"error":error}))
}

// ---------- Zdarzenia stream-json ----------

pub use crate::agent_runtime::{Decision, Event};

fn block_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Jedna linia stdout może zawierać kilka bloków (tekst i wywołania narzędzi), więc wynik to lista zdarzeń.
pub fn parse_line(line: &str) -> Vec<Event> {
    let Ok(value) = serde_json::from_str::<Value>(line.trim()) else { return Vec::new() };
    match (value["type"].as_str(), value["subtype"].as_str()) {
        (Some("system"), Some("init")) => vec![Event::Init {
            session_id: value["session_id"].as_str().unwrap_or_default().to_string(),
            model: value["model"].as_str().unwrap_or_default().to_string(),
            mcp_connected: value["mcp_servers"].as_array().is_some_and(|servers| servers.iter().any(|s| s["name"] == MCP_SERVER && s["status"] == "connected")),
        }],
        (Some("assistant"), _) => value["message"]["content"].as_array().map(|blocks| blocks.iter().filter_map(|block| match block["type"].as_str() {
            Some("text") => block["text"].as_str().filter(|t| !t.trim().is_empty()).map(|t| Event::Text(t.to_string())),
            Some("tool_use") => Some(Event::ToolUse { id: block["id"].as_str().unwrap_or_default().into(), name: block["name"].as_str().unwrap_or_default().into(), input: block["input"].clone() }),
            _ => None,
        }).collect()).unwrap_or_default(),
        (Some("user"), _) => value["message"]["content"].as_array().map(|blocks| blocks.iter().filter(|b| b["type"] == "tool_result").map(|block| Event::ToolResult {
            tool_use_id: block["tool_use_id"].as_str().unwrap_or_default().into(),
            content: block_text(&block["content"]),
            is_error: block["is_error"] == true,
        }).collect()).unwrap_or_default(),
        (Some("result"), subtype) => vec![Event::Result {
            subtype: subtype.unwrap_or("unknown").into(),
            text: value["result"].as_str().unwrap_or_default().into(),
            cost_usd: value["total_cost_usd"].as_f64(),
            num_turns: value["num_turns"].as_i64().unwrap_or(0),
            usage: value["usage"].clone(),
            errors: value["errors"].as_array().map(|e| e.iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect()).unwrap_or_default(),
            session_id: value["session_id"].as_str().map(str::to_string),
        }],
        _ => vec![Event::Other(value)],
    }
}

// ---------- Zgody (narzędzie MCP permission_prompt) ----------


const MAX_CARD: usize = 100_000;

fn permission_reply(decision: &Decision) -> Value {
    let body = match decision {
        Decision::Allow => json!({"behavior":"allow","updatedInput":{}}),
        Decision::Deny(message) => json!({"behavior":"deny","message":message}),
        Decision::Answer(_) => json!({"behavior":"deny","message":"Odpowiedź nie jest zgodą na wykonanie narzędzia."}),
    };
    // Dokładnie jeden blok tekstowy, bez structuredContent (wymóg Claude Code).
    json!({"content":[{"type":"text","text":body.to_string()}]})
}

pub fn is_tool_card(state: &AppState, id: &str) -> Result<bool,String> { crate::agent_runtime::is_tool_card(state,id) }
pub async fn permission_prompt(state: Arc<AppState>, task: &str, raw: Value) -> Result<Value,String> {
    if !state.claude_code.active(task) {return Err("Zadanie Claude Code nie jest aktywne.".into());}
    Ok(permission_reply(&crate::agent_runtime::permission(state,task,"claude_code",raw).await?))
}
pub fn decide(state: &AppState, id: &str, decision: Decision) -> Result<(),String> {crate::agent_runtime::decide(state,id,decision)}
pub fn interrupt_pending(state: &AppState, task: &str) {crate::agent_runtime::interrupt_pending(state,task)}

// ---------- Dostawca rozmowy ----------

fn result_error(outcome: &Outcome) -> String {
    let detail = outcome.errors.iter().map(|e| crate::store::redact(e)).collect::<Vec<_>>().join("; ");
    match outcome.subtype.as_str() {
        "error_max_budget_usd" => "Claude Code przekroczył limit kosztu na wiadomość. Zwiększ go w Ustawienia → Claude Code albo zawęź zadanie.".into(),
        "error_max_turns" => "Claude Code osiągnął limit kroków. Napisz „kontynuuj”, aby wznowić pracę w tej samej sesji.".into(),
        "error_during_execution" => format!("Claude Code przerwał pracę z błędem{}", if detail.is_empty() { ".".into() } else { format!(": {detail}") }),
        other => format!("Claude Code zakończył pracę ze statusem {other}{}", if detail.is_empty() { ".".into() } else { format!(": {detail}") }),
    }
}

/// Jedna wiadomość w rozmowie z dostawcą `claude_code`: proces z `--resume`, wpisy asystenta, wyniki narzędzi na kartach, koszt w api_usage.
pub async fn chat_turn(state: Arc<AppState>, conv: &str, task_id: &str, prompt: &str, images: &[crate::images::ImageInput], cancel: Arc<AtomicBool>) -> Result<(), String> {
    let config = config(&state)?;
    if !config.enabled { return Err("Włącz integrację z Claude Code w Ustawienia → Claude Code.".into()); }
    let (cwd, resume) = state.with_read(|db| db.query_row("SELECT working_directory,claude_session_id FROM conversations WHERE id=?1", [conv], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))))?;
    let cwd = PathBuf::from(cwd.trim());
    if cwd.as_os_str().is_empty() || !cwd.is_dir() { return Err("Wybierz istniejący folder roboczy dla Claude Code.".into()); }
    let handoff = crate::agent_runtime::handoff(&state,conv,"claude_code")?;
    let prompt_with_context = if handoff.is_empty() {prompt.to_string()} else {format!("{handoff}\n\n{prompt}")};
    let prompt = prompt_with_context.as_str();
    let content = if images.is_empty() { json!(prompt) } else {
        let mut blocks = vec![json!({"type":"text","text":prompt})];
        blocks.extend(images.iter().map(|i| json!({"type":"image","source":{"type":"base64","media_type":i.mime,"data":i.data}})));
        Value::Array(blocks)
    };
    let exe = std::env::current_exe().map_err(|e| format!("Nie można ustalić ścieżki aplikacji: {e}"))?;
    // Skille i referencje użytkownika pasujące do wiadomości trafiają do dopisku systemowego tej tury.
    let mut config = config;
    let knowledge = crate::knowledge::for_turn_tools(&state, conv, prompt, "claude_code", true)?;
    if !knowledge.is_empty() { config.system_append = if config.system_append.trim().is_empty() { knowledge } else { format!("{}\n\n{knowledge}", config.system_append) }; }
    let request_id = crate::store::id();
    crate::usage::start(&state, &request_id, Some(conv), "claude_code_chat")?;
    let timeout = Duration::from_secs(config.timeout_minutes * 60);
    let launch = Launch { task_id: task_id.to_string(), cwd, content, resume, exe, config, timeout, plain: false };
    state.claude_code.live.start(task_id, conv);
    let model = Arc::new(Mutex::new(String::new()));
    let last_text = Arc::new(Mutex::new(String::new()));
    let (st, c, t, m, lt) = (state.clone(), conv.to_string(), task_id.to_string(), model.clone(), last_text.clone());
    let on_event: OnEvent = Box::new(move |event| {
        match event {
            Event::Init { session_id, model, .. } => {
                *m.lock().map_err(|_| "Blokada modelu")? = model.clone();
                if !session_id.is_empty() { st.with_db(|db| db.execute("UPDATE conversations SET claude_session_id=?2 WHERE id=?1", params![c, session_id]))?; }
                let _ = crate::task_events::publish(&st, &t, Some(&c), "claude_code.init", "running", json!({"model": model}));
            }
            Event::Text(text) => {
                let model = m.lock().map_err(|_| "Blokada modelu")?.clone();
                st.append_provider(&c, "assistant", text, "success", Some("claude_code"), Some(&model).filter(|m| !m.is_empty()).map(String::as_str))?;
                *lt.lock().map_err(|_| "Blokada tekstu")? = text.clone();
                let _ = crate::task_events::publish(&st, &t, Some(&c), "claude_code.text", "running", json!({"text": crate::claude_code_live::cut(text, 300)}));
            }
            Event::ToolUse { name, input, .. } => { let _ = crate::task_events::publish(&st, &t, Some(&c), "claude_code.tool_use", "running", json!({"tool": name, "summary": crate::claude_code_live::tool_summary(name, input)})); }
            Event::ToolResult { tool_use_id, content, is_error } => {
                let mut output = crate::store::redact(content);
                if output.len() > MAX_CARD { let cut = output.char_indices().map(|(i, _)| i).take_while(|i| *i <= MAX_CARD).last().unwrap_or(0); output.truncate(cut); }
                st.with_db(|db| db.execute("UPDATE tool_runs SET status=?3,stdout=?4 WHERE conversation_id=?1 AND external_id=?2 AND kind='claude_code_tool' AND status='running'",
                    params![c, tool_use_id, if *is_error { "error" } else { "success" }, output]))?;
                let _ = crate::task_events::publish(&st, &t, Some(&c), "claude_code.tool_result", if *is_error { "failed" } else { "running" }, json!({"ok": !is_error, "text": crate::claude_code_live::cut(content, 200)}));
                st.changed();
            }
            _ => {}
        }
        Ok(())
    });
    match run(state.clone(), launch, cancel.clone(), on_event).await {
        Ok(outcome) => {
            let model_name = model.lock().map(|m| m.clone()).unwrap_or_default();
            if let Some(session) = &outcome.session_id { state.with_db(|db| db.execute("UPDATE conversations SET claude_session_id=?2 WHERE id=?1", params![conv, session]))?; }
            let ok = outcome.subtype == "success";
            let _ = crate::usage::finish(&state, &request_id, if ok { "success" } else { "error" }, Some(&json!({"usage": outcome.usage, "cost_usd": outcome.cost_usd, "model": model_name})));
            let _ = state.log(if ok { "info" } else { "warning" }, "claude_code", "turn", if ok { "success" } else { "error" }, Some(conv),
                json!({"task_id": task_id, "session_id": outcome.session_id, "num_turns": outcome.num_turns, "cost_usd": outcome.cost_usd, "subtype": outcome.subtype}), "Zakończono turę Claude Code");
            let _ = crate::task_events::publish(&state, task_id, Some(conv), "claude_code.result", if ok { "completed" } else { "failed" }, json!({"subtype": outcome.subtype, "num_turns": outcome.num_turns, "cost_usd": outcome.cost_usd}));
            if !ok { let error = result_error(&outcome); state.claude_code.live.finish(task_id, "error", &error, outcome.cost_usd); return Err(error); }
            state.claude_code.live.finish(task_id, "finished", &format!("Zakończono · tur: {}", outcome.num_turns), outcome.cost_usd);
            let already = last_text.lock().map(|t| t.trim() == outcome.text.trim()).unwrap_or(false);
            if !outcome.text.trim().is_empty() && !already {
                state.append_provider(conv, "assistant", &outcome.text, "success", Some("claude_code"), Some(&model_name).filter(|m| !m.is_empty()).map(String::as_str))?;
            }
            Ok(())
        }
        Err(error) => {
            let cancelled = cancel.load(Ordering::SeqCst);
            let _ = crate::usage::finish(&state, &request_id, if cancelled { "cancelled" } else { "error" }, None);
            state.claude_code.live.finish(task_id, if cancelled { "cancelled" } else { "error" }, if cancelled { "Zatrzymano pracę Claude Code." } else { &error }, None);
            Err(error)
        }
    }
}

/// Jedno pytanie do Claude Code bez narzędzi i bez MCP (moderator, uczestnik albo autor wyniku debaty).
/// Koszt trafia do api_usage z celem `purpose`. Zwraca tekst wyniku i koszt.
pub async fn ask_plain(state: Arc<AppState>, conv: &str, purpose: &str, system: &str, prompt: &str, cancel: Arc<AtomicBool>) -> Result<(String, Option<f64>), String> {
    let config = config(&state)?;
    if !config.enabled { return Err("Integracja Claude Code jest wyłączona.".into()); }
    // Pusty katalog roboczy: bez CLAUDE.md i ustawień projektu z folderów użytkownika.
    let workdir = tempfile::tempdir().map_err(|_| "Nie można przygotować katalogu dla Claude Code.")?;
    let cwd = workdir.path().to_path_buf();
    let exe = std::env::current_exe().map_err(|e| format!("Nie można ustalić ścieżki aplikacji: {e}"))?;
    let task_id = crate::store::id();
    let request_id = crate::store::id();
    let timeout = crate::reliability::remaining(Duration::from_secs(config.timeout_minutes.clamp(1, 10) * 60));
    if timeout.is_zero() {return Err("[TASK_TIMEOUT] Wyczerpano wspólny czas odpowiedzi uczestnika debaty".into());}
    crate::usage::start(&state, &request_id, Some(conv), purpose)?;
    let launch = Launch { task_id, cwd, content: json!(format!("{system}\n\n{prompt}")), resume: None, exe, config, timeout, plain: true };
    match run(state.clone(), launch, cancel.clone(), Box::new(|_| Ok(()))).await {
        Ok(outcome) => {
            let ok = outcome.subtype == "success" && !outcome.text.trim().is_empty();
            let _ = crate::usage::finish(&state, &request_id, if ok { "success" } else { "error" }, Some(&json!({"usage": outcome.usage, "cost_usd": outcome.cost_usd, "model": outcome.model})));
            if !ok { return Err(if outcome.subtype == "success" { "Claude Code zwrócił pustą odpowiedź.".into() } else { result_error(&outcome) }); }
            Ok((outcome.text, outcome.cost_usd))
        }
        Err(error) => {
            let _ = crate::usage::finish(&state, &request_id, if cancel.load(Ordering::SeqCst) { "cancelled" } else { "error" }, None);
            Err(error)
        }
    }
}

// ---------- Proces ----------

pub const MCP_SERVER: &str = "quaestor";
pub const PERMISSION_TOOL: &str = "mcp__quaestor__permission_prompt";
pub const MAX_PARALLEL: usize = 2;

pub struct Launch {
    pub task_id: String,
    pub cwd: PathBuf,
    /// Treść pierwszej wiadomości: string albo bloki (tekst, obrazy).
    pub content: Value,
    pub resume: Option<String>,
    /// Program aplikacji uruchamiany przez Claude Code jako serwer MCP zgód (`EXE --mcp --permission-task <id>`).
    pub exe: PathBuf,
    pub config: Config,
    pub timeout: Duration,
    /// Tryb bez narzędzi i bez serwera MCP (moderator/uczestnik debaty): `--tools "" --max-turns 1`.
    pub plain: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome { pub session_id: Option<String>, pub model: String, pub text: String, pub cost_usd: Option<f64>, pub num_turns: i64, pub subtype: String, pub errors: Vec<String>, pub usage: Value }

struct SessionHandle { input: tokio::sync::mpsc::UnboundedSender<String> }

#[derive(Default)]
pub struct Sessions { inner: Mutex<HashMap<String, SessionHandle>>,
    /// Podgląd na żywo (faza, transkrypt, surowy stream-json) dla GUI.
    pub live: crate::claude_code_live::Live }

pub fn user_line(content: &Value) -> String {
    json!({"type":"user","message":{"role":"user","content":content}}).to_string() + "\n"
}

impl Sessions {
    pub fn steer(&self, task_id: &str, content: Value) -> Result<(), String> {
        let sessions = self.inner.lock().map_err(|_| "Blokada sesji Claude Code")?;
        let session = sessions.get(task_id).ok_or("To zadanie Claude Code już się zakończyło.")?;
        session.input.send(user_line(&content)).map_err(|_| "Claude Code nie przyjmuje już wiadomości.".to_string())
    }
    pub fn active(&self, task_id: &str) -> bool { self.inner.lock().is_ok_and(|s| s.contains_key(task_id)) }
    #[cfg(test)]
    pub fn active_count(&self) -> usize { self.inner.lock().map(|s| s.len()).unwrap_or(0) }
}

struct Registration<'a> { sessions: &'a Sessions, task_id: String }
impl Drop for Registration<'_> {
    fn drop(&mut self) { if let Ok(mut s) = self.sessions.inner.lock() { s.remove(&self.task_id); } }
}

/// Argumenty `claude -p` (bez programu). Pliki konfiguracji MCP i dopisku przekazywane jako ścieżki: bez cytowania JSON w wierszu poleceń.
pub fn build_args(launch: &Launch, mcp_config: &Path, append_file: Option<&Path>) -> Vec<String> {
    let config = &launch.config;
    if launch.plain {
        // Bez narzędzi, bez MCP i bez zgód: jedna odpowiedź tekstowa.
        // Izolacja od konfiguracji użytkownika: pusta konfiguracja MCP (--strict-mcp-config) i tylko ustawienia projektu
        // (pusty katalog roboczy), więc bez hooków, serwerów MCP i reguł zgód z ~/.claude.
        let mcp = mcp_config.to_string_lossy().to_string();
        return ["-p", "--output-format", "stream-json", "--input-format", "stream-json", "--verbose", "--model", config.model.as_str(), "--effort", config.effort.as_str(),
            "--tools", "", "--max-turns", "1", "--strict-mcp-config", "--mcp-config", mcp.as_str(), "--setting-sources", "project", "--disable-slash-commands",
            "--max-budget-usd", &format!("{}", config.max_budget_usd)].iter().map(|s| s.to_string()).collect();
    }
    let mut args: Vec<String> = ["-p", "--output-format", "stream-json", "--input-format", "stream-json", "--verbose",
        "--permission-mode", config.permission_mode.as_str(), "--permission-prompts", "host",
        "--permission-prompt-tool", PERMISSION_TOOL, "--strict-mcp-config", "--model", config.model.as_str(), "--effort", config.effort.as_str()]
        .iter().map(|s| s.to_string()).collect();
    args.push("--mcp-config".into()); args.push(mcp_config.to_string_lossy().into());
    args.push("--max-budget-usd".into()); args.push(format!("{}", config.max_budget_usd));
    if !config.allowed_tools.is_empty() { args.push("--allowedTools".into()); args.extend(config.allowed_tools.iter().cloned()); }
    for dir in &config.add_dirs { args.push("--add-dir".into()); args.push(dir.clone()); }
    if let Some(file) = append_file { args.push("--append-system-prompt-file".into()); args.push(file.to_string_lossy().into()); }
    if let Some(session) = &launch.resume { args.push("--resume".into()); args.push(session.clone()); }
    args
}

pub type OnEvent = Box<dyn FnMut(&Event) -> Result<(), String> + Send>;

pub async fn run(state: Arc<AppState>, launch: Launch, cancel: Arc<AtomicBool>, mut on_event: OnEvent) -> Result<Outcome, String> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    if !launch.cwd.is_dir() { return Err("Folder roboczy Claude Code nie istnieje.".into()); }
    let binary = resolve_binary(&launch.config)?;
    let (input, mut queue) = tokio::sync::mpsc::unbounded_channel::<String>();
    {
        let mut sessions = state.claude_code.inner.lock().map_err(|_| "Blokada sesji Claude Code")?;
        if sessions.len() >= MAX_PARALLEL { return Err(format!("Działa już {MAX_PARALLEL} zadań Claude Code. Poczekaj na zakończenie jednego.")); }
        if sessions.contains_key(&launch.task_id) { return Err("To zadanie Claude Code już działa.".into()); }
        sessions.insert(launch.task_id.clone(), SessionHandle { input: input.clone() });
    }
    let _registration = Registration { sessions: &state.claude_code, task_id: launch.task_id.clone() };
    let files = tempfile::tempdir().map_err(|_| "Nie można przygotować plików konfiguracji Claude Code.")?;
    let mcp_path = files.path().join("mcp.json");
    let mcp = if launch.plain { json!({"mcpServers":{}}) } else { json!({"mcpServers":{MCP_SERVER:{"command":launch.exe,"args":["--mcp","--permission-task",launch.task_id]}}}) };
    std::fs::write(&mcp_path, mcp.to_string()).map_err(|_| "Nie można zapisać konfiguracji MCP dla Claude Code.")?;
    // Dopisek zawsze zawiera opis narzędzi SSH aplikacji, a po nim dopisek użytkownika z ustawień (poza trybem bez narzędzi).
    let append_path = (!launch.plain).then(|| files.path().join("append.txt"));
    let append_text = if launch.config.system_append.trim().is_empty() { crate::claude_code_tools::PROMPT_NOTE.to_string() } else { format!("{}\n\n{}", crate::claude_code_tools::PROMPT_NOTE, launch.config.system_append) };
    if let Some(path) = &append_path { std::fs::write(path, format!("{}\n{}",append_text,crate::library::NOTE)).map_err(|_| "Nie można zapisać dopisku do promptu.")?; }

    let mut command = base_command(&binary, &launch.config);
    command.args(build_args(&launch, &mcp_path, append_path.as_deref())).current_dir(&launch.cwd)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    // ETXTBSY (26): plik programu chwilowo otwarty do zapisu w innym wątku (np. świeżo zainstalowany); ponów krótko.
    let mut attempt = 0;
    let mut child = loop {
        match command.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && attempt < 10 => { attempt += 1; tokio::time::sleep(Duration::from_millis(50)).await; }
            result => break result.map_err(|e| format!("Nie można uruchomić Claude Code ({}): {e}", binary.display()))?,
        }
    };
    let pid = child.id();
    let mut stdin = child.stdin.take().ok_or("Brak wejścia procesu Claude Code.")?;
    let stdout = child.stdout.take().ok_or("Brak wyjścia procesu Claude Code.")?;
    let mut stderr = child.stderr.take().ok_or("Brak wyjścia błędów Claude Code.")?;
    input.send(user_line(&launch.content)).map_err(|_| "Nie można przekazać wiadomości do Claude Code.")?;
    drop(input);
    let writer = tokio::spawn(async move {
        while let Some(line) = queue.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() { break; }
        }
    });
    let stderr_task = tokio::spawn(async move { let mut buf = Vec::new(); let _ = (&mut stderr).take(64 * 1024).read_to_end(&mut buf).await; buf });

    let deadline = tokio::time::Instant::now() + launch.timeout;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut outcome = Outcome::default();
    let mut finished = false;
    let mut failure: Option<String> = None;
    loop {
        let next = tokio::select! {
            line = lines.next_line() => line,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                if cancel.load(Ordering::SeqCst) { failure = Some("Anulowano zadanie Claude Code.".into()); break; }
                if tokio::time::Instant::now() >= deadline { failure = Some(format!("[CLAUDE_CODE_TIMEOUT] Claude Code nie zakończył pracy w {} min.", launch.timeout.as_secs().div_ceil(60))); break; }
                continue;
            }
        };
        let Ok(Some(line)) = next else { break };
        state.claude_code.live.raw(&launch.task_id, &line);
        for event in parse_line(&line) {
            state.claude_code.live.event(&launch.task_id, &event);
            match &event {
                Event::Init { session_id, model, mcp_connected } => {
                    outcome.session_id = Some(session_id.clone()).filter(|s| !s.is_empty());
                    outcome.model = model.clone();
                    if !mcp_connected && launch.config.permission_mode != "plan" && !launch.plain {
                        failure = Some("[CLAUDE_CODE_MCP] Claude Code nie połączył się z aplikacją, więc nie mógłby prosić o zgody. Zadanie przerwano.".into());
                    }
                }
                Event::Result { subtype, text, cost_usd, num_turns, usage, errors, session_id } => {
                    outcome.subtype = subtype.clone(); outcome.text = text.clone(); outcome.cost_usd = *cost_usd;
                    outcome.num_turns = *num_turns; outcome.usage = usage.clone(); outcome.errors = errors.clone();
                    if session_id.is_some() { outcome.session_id = session_id.clone(); }
                    finished = true;
                }
                _ => {}
            }
            if failure.is_some() { break; }
            if let Err(error) = on_event(&event) { failure = Some(error); break; }
        }
        if failure.is_some() || finished { break; }
    }
    // Koniec: zamknij wejście (koniec rozmowy), daj procesowi chwilę, potem zabij drzewo procesów.
    if let Ok(mut sessions) = state.claude_code.inner.lock() { sessions.remove(&launch.task_id); }
    interrupt_pending(&state, &launch.task_id);
    writer.abort();
    if failure.is_some() { kill_tree(pid); }
    let exited = tokio::time::timeout(Duration::from_secs(if failure.is_some() { 2 } else { 10 }), child.wait()).await;
    if exited.is_err() { kill_tree(pid); let _ = child.kill().await; }
    kill_tree(pid);
    let stderr = stderr_task.await.unwrap_or_default();
    if let Some(error) = failure { return Err(error); }
    if !finished {
        let detail = tail(&stderr, 500);
        return Err(if detail.is_empty() { "Claude Code zakończył się bez wyniku.".into() } else { format!("Claude Code zakończył się bez wyniku: {detail}") });
    }
    Ok(outcome)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("test.sqlite3")).unwrap();
        (dir, state)
    }

    #[test]
    fn config_roundtrip_and_validation() {
        let (_dir, state) = state();
        assert_eq!(config(&state).unwrap(), Config::default());
        let dir = std::env::temp_dir().to_string_lossy().to_string();
        let saved = save_config(&state, Config { enabled: true, model: "sonnet".into(), effort: "xhigh".into(), add_dirs: vec![dir.clone()], ..Config::default() }).unwrap();
        let read = config(&state).unwrap();
        assert_eq!(read, saved);
        assert!(read.enabled);
        assert_eq!((read.model.as_str(), read.effort.as_str()), ("sonnet", "xhigh"));
        assert_eq!(read.add_dirs, vec![dir]);
        for bad in [
            Config { effort: "turbo".into(), ..Config::default() },
            Config { permission_mode: "bypassPermissions".into(), ..Config::default() },
            Config { max_budget_usd: 0.0, ..Config::default() },
            Config { timeout_minutes: 0, ..Config::default() },
            Config { timeout_minutes: 241, ..Config::default() },
            Config { allowed_tools: vec!["Bash rm".into()], ..Config::default() },
            Config { add_dirs: vec!["relative/dir".into()], ..Config::default() },
        ] {
            assert!(save_config(&state, bad.clone()).is_err(), "{bad:?}");
        }
    }

    // ---------- testy procesu: atrapa programu claude (skrypt sh) ----------
    #[cfg(unix)]
    pub(crate) fn fake_claude(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    pub(crate) fn launch(dir: &Path, binary: &Path, timeout: Duration) -> Launch {
        Launch { task_id: crate::store::id(), cwd: dir.to_path_buf(), content: json!("Zrób to"), resume: None, exe: PathBuf::from("/bin/true"),
            config: Config { enabled: true, binary: binary.to_string_lossy().into(), ..Config::default() }, timeout, plain: false }
    }

    pub(crate) const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-opus-5-5","mcp_servers":[{"name":"quaestor","status":"connected"}]}"#;
    pub(crate) const RESULT: &str = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"total_cost_usd":0.01,"session_id":"s1","result":"Gotowe","usage":{"input_tokens":10,"output_tokens":5}}"#;

    #[test]
    fn parser_maps_init_assistant_user_result_and_ignores_unknown() {
        assert_eq!(parse_line(INIT), vec![Event::Init { session_id: "s1".into(), model: "claude-opus-5-5".into(), mcp_connected: true }]);
        let assistant = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Sprawdzam"},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#;
        assert_eq!(parse_line(assistant), vec![Event::Text("Sprawdzam".into()), Event::ToolUse { id: "t1".into(), name: "Bash".into(), input: json!({"command":"ls"}) }]);
        let user = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"a.txt"}],"is_error":false}]}}"#;
        assert_eq!(parse_line(user), vec![Event::ToolResult { tool_use_id: "t1".into(), content: "a.txt".into(), is_error: false }]);
        match &parse_line(RESULT)[0] { Event::Result { subtype, text, cost_usd, num_turns, .. } => { assert_eq!((subtype.as_str(), text.as_str(), *cost_usd, *num_turns), ("success", "Gotowe", Some(0.01), 2)); } other => panic!("{other:?}") }
        assert!(matches!(parse_line(r#"{"type":"rate_limit_event"}"#)[0], Event::Other(_)));
        assert!(parse_line("nie json").is_empty());
        let failed = INIT.replace("connected", "failed");
        assert_eq!(parse_line(&failed), vec![Event::Init { session_id: "s1".into(), model: "claude-opus-5-5".into(), mcp_connected: false }]);
    }

    #[test]
    fn environment_never_leaks_api_keys() {
        std::env::set_var("ANTHROPIC_API_KEY", "sk-ant-fixture");
        let env = environment(&Config::default());
        assert!(env.keys().all(|k| !k.to_ascii_uppercase().starts_with("ANTHROPIC_")));
        assert!(env.contains_key("PATH"));
    }

    #[test]
    fn resolve_binary_prefers_explicit_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("claude-bin");
        std::fs::write(&file, "").unwrap();
        assert_eq!(resolve_binary(&Config { binary: file.to_string_lossy().into(), ..Config::default() }).unwrap(), file);
        let missing = resolve_binary(&Config { binary: dir.path().join("brak").to_string_lossy().into(), ..Config::default() }).unwrap_err();
        assert!(missing.contains("Nie znaleziono programu claude"), "{missing}");
    }

    #[test]
    fn build_args_never_bypass_permissions_and_include_resume() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = Launch { task_id: "t".into(), cwd: dir.path().into(), content: json!("x"), resume: Some("s9".into()), exe: "/bin/true".into(),
            config: Config { allowed_tools: vec!["Read".into(), "Bash(git:*)".into()], add_dirs: vec!["/srv".into()], ..Config::default() }, timeout: Duration::from_secs(5), plain: false };
        let args = build_args(&l, Path::new("/tmp/mcp.json"), None).join(" ");
        assert!(args.contains("--permission-prompt-tool mcp__quaestor__permission_prompt"));
        assert!(args.contains("--permission-mode manual") && args.contains("--resume s9") && args.contains("--allowedTools Read Bash(git:*)") && args.contains("--add-dir /srv"));
        assert!(!args.contains("bypass") && !args.contains("dangerously") && !args.contains("--permission-prompts none"));
        l.resume = None;
        assert!(!build_args(&l, Path::new("/tmp/mcp.json"), None).contains(&"--resume".to_string()));
    }

    #[test]
    fn plain_launch_has_no_tools_and_no_mcp() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launch(dir.path(), Path::new("/bin/true"), Duration::from_secs(5));
        l.plain = true;
        let args = build_args(&l, Path::new("/tmp/mcp.json"), Some(Path::new("/tmp/append.txt")));
        let pos = args.iter().position(|a| a == "--tools").expect("--tools");
        assert_eq!(args[pos + 1], "");
        assert!(args.windows(2).any(|w| w[0] == "--max-turns" && w[1] == "1"));
        for banned in ["--permission-prompt-tool", "--permission-mode", "--append-system-prompt-file", "--allowedTools", "--add-dir", "--resume"] {
            assert!(!args.iter().any(|a| a == banned), "{banned}: {args:?}");
        }
        // Izolacja od konfiguracji użytkownika: tylko pusta konfiguracja MCP i bez ustawień `user` (hooki, MCP, zgody).
        assert!(args.iter().any(|a| a == "--strict-mcp-config"), "{args:?}");
        assert!(args.windows(2).any(|w| w[0] == "--mcp-config" && w[1] == "/tmp/mcp.json"), "{args:?}");
        assert!(args.windows(2).any(|w| w[0] == "--setting-sources" && w[1] == "project"), "{args:?}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ask_plain_returns_result_and_cost() {
        let (dir, state) = state();
        let init = r#"{"type":"system","subtype":"init","session_id":"p1","model":"claude-opus-5-5","mcp_servers":[]}"#;
        let result = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1,"total_cost_usd":0.01,"session_id":"p1","result":"ODPOWIEDŹ","usage":{"input_tokens":3,"output_tokens":2}}"#;
        let bin = fake_claude(dir.path(), &format!("echo \"$@\" > '{}'\nread line\necho '{init}'\necho '{result}'", dir.path().join("args.txt").display()));
        save_config(&state, Config { enabled: true, binary: bin.to_string_lossy().into(), ..Config::default() }).unwrap();
        let state = Arc::new(state);
        let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
        let answer = ask_plain(state.clone(), &conv, "claude_code_debate_moderator", "SYSTEM", "PROMPT", Arc::new(AtomicBool::new(false))).await.unwrap();
        assert_eq!(answer, ("ODPOWIEDŹ".to_string(), Some(0.01)));
        let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        assert!(args.contains("--tools") && args.contains("--strict-mcp-config") && args.contains("--setting-sources project") && !args.contains("--permission-prompt-tool"), "{args}");
        let purpose: String = state.with_db(|db| db.query_row("SELECT purpose FROM api_usage", [], |r| r.get(0))).unwrap();
        assert_eq!(purpose, "claude_code_debate_moderator");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_returns_outcome_with_session_cost_and_text() {
        let (dir, state) = state();
        let state = Arc::new(state);
        let bin = fake_claude(dir.path(), &format!("read line\necho '{INIT}'\necho '{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"Pracuję\"}}]}}}}'\necho '{RESULT}'"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let outcome = run(state.clone(), launch(dir.path(), &bin, Duration::from_secs(10)), Arc::new(AtomicBool::new(false)),
            Box::new(move |e| { sink.lock().unwrap().push(e.clone()); Ok(()) })).await.unwrap();
        assert_eq!((outcome.text.as_str(), outcome.session_id.as_deref(), outcome.cost_usd, outcome.num_turns, outcome.subtype.as_str()), ("Gotowe", Some("s1"), Some(0.01), 2, "success"));
        assert!(seen.lock().unwrap().contains(&Event::Text("Pracuję".into())));
        assert_eq!(state.claude_code.active_count(), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_fails_when_mcp_not_connected() {
        let (dir, state) = state();
        let bin = fake_claude(dir.path(), &format!("read line\necho '{}'\nsleep 30", INIT.replace("connected", "failed")));
        let started = std::time::Instant::now();
        let error = run(Arc::new(state), launch(dir.path(), &bin, Duration::from_secs(20)), Arc::new(AtomicBool::new(false)), Box::new(|_| Ok(()))).await.unwrap_err();
        assert!(error.contains("[CLAUDE_CODE_MCP]"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10), "proces powinien zostać zabity");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_times_out_and_kills() {
        let (dir, state) = state();
        let bin = fake_claude(dir.path(), "read line\nsleep 30");
        let started = std::time::Instant::now();
        let error = run(Arc::new(state), launch(dir.path(), &bin, Duration::from_secs(1)), Arc::new(AtomicBool::new(false)), Box::new(|_| Ok(()))).await.unwrap_err();
        assert!(error.contains("[CLAUDE_CODE_TIMEOUT]"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(8));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn steer_writes_a_line_to_stdin_and_missing_result_is_an_error() {
        let (dir, state) = state();
        let state = Arc::new(state);
        // Atrapa: odczyt pierwszej linii, init, potem echo drugiej linii stdin jako zdarzenie i wynik.
        let bin = fake_claude(dir.path(), &format!("read first\necho '{INIT}'\nread second\necho \"{{\\\"type\\\":\\\"echo\\\",\\\"line\\\":$second}}\"\necho '{RESULT}'"));
        let l = launch(dir.path(), &bin, Duration::from_secs(10));
        let task = l.task_id.clone();
        let steer_state = state.clone();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let outcome = run(state.clone(), l, Arc::new(AtomicBool::new(false)), Box::new(move |e| {
            if matches!(e, Event::Init { .. }) { steer_state.claude_code.steer(&task, json!("korekta")).unwrap(); }
            sink.lock().unwrap().push(e.clone()); Ok(())
        })).await.unwrap();
        assert_eq!(outcome.subtype, "success");
        assert!(seen.lock().unwrap().iter().any(|e| matches!(e, Event::Other(v) if v["line"]["message"]["content"] == "korekta")));
        let bin = fake_claude(dir.path(), "read line\necho 'Not logged in' 1>&2");
        let error = run(state, launch(dir.path(), &bin, Duration::from_secs(10)), Arc::new(AtomicBool::new(false)), Box::new(|_| Ok(()))).await.unwrap_err();
        assert!(error.contains("Not logged in"), "{error}");
    }


    /// Zadanie Claude Code w trakcie (wpis runtime_tasks + zarejestrowana sesja), bez prawdziwego procesu.
    fn active_task(state: &AppState) -> (String, String) {
        let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
        let task = crate::store::id();
        state.with_db(|db| db.execute("INSERT INTO runtime_tasks(id,conversation_id,mode,title,status,created_at,updated_at) VALUES(?1,?2,'foreground','t','running','x','x')", params![task, conv])).unwrap();
        let (input, _rx) = tokio::sync::mpsc::unbounded_channel();
        state.claude_code.inner.lock().unwrap().insert(task.clone(), SessionHandle { input });
        (conv, task)
    }

    fn card(state: &AppState, conv: &str) -> (String, String) {
        state.with_db(|db| db.query_row("SELECT id,status FROM tool_runs WHERE conversation_id=?1 AND kind='claude_code_tool' ORDER BY rowid DESC LIMIT 1", [conv], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap()
    }

    async fn wait_card(state: &AppState, conv: &str) -> String {
        for _ in 0..100 { if let Ok((id, status)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| card(state, conv))) { if status == "pending_approval" { return id; } } tokio::time::sleep(Duration::from_millis(10)).await; }
        panic!("brak karty zgody");
    }

    fn reply(value: &Value) -> Value {
        let blocks = value["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 1);
        assert!(value.get("structuredContent").is_none());
        serde_json::from_str(blocks[0]["text"].as_str().unwrap()).unwrap()
    }

    #[tokio::test]
    async fn permission_prompt_creates_card_and_waits_for_allow() {
        let (_dir, state) = state(); let state = Arc::new(state);
        let (conv, task) = active_task(&state);
        let ask = tokio::spawn({ let state = state.clone(); let task = task.clone(); async move {
            permission_prompt(state, &task, json!({"tool_name":"Bash","input":{"command":"ls"},"tool_use_id":"toolu_1"})).await } });
        let id = wait_card(&state, &conv).await;
        assert!(is_tool_card(&state, &id).unwrap());
        decide(&state, &id, Decision::Allow).unwrap();
        let body = reply(&ask.await.unwrap().unwrap());
        assert_eq!(body, json!({"behavior":"allow","updatedInput":{}}));
        assert_eq!(card(&state, &conv).1, "running");
        assert_eq!(state.with_db(|db| db.query_row("SELECT external_id FROM tool_runs WHERE id=?1", [&id], |r| r.get::<_, String>(0))).unwrap(), "toolu_1");
    }

    #[tokio::test]
    async fn permission_prompt_deny_returns_message() {
        let (_dir, state) = state(); let state = Arc::new(state);
        let (conv, task) = active_task(&state);
        let ask = tokio::spawn({ let state = state.clone(); let task = task.clone(); async move { permission_prompt(state, &task, json!({"tool_name":"Write","input":{}})).await } });
        let id = wait_card(&state, &conv).await;
        decide(&state, &id, Decision::Deny("nie".into())).unwrap();
        assert_eq!(reply(&ask.await.unwrap().unwrap()), json!({"behavior":"deny","message":"nie"}));
        assert_eq!(card(&state, &conv).1, "rejected");
        assert!(decide(&state, &id, Decision::Allow).is_err(), "druga decyzja jest odrzucana");
    }

    #[tokio::test]
    async fn permission_prompt_rejects_unknown_task() {
        let (_dir, state) = state();
        assert!(permission_prompt(Arc::new(state), "nieznane", json!({"tool_name":"Bash"})).await.is_err());
    }

    #[tokio::test]
    async fn interrupt_marks_cards_interrupted_and_denies() {
        let (_dir, state) = state(); let state = Arc::new(state);
        let (conv, task) = active_task(&state);
        let ask = tokio::spawn({ let state = state.clone(); let task = task.clone(); async move { permission_prompt(state, &task, json!({"tool_name":"Bash"})).await } });
        wait_card(&state, &conv).await;
        interrupt_pending(&state, &task);
        assert_eq!(reply(&ask.await.unwrap().unwrap())["behavior"], "deny");
        assert_eq!(card(&state, &conv).1, "interrupted");
    }


    // ---------- zadanie 8: dostawca rozmowy ----------
    #[cfg(unix)]
    fn chat_setup(body: &str) -> (tempfile::TempDir, Arc<AppState>, String) {
        let (dir, state) = state();
        let bin = fake_claude(dir.path(), body);
        save_config(&state, Config { enabled: true, binary: bin.to_string_lossy().into(), ..Config::default() }).unwrap();
        let conv = state.create_with_provider("claude_code").unwrap()["id"].as_str().unwrap().to_string();
        state.with_db(|db| db.execute("UPDATE conversations SET working_directory=?2 WHERE id=?1", params![conv, dir.path().to_string_lossy()])).unwrap();
        (dir, Arc::new(state), conv)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn chat_turn_appends_matching_knowledge() {
        let out_dir = tempfile::tempdir().unwrap();
        let out = out_dir.path().join("append.txt");
        let body = format!("while [ $# -gt 0 ]; do if [ \"$1\" = --append-system-prompt-file ]; then cat \"$2\" > '{}'; fi; shift; done\nread line\necho '{INIT}'\necho '{RESULT}'", out.display());
        let (dir, state, conv) = chat_setup(&body);
        crate::openrouter::tests::knowledge_doc(&state, dir.path(), "Procedura kopii", "KNOWLEDGE_SENTINEL pgbackrest przywracanie bazy");
        chat_turn(state.clone(), &conv, "task-k", "Przywróć bazę z kopii", &[], Arc::new(AtomicBool::new(false))).await.unwrap();
        let appended = std::fs::read_to_string(&out).unwrap();
        assert!(appended.contains("KNOWLEDGE_SENTINEL") && appended.contains("terminal_status"), "{appended}");
        assert_eq!(crate::knowledge::usage(&state, &conv).unwrap()[0]["path"], "claude_code");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn chat_turn_records_messages_session_and_usage() {
        let assistant = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Pracuję"}]}}"#;
        let last = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Gotowe"}]}}"#;
        let (_dir, state, conv) = chat_setup(&format!("read line\necho '{INIT}'\necho '{assistant}'\necho '{last}'\necho '{RESULT}'"));
        chat_turn(state.clone(), &conv, "task-1", "Zrób to", &[], Arc::new(AtomicBool::new(false))).await.unwrap();
        let messages = state.messages(&conv).unwrap();
        let texts: Vec<_> = messages.as_array().unwrap().iter().filter(|m| m["role"] == "assistant").map(|m| (m["content"].as_str().unwrap().to_string(), m["provider"].as_str().unwrap().to_string())).collect();
        assert_eq!(texts, vec![("Pracuję".to_string(), "claude_code".to_string()), ("Gotowe".to_string(), "claude_code".to_string())], "odpowiedź końcowa bez duplikatu");
        assert_eq!(state.with_db(|db| db.query_row("SELECT claude_session_id FROM conversations WHERE id=?1", [&conv], |r| r.get::<_, String>(0))).unwrap(), "s1");
        let (status, cost): (String, f64) = state.with_db(|db| db.query_row("SELECT status,cost_usd FROM api_usage WHERE purpose='claude_code_chat' AND conversation_id=?1", [&conv], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap();
        assert_eq!((status.as_str(), cost), ("success", 0.01));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn chat_turn_resumes_with_saved_session_and_maps_errors() {
        let (dir, state, conv) = chat_setup("");
        let args = dir.path().join("args.txt");
        let budget = r#"{"type":"result","subtype":"error_max_budget_usd","num_turns":1,"total_cost_usd":5.1,"session_id":"s1","errors":["limit"]}"#;
        fake_claude(dir.path(), &format!("echo \"$@\" >> '{}'\nread line\necho '{INIT}'\necho '{RESULT}'", args.display()));
        chat_turn(state.clone(), &conv, "t1", "pierwsza", &[], Arc::new(AtomicBool::new(false))).await.unwrap();
        fake_claude(dir.path(), &format!("echo \"$@\" >> '{}'\nread line\necho '{INIT}'\necho '{budget}'", args.display()));
        let error = chat_turn(state.clone(), &conv, "t2", "druga", &[], Arc::new(AtomicBool::new(false))).await.unwrap_err();
        assert!(error.contains("limit kosztu"), "{error}");
        let calls = std::fs::read_to_string(args).unwrap();
        let lines: Vec<_> = calls.lines().collect();
        assert!(!lines[0].contains("--resume") && lines[1].contains("--resume s1"), "{calls}");
    }

    #[tokio::test]
    async fn chat_turn_blocks_when_disabled() {
        let (_dir, state) = state();
        let conv = state.create_with_provider("claude_code").unwrap()["id"].as_str().unwrap().to_string();
        let error = chat_turn(Arc::new(state), &conv, "t", "x", &[], Arc::new(AtomicBool::new(false))).await.unwrap_err();
        assert!(error.contains("Włącz integrację"), "{error}");
    }

    #[tokio::test]
    async fn library_mcp_uses_task_scope_limits_reads_and_revokes_finished_tasks() {
        let (_dir,state)=state();let (conv,task)=active_task(&state);let state=Arc::new(state);
        state.with_db(|db|db.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at) VALUES('ref','Reference','reference','C:/reference.md','MCP_BODY',1,'x')",[])).unwrap();
        let first=crate::library_mcp::call(state.clone(),&task,"read_reference",json!({"id":"ref"})).unwrap();
        let first:Value=serde_json::from_str(first["content"][0]["text"].as_str().unwrap()).unwrap();assert_eq!(first["content"],"MCP_BODY");assert!(first["revision"].as_str().is_some());
        for _ in 1..8 {crate::library_mcp::call(state.clone(),&task,"search_library",json!({"query":"*"})).unwrap();}
        assert!(crate::library_mcp::call(state.clone(),&task,"search_library",json!({"query":"*"})).unwrap_err().contains("LIBRARY_READ_LIMIT"));
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM tool_runs",[],|r|r.get::<_,i64>(0))).unwrap(),0);
        state.with_db(|db|db.execute("UPDATE runtime_tasks SET status='completed' WHERE id=?1",[&task])).unwrap();
        assert!(crate::library_mcp::call(state,&task,"read_reference",json!({"id":"ref"})).is_err());let _=conv;
    }

    #[tokio::test]
    async fn expired_debate_deadline_does_not_launch_or_leave_running_usage() {
        let (_dir,state)=state();save_config(&state,Config{enabled:true,..Config::default()}).unwrap();let state=Arc::new(state);let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
        let deadline=tokio::time::Instant::now();let result=crate::reliability::TURN_DEADLINE.scope(deadline,ask_plain(state.clone(),&conv,"claude_code_debate_A","SYSTEM","PROMPT",Arc::new(AtomicBool::new(false)))).await;
        assert!(result.unwrap_err().contains("TASK_TIMEOUT"));assert_eq!(state.claude_code.active_count(),0);
        assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage WHERE finished_at IS NULL",[],|r|r.get::<_,i64>(0))).unwrap(),0);
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn debate_deadline_uses_process_cleanup_and_closes_usage() {
        let (dir,state)=state();let bin=fake_claude(dir.path(),"read line\nsleep 30");save_config(&state,Config{enabled:true,binary:bin.to_string_lossy().into(),..Config::default()}).unwrap();let state=Arc::new(state);let conv=state.create().unwrap()["id"].as_str().unwrap().to_string();
        let deadline=tokio::time::Instant::now()+Duration::from_millis(650);let started=std::time::Instant::now();let result=crate::reliability::TURN_DEADLINE.scope(deadline,ask_plain(state.clone(),&conv,"claude_code_debate_A","SYSTEM","PROMPT",Arc::new(AtomicBool::new(false)))).await;
        assert!(result.is_err());assert!(started.elapsed()<Duration::from_secs(5));assert_eq!(state.claude_code.active_count(),0);assert_eq!(state.with_read(|db|db.query_row("SELECT count(*) FROM api_usage WHERE finished_at IS NULL",[],|r|r.get::<_,i64>(0))).unwrap(),0);
    }

}
