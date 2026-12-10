use crate::{core, secrets, store::{id, redact, AppState}, usage};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io::{self, BufRead, Write}, path::{Path, PathBuf}, sync::Arc, time::Duration};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};

const MAX_FRAME: usize = 2 * 1024 * 1024;

/// Transport mostu MCP: named pipe na Windows, gniazdo Unix (0600, ten sam UID) na Linuksie.
#[cfg(windows)]
mod bridge {
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};
    pub fn prefix() -> String { r"\\.\pipe\Quaestor-".into() }
    pub struct Listener { path: String, next: NamedPipeServer }
    impl Listener {
        pub fn bind(path: &str) -> std::io::Result<Self> {
            let next = ServerOptions::new().reject_remote_clients(true).first_pipe_instance(true).create(path)?;
            Ok(Self { path: path.to_owned(), next })
        }
        pub async fn accept(&mut self) -> std::io::Result<NamedPipeServer> {
            self.next.connect().await?;
            let fresh = ServerOptions::new().reject_remote_clients(true).create(&self.path)?;
            Ok(std::mem::replace(&mut self.next, fresh))
        }
    }
    pub async fn connect(path: &str) -> std::io::Result<NamedPipeClient> { ClientOptions::new().open(path) }
}

#[cfg(unix)]
mod bridge {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use tokio::net::{UnixListener, UnixStream};
    pub fn prefix() -> String {
        crate::platform::runtime_dir().map(|dir| dir.join("Quaestor-").to_string_lossy().into_owned())
            .unwrap_or_else(|_| "/nonexistent/Quaestor-".into())
    }
    pub struct Listener { path: String, inner: UnixListener, uid: u32 }
    impl Listener {
        pub fn bind(path: &str) -> std::io::Result<Self> {
            let _ = std::fs::remove_file(path);
            let inner = UnixListener::bind(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            let uid = std::fs::metadata(path)?.uid();
            Ok(Self { path: path.to_owned(), inner, uid })
        }
        pub async fn accept(&mut self) -> std::io::Result<UnixStream> {
            loop {
                let (stream, _) = self.inner.accept().await?;
                // Odrzuć połączenia z innych kont, zanim przeczytamy choćby bajt.
                if stream.peer_cred().map(|c| c.uid() == self.uid).unwrap_or(false) { return Ok(stream); }
            }
        }
    }
    impl Drop for Listener { fn drop(&mut self) { let _ = std::fs::remove_file(&self.path); } }
    pub async fn connect(path: &str) -> std::io::Result<UnixStream> { UnixStream::connect(path).await }
}

fn discovery(db: &Path) -> PathBuf {
    db.with_file_name("mcp-bridge.dpapi")
}

async fn read_frame(reader: &mut (impl AsyncBufRead + Unpin)) -> Result<Value, String> {
    let mut frame = Vec::new();
    let count = tokio::io::AsyncReadExt::take(reader, MAX_FRAME as u64 + 1)
        .read_until(b'\n', &mut frame).await.map_err(|_| "Błąd odczytu połączenia MCP")?;
    if count == 0 || count > MAX_FRAME || frame.last() != Some(&b'\n') {
        return Err("Nieprawidłowa ramka połączenia MCP".into());
    }
    serde_json::from_slice(&frame).map_err(|_| "Nieprawidłowy JSON połączenia MCP".into())
}

pub fn start(state: Arc<AppState>, db: &Path) -> Result<tokio::task::JoinHandle<()>, String> {
    let pipe = format!("{}{}", bridge::prefix(), id());
    let secret = id();
    let listener = bridge::Listener::bind(&pipe).map_err(|e| format!("Błąd otwarcia kanału MCP: {e}"))?;
    let protected = secrets::protect(&json!({"pipe":pipe,"secret":secret}).to_string())?;
    std::fs::write(discovery(db), protected).map_err(|e| format!("Błąd zapisu połączenia MCP: {e}"))?;
    Ok(tokio::spawn(async move {
        let mut listener = listener;
        let slots = Arc::new(tokio::sync::Semaphore::new(8));
        loop {
            let Ok(client) = listener.accept().await else { break; };
            let Ok(slot) = slots.clone().try_acquire_owned() else { continue; };
            let state = state.clone();
            let secret = secret.clone();
            tokio::spawn(async move {
                let _slot = slot;
                let mut stream = BufReader::new(client);
                let Ok(Ok(request)) = tokio::time::timeout(Duration::from_secs(3), read_frame(&mut stream)).await else { return; };
                if request["secret"].as_str() != Some(&secret) { return; }
                let name = request["name"].as_str().unwrap_or_default();
                let result = call(state.clone(), name, request["arguments"].clone()).await;
                // Status must remain independent of SQLite contention and must not pollute tool logs.
                if name != "__bridge_status" {
                    let _ = state.log(if result.is_ok() {"info"} else {"error"}, "mcp", "tool_call",
                        if result.is_ok() {"success"} else {"error"}, None,
                        json!({"tool":name}), "Obsłużono wywołanie narzędzia MCP");
                }
                let response = match result {
                    Ok(value) => json!({"value":value}),
                    Err(error) => json!({"error":redact(&error)}),
                };
                let _ = stream.get_mut().write_all(format!("{response}\n").as_bytes()).await;
            });
        }
    }))
}

async fn forward(db: &Path, name: &str, arguments: Value) -> Result<Value, String> {
    let unavailable = "Kanał MCP jest niedostępny. Uruchom Quaestor na tym samym koncie użytkownika i sprawdź stan w Ustawieniach → MCP.";
    let file = std::fs::read(discovery(db)).map_err(|_| unavailable)?;
    let settings: Value = serde_json::from_str(&secrets::unprotect(&file)?).map_err(|_| unavailable)?;
    let path = settings["pipe"].as_str().filter(|p| p.starts_with(&bridge::prefix())).ok_or(unavailable)?;
    let mut stream = bridge::connect(path).await.map_err(|_| unavailable)?;
    let request = json!({"secret":settings["secret"],"name":name,"arguments":arguments});
    stream.write_all(format!("{request}\n").as_bytes()).await.map_err(|_| unavailable)?;
    let response = read_frame(&mut BufReader::new(stream)).await?;
    if let Some(error) = response["error"].as_str() { return Err(error.into()); }
    Ok(response["value"].clone())
}

/// Probe the authenticated bridge, rather than treating a stale discovery file as a live server.
/// No provider request or user tool is executed by this check.
pub async fn status(state: &AppState) -> Result<Value, String> {
    let db = Path::new(&state.db_path);
    let command = std::env::current_exe().map_err(|e| format!("Nie można ustalić ścieżki aplikacji: {e}"))?
        .to_string_lossy().into_owned();
    let pipe = std::fs::read(discovery(db)).ok()
        .and_then(|bytes| secrets::unprotect(&bytes).ok())
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|value| value["pipe"].as_str().filter(|p| p.starts_with(&bridge::prefix())).map(str::to_owned));
    let error = match tokio::time::timeout(Duration::from_secs(2), forward(db, "__bridge_status", json!({}))).await {
        Ok(Ok(value)) if value["run_id"].as_str() == Some(state.run_id.as_str()) => None,
        Ok(Ok(_)) => Some("Kanał MCP należy do innego uruchomienia aplikacji. Zamknij dodatkowe okna i uruchom aplikację ponownie.".to_owned()),
        Ok(Err(_)) => Some("Kanał MCP jest niedostępny. Odśwież stan; jeśli błąd się powtarza, uruchom aplikację ponownie i sprawdź logi MCP.".to_owned()),
        Err(_) => Some("Przekroczono limit 2 sekund podczas sprawdzania kanału MCP. Spróbuj ponownie.".to_owned()),
    };
    Ok(json!({"running":error.is_none(),"transport":"stdio","command":command,"args":["--mcp"],
        "pipe":pipe,"discovery_path":discovery(db).to_string_lossy(),"version":env!("CARGO_PKG_VERSION"),
        "error":error,"tools":tools(),"config":{"mcpServers":{"Quaestor":{"command":command,"args":["--mcp"]}}}}))
}

pub fn tools() -> Value {
    let id = json!({"type":"string","description":"Identyfikator rozmowy Quaestor"});
    let limit = json!({"type":"integer","minimum":1,"maximum":25});
    let specs = [
        ("proxy_health", "Sprawdź dostępność proxy w uruchomionej aplikacji.", json!({}), vec![]),
        ("list_chats", "Pokaż aktywne rozmowy w Quaestor.", json!({"search":{"type":"string"},"limit":limit}), vec![]),
        ("create_chat", "Utwórz rozmowę widoczną w Quaestor.", json!({"provider":{"type":"string","enum":["claude","openrouter","openai"],"default":"claude"}}), vec![]),
        ("read_chat", "Odczytaj ostatnie wiadomości rozmowy. Skrypty i wyniki PowerShell są pomijane.", json!({"conversation_id":id,"limit":limit}), vec!["conversation_id"]),
        ("send_prompt", "Wyślij prompt do dostawcy przypisanego do rozmowy. Zwraca nowe wiadomości. Zmiany konfiguracji wymagają zgody w GUI.", json!({
            "conversation_id":id,"prompt":{"type":"string","maxLength":80000}
        }), vec!["conversation_id","prompt"]),
        ("token_usage", "Odczytaj tokeny raportowane przez dostawców dla rozmowy lub globalnie.", json!({"conversation_id":id}), vec![]),
    ];
    let mut all: Vec<Value> = specs.into_iter().map(|(name, description, properties, required)| json!({
        "name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}
    })).collect();
    all.extend(crate::app_api::tool_specs());
    Value::Array(all)
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Args {
    conversation_id: Option<String>,
    provider: Option<String>,
    prompt: Option<String>,
    search: Option<String>,
    limit: Option<usize>,
}

async fn call(state: Arc<AppState>, name: &str, args: Value) -> Result<Value, String> {
    if name == "__bridge_status" { return Ok(json!({"run_id":state.run_id})); }
    if name == "__permission_prompt" {
        let task = args["task_id"].as_str().ok_or("Brak identyfikatora zadania Claude Code")?.to_string();
        return crate::claude_code::permission_prompt(state, &task, args["request"].clone()).await;
    }
    if name == "__claude_code_tool" {
        let task = args["task_id"].as_str().ok_or("Brak identyfikatora zadania Claude Code")?.to_string();
        let tool = args["name"].as_str().unwrap_or_default().to_string();
        return crate::claude_code_tools::call(state, &task, &tool, args["arguments"].clone()).await;
    }
    if crate::app_api::handles(name) { return crate::app_api::call(state, name, args).await; }
    let args: Args = serde_json::from_value(args).map_err(|_| "Nieprawidłowe argumenty narzędzia")?;
    let limit = args.limit.unwrap_or(15).clamp(1, 25);
    let conversation = || -> Result<&str, String> {
        let conv = args.conversation_id.as_deref().ok_or("Podaj identyfikator rozmowy")?;
        if uuid::Uuid::parse_str(conv).is_err() { return Err("Nieprawidłowy identyfikator rozmowy".into()); }
        Ok(conv)
    };
    match name {
        "proxy_health" => core::healthcheck(&state).await,
        "list_chats" => {
            let mut chats = state.conversations(args.search.as_deref().unwrap_or(""), false)?;
            if let Some(rows) = chats.as_array_mut() { rows.truncate(limit); }
            Ok(chats)
        }
        "create_chat" => state.create_with_provider(args.provider.as_deref().unwrap_or("claude")),
        "read_chat" => read_chat(&state, conversation()?, limit, 0, i64::MAX),
        "send_prompt" => {
            let conv = conversation()?;
            let prompt = args.prompt.ok_or("Podaj wiadomość do Claude")?;
            let (after, through)=core::send_mcp(state.clone(), conv, &prompt).await?;
            read_chat(&state, conv, limit, after, through)
        }
        "token_usage" => usage::summary(&state, args.conversation_id.as_deref().map(|_| conversation()).transpose()?),
        _ => Err("Nieznane narzędzie MCP".into()),
    }
}

fn bounded(value: &str) -> String {
    let mut text: String = value.chars().take(8000).collect();
    if text.len() < value.len() { text.push_str("\n[Pełna treść jest w aplikacji]"); }
    text
}

fn read_chat(state: &AppState, conv: &str, limit: usize, after: i64, through: i64) -> Result<Value, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare("SELECT m.id,m.role,substr(m.content,1,8001),m.status,m.created_at,a.id,a.status
            FROM messages m LEFT JOIN app_actions a ON a.message_id=m.id
            WHERE m.conversation_id=?1 AND m.rowid>?2 AND m.rowid<=?4 AND m.role IN ('user','assistant','system') ORDER BY m.rowid DESC LIMIT ?3")?;
        let rows = stmt.query_map(params![conv,after,limit,through], |r| Ok(json!({
            "id":r.get::<_,String>(0)?,"role":r.get::<_,String>(1)?,"content":bounded(&r.get::<_,String>(2)?),
            "status":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?,
            "configuration_action_id":r.get::<_,Option<String>>(5)?,"configuration_status":r.get::<_,Option<String>>(6)?
        })))?;
        let mut messages = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        messages.reverse();
        Ok(json!({"conversation_id":conv,"messages":messages}))
    })
}

fn permission_tool() -> Value {
    json!({"name":"permission_prompt","description":"Zgoda użytkownika Quaestor na działanie Claude Code.","inputSchema":{"type":"object"}})
}

pub fn stdio(db: &Path, permission_task: Option<String>) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    let mut frame = Vec::new();
    loop {
        frame.clear();
        let count = BufRead::read_until(&mut io::Read::take(&mut stdin, MAX_FRAME as u64 + 1), b'\n', &mut frame).map_err(|e| e.to_string())?;
        if count == 0 { return Ok(()); }
        if count > MAX_FRAME { return Err("Zbyt duże żądanie MCP".into()); }
        let result = match serde_json::from_slice::<Value>(&frame) {
            Ok(req) => runtime.block_on(dispatch(db, req, permission_task.as_deref())),
            Err(_) => Some(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})),
        };
        if let Some(response) = result {
            writeln!(stdout, "{response}").and_then(|_| stdout.flush()).map_err(|e| e.to_string())?;
        }
    }
}

async fn dispatch(db: &Path, req: Value, permission_task: Option<&str>) -> Option<Value> {
    let request_id = req.get("id")?;
    let success = |result| json!({"jsonrpc":"2.0","id":request_id,"result":result});
    let error = |code, message| json!({"jsonrpc":"2.0","id":request_id,"error":{"code":code,"message":message}});
    let params = &req["params"];
    if req["jsonrpc"] != "2.0" { return Some(error(-32600,"Invalid Request")); }
    Some(match req["method"].as_str() {
        Some("initialize") => {
            let version = match params["protocolVersion"].as_str() {
                Some(v @ ("2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25")) => v,
                _ => "2025-11-25",
            };
            success(json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"Quaestor","version":env!("CARGO_PKG_VERSION")},"instructions":"Uruchom Quaestor przed wywołaniem narzędzi. Wyniki i propozycje pojawiają się w jej GUI."}))
        }
        Some("ping") => success(json!({})),
        // Adapter dla Claude Code (`--mcp --permission-task <id>`): zgody i narzędzia aplikacji zadania (SSH), nic więcej.
        Some("tools/list") if permission_task.is_some() => {
            let mut tools = vec![permission_tool()];
            tools.extend(crate::claude_code_tools::specs());
            success(json!({"tools":tools}))
        }
        Some("tools/call") if permission_task.is_some() && params["name"].as_str().is_some_and(|name| crate::claude_code_tools::NAMES.contains(&name)) => {
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match forward(db,"__claude_code_tool",json!({"task_id":permission_task,"name":params["name"],"arguments":args})).await {
                Ok(value) => success(value),
                Err(e) => success(json!({"content":[{"type":"text","text":e}],"isError":true})),
            }
        }
        Some("tools/call") if permission_task.is_some() => {
            if params["name"] != "permission_prompt" { return Some(error(-32602,"Unknown tool")); }
            let request = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match forward(db,"__permission_prompt",json!({"task_id":permission_task,"request":request})).await {
                Ok(value) => success(value),
                Err(e) => success(json!({"content":[{"type":"text","text":json!({"behavior":"deny","message":e}).to_string()}]})),
            }
        }
        Some("tools/list") => success(json!({"tools":tools()})),
        Some("tools/call") => {
            let name = params["name"].as_str().unwrap_or_default();
            if !tools().as_array().unwrap().iter().any(|tool| tool["name"] == name) { return Some(error(-32602,"Unknown tool")); }
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match forward(db,name,args).await {
                Ok(value) => success(json!({"content":[{"type":"text","text":value.to_string()}]})),
                Err(e) => success(json!({"isError":true,"content":[{"type":"text","text":e}]})),
            }
        }
        _ => error(-32601,"Method not found"),
    })
}




/// CLI `EXE --api <narzędzie> [JSON | - | @plik.json]`: to samo API co MCP, przez most uruchomionej aplikacji.
/// `--api list` wypisuje narzędzia. Wynik to JSON na stdout, kod wyjścia 0 lub 1.
pub fn cli(db: &Path, args: &[String]) -> i32 {
    let print = |value: &Value| { let mut out = io::stdout().lock(); let _ = writeln!(out, "{}", serde_json::to_string_pretty(value).unwrap_or_default()); let _ = out.flush(); };
    let fail = |message: String| { print(&json!({"error":redact(&message)})); 1 };
    let Some(name) = args.first() else { return fail("Użycie: Quaestor.exe --api <narzędzie> [JSON | - | @plik.json]. Lista: --api list".into()); };
    if name == "list" || name == "--list" { print(&tools()); return 0; }
    if !tools().as_array().is_some_and(|all| all.iter().any(|tool| tool["name"] == name.as_str())) { return fail(format!("Nieznane narzędzie: {name}. Lista: --api list")); }
    let raw = match args.get(1).map(String::as_str) {
        None => "{}".to_string(),
        Some("-") => { let mut text = String::new(); if io::Read::read_to_string(&mut io::stdin(), &mut text).is_err() { return fail("Nie można odczytać stdin".into()); } text }
        Some(arg) if arg.starts_with('@') => match std::fs::read_to_string(&arg[1..]) { Ok(text) => text, Err(e) => return fail(format!("Nie można odczytać pliku argumentów: {e}")) },
        Some(arg) => arg.to_string(),
    };
    let arguments: Value = match serde_json::from_str(raw.trim_start_matches('\u{feff}')) { Ok(value @ Value::Object(_)) => value, _ => return fail("Argumenty muszą być obiektem JSON".into()) };
    if arguments.to_string().len() > MAX_FRAME - 4096 { return fail("Argumenty przekraczają 2 MB. Dla dużego pakietu podaj {\"path\":\"C:\\\\…\\\\plik.json\"}.".into()); }
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() { Ok(rt) => rt, Err(e) => return fail(e.to_string()) };
    match runtime.block_on(forward(db, name, arguments)) {
        Ok(value) => { print(&value); 0 }
        Err(error) => fail(error),
    }
}

#[cfg(test)]
mod tests {
    /// Kontrakt MCP: lista narzędzi z `tools()` (most dla zewnętrznych klientów) zgadza się z tabelą w docs/api.md (nazwy i oznaczenie zapisu),
    /// a każdy schemat jest zamknięty (`additionalProperties:false`, `required` ⊆ `properties`). Usunięcie albo zmiana nazwy narzędzia lub
    /// niezgodność z dokumentacją zatrzymuje test; nowe narzędzie wymaga wpisu w dokumentacji.
    #[test]
    fn mcp_tool_contract_matches_the_documentation_and_schemas_are_closed() {
        let docs = include_str!("../../docs/api.md");
        let mut documented: std::collections::BTreeMap<String, Option<bool>> = std::collections::BTreeMap::new();
        for row in docs.lines().filter(|line| line.starts_with("| `")) {
            let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
            if cells.len() < 3 { continue; }
            let write_cell = cells[1];
            // Wiersze narzędzi mają w drugiej kolumnie puste pole, „✔”, „–” albo „– / ✔ / ✔”; wiersze tabel sekcji mają tam opis.
            if !(write_cell.is_empty() || write_cell.chars().all(|c| matches!(c, '–' | '✔' | '/' | ' '))) { continue; }
            let names: Vec<String> = cells[0].split(" / ").map(|name| name.trim().trim_matches('`').to_string()).collect();
            let flags: Vec<&str> = write_cell.split(" / ").map(str::trim).collect();
            for (index, name) in names.iter().enumerate() {
                let flag = if flags.len() == names.len() { Some(flags[index] == "✔") } else if names.len() == 1 { Some(write_cell == "✔") } else { None };
                documented.insert(name.clone(), flag);
            }
        }
        let tools = tools();
        let listed: Vec<&Value> = tools.as_array().unwrap().iter().collect();
        let names: std::collections::BTreeSet<String> = listed.iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
        let doc_names: std::collections::BTreeSet<String> = documented.keys().cloned().collect();
        assert_eq!(names.difference(&doc_names).collect::<Vec<_>>(), Vec::<&String>::new(), "narzędzia bez wpisu w docs/api.md");
        assert_eq!(doc_names.difference(&names).collect::<Vec<_>>(), Vec::<&String>::new(), "w docs/api.md są narzędzia, których most nie zna");
        for tool in &listed {
            let name = tool["name"].as_str().unwrap();
            let schema = &tool["inputSchema"];
            assert_eq!(schema["additionalProperties"], false, "{name}: schemat musi być zamknięty");
            let properties = schema["properties"].as_object().unwrap_or_else(|| panic!("{name}: brak properties"));
            for required in schema["required"].as_array().unwrap() { assert!(properties.contains_key(required.as_str().unwrap()), "{name}: required spoza properties"); }
            assert!(tool["description"].as_str().is_some_and(|d| d.len() > 20), "{name}: opis");
            if let Some(Some(write)) = documented.get(name) {
                let marked = tool["description"].as_str().unwrap().ends_with("[zapis]");
                assert_eq!(marked, *write, "{name}: oznaczenie zapisu w dokumentacji i w opisie narzędzia");
            }
        }
        // Zamrożony rdzeń kontraktu: te nazwy muszą zostać (zewnętrzni klienci na nich polegają).
        for core in ["api_info", "proxy_health", "list_chats", "create_chat", "read_chat", "send_prompt", "token_usage", "get_settings", "update_settings", "list_prompts",
            "save_prompt", "list_ssh_profiles", "save_ssh_profile", "list_jobs", "save_job", "list_documents", "list_memory", "save_memory", "read_skill", "cron_preview", "export_config", "import_config"] {
            assert!(names.contains(core), "usunięto narzędzie kontraktu: {core}");
        }
    }

    use super::*;
    use tokio::{io::AsyncReadExt, net::{TcpListener,TcpStream}, sync::mpsc};

    async fn mock_request(socket: TcpStream, captured: mpsc::UnboundedSender<Value>) {
        let mut socket = BufReader::new(socket);
        let mut request_line = String::new();
        socket.read_line(&mut request_line).await.unwrap();
        let mut len = 0;
        loop {
            let mut header = String::new();
            if socket.read_line(&mut header).await.unwrap() == 0 || header == "\r\n" { break; }
            if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                len = value.trim().parse().unwrap();
            }
        }
        let mut bytes = vec![0; len];
        socket.read_exact(&mut bytes).await.unwrap();
        let payload: Value = serde_json::from_slice(&bytes).unwrap();
        let label = payload["label"].as_str().unwrap_or_default();
        let body = if request_line.starts_with("POST /ask/json ") {
            json!({"data":{"proposal":{"kind":"final","text":"SYNTEZA_OK"}},"usage":{"input_tokens":7,"output_tokens":3,"total_tokens":10}})
        } else {
            json!({"text":format!("OPINIA_{label}"),"usage":{"input_tokens":7,"output_tokens":3,"total_tokens":10}})
        };
        captured.send(payload).unwrap();
        let body = body.to_string();
        let response = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}", body.len());
        socket.get_mut().write_all(response.as_bytes()).await.unwrap();
    }

    async fn tool(db: &Path, name: &str, args: Value) -> Value {
        let response = tokio::time::timeout(Duration::from_secs(15), dispatch(db,json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}
        }), None)).await.unwrap().unwrap();
        let result = &response["result"];
        assert_ne!(result["isError"],true,"{response}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[tokio::test]
    async fn status_probes_live_bridge_and_rejects_stale_or_foreign_discovery() {
        let dir = std::env::temp_dir().join(format!("cpt-mcp-status-{}",id()));
        let db = dir.join("test.sqlite3");
        let app = Arc::new(AppState::open(&db).unwrap());
        assert_eq!(status(&app).await.unwrap()["running"], false);
        let bridge = start(app.clone(), &db).unwrap();
        let live = status(&app).await.unwrap();
        assert_eq!(live["running"], true, "{live}");
        assert_eq!(app.with_db(|db| db.query_row("SELECT count(*) FROM technical_logs WHERE category='mcp'", [], |r| r.get::<_,i64>(0))).unwrap(), 0);
        assert_eq!(live["config"]["mcpServers"]["Quaestor"]["args"], json!(["--mcp"]));
        assert!(live["pipe"].as_str().unwrap().starts_with(&bridge::prefix()));
        assert!(!live.to_string().contains("secret"));
        assert!(!tools().as_array().unwrap().iter().any(|tool| tool["name"] == "__bridge_status"));
        let other = AppState::open_for_configuration(&db).unwrap();
        let foreign = status(&other).await.unwrap();
        assert_eq!(foreign["running"], false);
        assert!(foreign["error"].as_str().unwrap().contains("innego uruchomienia"));
        bridge.abort();
        let _ = bridge.await;
        assert_eq!(status(&app).await.unwrap()["running"], false);
        drop(other);
        drop(app);
        std::fs::remove_file(discovery(&db)).unwrap();
        let _ = std::fs::remove_file(db);
        let _ = std::fs::remove_dir(dir);
    }

    #[tokio::test]
    async fn status_times_out_an_unresponsive_bridge() {
        let dir = std::env::temp_dir().join(format!("cpt-mcp-timeout-{}",id()));
        let db = dir.join("test.sqlite3");
        let app = AppState::open(&db).unwrap();
        let pipe = format!("{}{}", bridge::prefix(), id());
        let listener = bridge::Listener::bind(&pipe).unwrap();
        std::fs::write(discovery(&db), secrets::protect(&json!({"pipe":pipe,"secret":id()}).to_string()).unwrap()).unwrap();
        let began = std::time::Instant::now();
        let result = status(&app).await.unwrap();
        assert_eq!(result["running"], false);
        assert!(result["error"].as_str().unwrap().contains("limit 2 sekund"));
        assert!(began.elapsed() < Duration::from_secs(4));
        drop(listener);
        drop(app);
        std::fs::remove_file(discovery(&db)).unwrap();
        let _ = std::fs::remove_file(db);
        let _ = std::fs::remove_dir(dir);
    }

    #[tokio::test]
    async fn mcp_routes_prompts_and_history_through_the_running_app() {
        let dir = std::env::temp_dir().join(format!("cpt-mcp-test-{}",id()));
        let db = dir.join("test.sqlite3");
        let app = Arc::new(AppState::open(&db).unwrap());
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (tx, mut requests) = mpsc::unbounded_channel();
        let settings = json!({"proxy_url":format!("http://{}",proxy.local_addr().unwrap())});
        app.with_db(|db|db.execute("INSERT INTO settings(key,value) VALUES('config',?1)",[settings.to_string()])).unwrap();
        app.set_token("cp_mock_fixture_only_12345").unwrap();
        let mock = tokio::spawn(async move {
            while let Ok((socket,_)) = proxy.accept().await { tokio::spawn(mock_request(socket,tx.clone())); }
        });
        let bridge=start(app.clone(),&db).unwrap();
        let chat = tool(&db,"create_chat",json!({})).await;
        let conv = chat["id"].as_str().unwrap();
        let prompt = format!("{}{}{}", "A".repeat(12000), "B".repeat(12000), "C".repeat(12000));
        let sent = tool(&db,"send_prompt",json!({"conversation_id":conv,"prompt":prompt})).await;
        assert_eq!(sent["messages"][1]["content"],"SYNTEZA_OK");
        let recorded = std::iter::from_fn(||requests.try_recv().ok()).collect::<Vec<_>>();
        assert_eq!(recorded.len(),1,"jedno zapytanie do proxy, bez ról");
        assert_eq!(recorded[0]["label"],"Quaestor");
        assert!(recorded[0]["prompt"].as_str().unwrap().contains(&"A".repeat(12000)), "cały prompt dociera do proxy");
        let history = tool(&db,"read_chat",json!({"conversation_id":conv})).await;
        assert_eq!(history["messages"][1]["content"],"SYNTEZA_OK");
        tool(&db,"send_prompt",json!({"conversation_id":conv,"prompt":"Doprecyzuj"})).await;
        let followup = std::iter::from_fn(||requests.try_recv().ok()).next().unwrap();
        assert!(followup["prompt"].as_str().unwrap().contains("SYNTEZA_OK"), "kolejna wiadomość widzi historię rozmowy");
        assert_eq!(tool(&db,"token_usage",json!({"conversation_id":conv})).await["total_tokens"],20);
        // Narzędzia i argumenty trybu zespołowego zostały wycofane.
        let listed = dispatch(&db, json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}), None).await.unwrap();
        assert!(!listed["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "team_results"));
        mock.abort();
        drop(app);
        bridge.abort();
        let _ = bridge.await;
        let _ = std::fs::remove_file(discovery(&db));
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_dir(&dir);
    }

    #[tokio::test]
    async fn adapter_without_permission_task_hides_permission_prompt() {
        let db = std::env::temp_dir().join(format!("cpt-perm-{}.sqlite3", id()));
        let list = dispatch(&db, json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}), None).await.unwrap();
        assert!(!list["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "permission_prompt"));
        let call = dispatch(&db, json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"permission_prompt","arguments":{}}}), None).await.unwrap();
        assert_eq!(call["error"]["code"], -32602);
        let only = dispatch(&db, json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}), Some("task")).await.unwrap();
        let names: Vec<_> = only["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
        assert_eq!(names, vec![json!("permission_prompt"), json!("ssh_status"), json!("ssh_run"), json!("terminal_status"), json!("terminal_run"), json!("terminal_screen"),json!("search_library"),json!("load_skill"),json!("read_skill_file"),json!("read_reference")]);
        // Zwykły adapter (zewnętrzni klienci) nie widzi narzędzi SSH zadania.
        assert!(!list["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "ssh_run"));
        let blocked = dispatch(&db, json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"ssh_run","arguments":{"command":"id"}}}), None).await.unwrap();
        assert_eq!(blocked["error"]["code"], -32602);
        // Bez działającej aplikacji: błąd narzędzia, nie wykonanie.
        let offline = dispatch(&db, json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"ssh_run","arguments":{"command":"id"}}}), Some("task")).await.unwrap();
        assert_eq!(offline["result"]["isError"], true);
        let other = dispatch(&db, json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"send_prompt","arguments":{}}}), Some("task")).await.unwrap();
        assert_eq!(other["error"]["code"], -32602);
        // Brak działającej aplikacji: odmowa w formacie Claude Code, nie wyjątek.
        let denied = dispatch(&db, json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"permission_prompt","arguments":{"tool_name":"Bash"}}}), Some("task")).await.unwrap();
        let body: Value = serde_json::from_str(denied["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(body["behavior"], "deny");
    }

}


