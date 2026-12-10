use crate::{core, secrets, store::{id, redact, AppState}};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{process::Stdio, time::{Duration, Instant}};
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader}, process::{Child, ChildStdin, ChildStdout, Command}};

const MAX_BYTES: usize = 1024 * 1024;
const VERSION: &str = "2025-11-25";

#[derive(Clone, Deserialize, Serialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub target: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub token_present: bool,
}

pub fn install(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS external_mcp(id TEXT PRIMARY KEY, config TEXT NOT NULL);")
}

fn credential_key(id: &str) -> String { format!("mcp:{id}") }

pub fn list(state: &AppState) -> Result<Vec<Server>, String> {
    let data = state.with_read(|db| {
        let mut stmt=db.prepare("SELECT m.config,s.key IS NOT NULL FROM external_mcp m LEFT JOIN secrets s ON s.key='mcp:' || m.id ORDER BY m.rowid")?;
        let rows=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    data.into_iter().map(|(raw, present)| {
        let mut server:Server=serde_json::from_str(&raw).map_err(|_|"Uszkodzona konfiguracja MCP.")?;
        server.token_present=present;
        Ok(server)
    }).collect()
}

pub fn save(state: &AppState, mut server: Server, token: &str, clear_token: bool) -> Result<Vec<Server>,String> {
    server.name=server.name.trim().into();
    server.target=server.target.trim().into();
    if server.name.is_empty() || server.name.chars().count()>100 { return Err("Podaj nazwę serwera MCP (do 100 znaków).".into()); }
    if server.target.len()>2048 || server.args.len()>40 || server.args.iter().any(|arg|arg.len()>4096 || arg.contains('\0')) {
        return Err("Za długa konfiguracja MCP.".into());
    }
    let token=token.trim();
    match server.transport.as_str() {
        "http" => {
            let url=reqwest::Url::parse(&server.target).map_err(|_|"Nieprawidłowy adres MCP.")?;
            let loopback=matches!(url.host_str(),Some("127.0.0.1" | "localhost" | "[::1]"));
            if (url.scheme()!="https" && !(url.scheme()=="http" && loopback)) || url.host_str().is_none()
                || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() || url.query().is_some() {
                return Err("Wpisz adres HTTPS MCP bez poświadczeń i parametrów. HTTP jest dostępne dla adresu lokalnego.".into());
            }
            if token.len()>4096 || !token.bytes().all(|b|b.is_ascii_graphic()) { return Err("Nieprawidłowy token MCP.".into()); }
            server.args.clear();
        }
        "stdio" => {
            let exe=std::path::Path::new(&server.target);
            #[cfg(windows)]
            let runnable=exe.extension().and_then(|ext|ext.to_str()).is_some_and(|ext|ext.eq_ignore_ascii_case("exe"));
            #[cfg(not(windows))]
            let runnable={use std::os::unix::fs::PermissionsExt; std::fs::metadata(exe).map(|m|m.permissions().mode()&0o111!=0).unwrap_or(false)};
            if !exe.is_absolute() || !exe.is_file() || !runnable {
                return Err(if cfg!(windows) {"Podaj pełną ścieżkę do istniejącego programu EXE."} else {"Podaj pełną ścieżkę do istniejącego pliku wykonywalnego."}.into());
            }
            if !token.is_empty() { return Err("Pole Bearer dotyczy wyłącznie transportu HTTP.".into()); }
        }
        _=>return Err("Nieznany transport MCP.".into()),
    }
    let creating=server.id.is_empty();
    if creating { server.id=id(); }
    let encrypted=if !clear_token && !token.is_empty() { Some(secrets::protect(token)?) } else { None };
    server.token_present=false;
    let raw=serde_json::to_string(&server).map_err(|_|"Nie udało się zapisać konfiguracji MCP.")?;
    let key=credential_key(&server.id);
    state.with_db(|db| {
        let tx=db.unchecked_transaction()?;
        let old=tx.query_row("SELECT config FROM external_mcp WHERE id=?1",[&server.id],|row|row.get::<_,String>(0)).optional()?;
        if !creating && old.is_none() { return Err(rusqlite::Error::QueryReturnedNoRows); }
        let reset=old.as_deref().and_then(|old|serde_json::from_str::<Server>(old).ok())
            .is_some_and(|old|old.transport!=server.transport || old.target!=server.target);
        tx.execute("INSERT INTO external_mcp(id,config) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET config=excluded.config",params![server.id,raw])?;
        if reset || clear_token || server.transport=="stdio" { tx.execute("DELETE FROM secrets WHERE key=?1",[&key])?; }
        if let Some(bytes)=encrypted { tx.execute("INSERT INTO secrets(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,bytes])?; }
        tx.commit()
    })?;
    list(state)
}

pub fn remove(state: &AppState, server_id: &str) -> Result<Vec<Server>,String> {
    state.with_db(|db| {
        let tx=db.unchecked_transaction()?;
        tx.execute("DELETE FROM external_mcp WHERE id=?1",[server_id])?;
        tx.execute("DELETE FROM secrets WHERE key=?1",[credential_key(server_id)])?;
        tx.commit()
    })?;
    list(state)
}

struct Local {
    _child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

struct Http {
    client: reqwest::Client,
    url: String,
    token: Option<String>,
    session: Option<reqwest::header::HeaderValue>,
    version: String,
}

enum Connection { Local(Local), Http(Http) }

impl Http {
    fn request(&self, method: reqwest::Method) -> reqwest::RequestBuilder {
        let mut request=self.client.request(method,&self.url)
            .header("MCP-Protocol-Version",&self.version)
            .header("Accept","application/json, text/event-stream");
        if let Some(session)=&self.session { request=request.header("Mcp-Session-Id",session); }
        if let Some(token)=&self.token { request=request.bearer_auth(token); }
        request
    }

    async fn send(&mut self, frame: &Value) -> Result<Value,String> {
        let response=self.request(reqwest::Method::POST).json(frame).send().await.map_err(|_|"Nie udało się połączyć z serwerem MCP.")?;
        if !response.status().is_success() { return Err(format!("Serwer MCP zwrócił HTTP {}.", response.status().as_u16())); }
        if frame["method"]=="initialize" { self.session=response.headers().get("Mcp-Session-Id").cloned(); }
        if frame.get("id").is_none() { return Ok(Value::Null); }
        let sse=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|header|header.to_str().ok())
            .is_some_and(|content|content.starts_with("text/event-stream"));
        let value=if sse { read_events(response,&frame["id"]).await? } else { core::read_json(response,MAX_BYTES).await? };
        Ok(value)
    }
}

async fn read_events(mut response:reqwest::Response, id:&Value) -> Result<Value,String> {
    let mut line=Vec::new();
    let mut event=Vec::new();
    let mut consumed=0;
    while let Some(chunk)=response.chunk().await.map_err(|_|"Przerwany strumień MCP.")? {
        for byte in chunk {
            consumed+=1;
            if consumed>MAX_BYTES { return Err("Strumień MCP przekroczył limit 1 MB.".into()); }
            if byte!=b'\n' { line.push(byte); continue; }
            let value=line.strip_suffix(b"\r").unwrap_or(&line);
            if value.is_empty() {
                if let Ok(data)=serde_json::from_slice::<Value>(&event) {
                    if &data["id"]==id { return Ok(data); }
                }
                event.clear();
            } else if let Some(data)=value.strip_prefix(b"data:") {
                if !event.is_empty() { event.push(b'\n'); }
                event.extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
            }
            line.clear();
        }
    }
    Err("Brak odpowiedzi narzędzia w strumieniu MCP.".into())
}

impl Connection {
    async fn send(&mut self, frame: Value) -> Result<Value,String> {
        let value=match self {
            Self::Http(http)=>http.send(&frame).await?,
            Self::Local(local)=>{
                let mut wire=frame.to_string();
                wire.push('\n');
                local.input.write_all(wire.as_bytes()).await.map_err(|_|"Proces MCP nie przyjmuje żądań.")?;
                if frame.get("id").is_none() { return Ok(Value::Null); }
                let mut consumed=0;
                loop {
                    let mut line=Vec::new();
                    let count=(&mut local.output).take((MAX_BYTES-consumed+1) as u64).read_until(b'\n',&mut line).await
                        .map_err(|_|"Błąd odczytu odpowiedzi MCP.")?;
                    consumed+=count;
                    if count==0 || consumed>MAX_BYTES { return Err("Proces MCP zakończył odpowiedź albo przekroczył limit 1 MB.".into()); }
                    let data:Value=serde_json::from_slice(&line).map_err(|_|"Proces MCP zwrócił nieprawidłowy JSON.")?;
                    if data["id"]==frame["id"] { break data; }
                }
            }
        };
        if frame.get("id").is_none() { return Ok(Value::Null); }
        if value["id"]!=frame["id"] { return Err("Serwer MCP zwrócił inny identyfikator żądania.".into()); }
        if let Some(code)=value["error"]["code"].as_i64() { return Err(format!("Błąd protokołu MCP ({code}).")); }
        value.get("result").cloned().ok_or("Serwer MCP nie zwrócił wyniku.".into())
    }
}

fn connect(state:&AppState, server:&Server, token:Option<String>) -> Result<Connection,String> {
    if server.transport=="stdio" {
        let mut command=Command::new(&server.target);
        command.args(&server.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        #[cfg(windows)] command.creation_flags(0x08000000);
        let mut child=command.spawn().map_err(|_|"Nie udało się uruchomić procesu MCP.")?;
        let input=child.stdin.take().ok_or("Brak wejścia procesu MCP.")?;
        let output=BufReader::new(child.stdout.take().ok_or("Brak wyjścia procesu MCP.")?);
        return Ok(Connection::Local(Local{_child:child,input,output}));
    }
    Ok(Connection::Http(Http{client:state.client.clone(),url:server.target.clone(),token,session:None,version:VERSION.into()}))
}

async fn run(connection:&mut Connection, method:&str, parameters:Value) -> Result<Value,String> {
    let init=connection.send(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":VERSION,"capabilities":{},"clientInfo":{"name":"desktop-client","version":env!("CARGO_PKG_VERSION")}
    }})).await?;
    let version=init["protocolVersion"].as_str().filter(|version|matches!(*version,"2025-11-25"|"2025-06-18"|"2025-03-26"|"2024-11-05"))
        .ok_or("Serwer i klient MCP nie uzgodniły wersji protokołu.")?;
    if let Connection::Http(http)=connection { http.version=version.into(); }
    connection.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await?;
    if method=="tools/list" {
        let mut tools=Vec::new();
        let mut cursor=None;
        for request_id in 2..=11 {
            let params=cursor.take().map(|cursor:Value|json!({"cursor":cursor})).unwrap_or_else(||json!({}));
            let result=connection.send(json!({"jsonrpc":"2.0","id":request_id,"method":method,"params":params})).await?;
            let page=result["tools"].as_array().ok_or("Serwer MCP nie zwrócił listy narzędzi.")?;
            tools.extend(page.iter().take(200usize.saturating_sub(tools.len())).cloned());
            cursor=result.get("nextCursor").filter(|value|value.is_string()).cloned();
            if cursor.is_none() || tools.len()>=200 { break; }
        }
        return Ok(json!({"tools":tools}));
    }
    connection.send(json!({"jsonrpc":"2.0","id":2,"method":method,"params":parameters})).await
}

pub async fn execute(state:&AppState, server_id:&str, call:Option<(String,Value)>) -> Result<Value,String> {
    let (method, parameters)=match call {
        Some((name,args)) if !name.is_empty() && name.len()<=256 && args.is_object() && args.to_string().len()<=64*1024 =>
            ("tools/call",json!({"name":name,"arguments":args})),
        Some(_) => return Err("Nieprawidłowa nazwa lub argumenty narzędzia MCP.".into()),
        None => ("tools/list",json!({})),
    };
    if uuid::Uuid::parse_str(server_id).is_err() { return Err("Nieprawidłowy identyfikator serwera MCP.".into()); }
    let request_id=id();
    let started=Instant::now();
    let tool=parameters["name"].as_str().map(str::to_owned);
    let details=json!({"server_id":server_id,"tool":tool,"request_id":request_id});
    state.log("info","mcp_client",method,"started",None,details.clone(),"Rozpoczęto wywołanie MCP")?;
    let result=async {
        // Read the endpoint and its credential together so an edit cannot mix different servers.
        let (raw, encrypted)=state.with_db(|db|db.query_row(
            "SELECT m.config,s.value FROM external_mcp m LEFT JOIN secrets s ON s.key='mcp:' || m.id WHERE m.id=?1",
            [server_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<Vec<u8>>>(1)?))).optional())?
            .ok_or("Brak wybranego serwera MCP.")?;
        let server=serde_json::from_str::<Server>(&raw).map_err(|_|"Uszkodzona konfiguracja MCP.")?;
        let token=encrypted.as_deref().map(secrets::unprotect).transpose()?;
        let mut connection=connect(state,&server,token)?;
        let result=tokio::time::timeout(Duration::from_secs(40),run(&mut connection,method,parameters)).await
            .unwrap_or_else(|_|Err("Przekroczono czas oczekiwania na serwer MCP.".into()));
        if let Connection::Http(http)=&connection {
            if http.session.is_some() {
                let _=tokio::time::timeout(Duration::from_secs(2),http.request(reqwest::Method::DELETE).send()).await;
            }
        }
        result
    }.await;
    let ok=result.as_ref().is_ok_and(|value|value["isError"]!=true);
    let mut details=details;
    details["duration_ms"]=json!(started.elapsed().as_millis() as u64);
    let message=result.as_ref().err().map(String::as_str)
        .unwrap_or(if ok {"Zakończono wywołanie serwera MCP"} else {"Narzędzie MCP zgłosiło błąd"});
    state.log(if ok {"info"} else {"error"},"mcp_client",method,if ok {"success"} else {"error"},None,details,message)?;
    result.map(|mut value| {
        // The GUI keeps the result outside the model prompt until the operator copies or attaches it.
        if method=="tools/call" {
            for content in value["content"].as_array_mut().into_iter().flatten() {
                if let Some(text)=content["text"].as_str() { content["text"]=json!(redact(text)); }
            }
        }
        value
    })
}


#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn http_discovers_and_calls_tools_with_session_and_records_metadata() {
        let path=std::env::temp_dir().join(format!("cpt-external-mcp-{}.sqlite3",id()));
        let state=AppState::open(&path).unwrap();
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target=format!("http://{}/mcp",listener.local_addr().unwrap());
        let cfg=Server{id:String::new(),name:"Fixture".into(),transport:"http".into(),target:target.clone(),args:vec![],token_present:false};
        let server=save(&state,cfg,"fixture-only-bearer-value",false).unwrap().remove(0);
        assert!(server.token_present);
        let fixture=tokio::spawn(async move {
            for stage in 0..8 {
                let (socket,_)=listener.accept().await.unwrap();
                let mut socket=BufReader::new(socket);
                let mut request=String::new();
                socket.read_line(&mut request).await.unwrap();
                let mut headers=std::collections::HashMap::new();
                loop {
                    let mut line=String::new();
                    socket.read_line(&mut line).await.unwrap();
                    if line=="\r\n" || line.is_empty(){ break; }
                    let (key,value)=line.split_once(':').unwrap();
                    headers.insert(key.to_ascii_lowercase(),value.trim().to_owned());
                }
                assert_eq!(headers["authorization"],"Bearer fixture-only-bearer-value");
                let len=headers.get("content-length").and_then(|n|n.parse::<usize>().ok()).unwrap_or(0);
                let mut bytes=vec![0;len]; socket.read_exact(&mut bytes).await.unwrap();
                let (status,extra,body)=if stage%4==3 {
                    assert!(request.starts_with("DELETE /mcp "));
                    ("204 No Content","",String::new())
                } else {
                    assert!(request.starts_with("POST /mcp "));
                    let payload:Value=serde_json::from_slice(&bytes).unwrap();
                    match stage%4 {
                        0=>{
                            assert_eq!(payload["method"],"initialize");
                            ("200 OK","Mcp-Session-Id: fixture-session\r\nContent-Type: application/json\r\n",
                             json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}).to_string())
                        }
                        1=>{
                            assert_eq!(payload["method"],"notifications/initialized");
                            ("202 Accepted","",String::new())
                        }
                        _=>{
                            let result=if stage==2 {
                                assert_eq!(payload["method"],"tools/list");
                                json!({"tools":[{"name":"lookup","inputSchema":{"type":"object"}}]})
                            } else {
                                assert_eq!(payload["method"],"tools/call");
                                assert_eq!(payload["params"]["arguments"]["name"],"fixture-argument");
                                json!({"content":[{"type":"text","text":"fixture-private-result"}]})
                            };
                            ("200 OK","Content-Type: text/event-stream\r\n",
                             format!(": keepalive\r\n\r\ndata: {}\r\n\r\n",json!({"jsonrpc":"2.0","id":2,"result":result})))
                        }
                    }
                };
                if stage%4!=0 {
                    assert_eq!(headers["mcp-session-id"],"fixture-session");
                    assert_eq!(headers["mcp-protocol-version"],"2025-06-18");
                }
                let response=format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
                socket.get_mut().write_all(response.as_bytes()).await.unwrap();
            }
        });
        let tools=execute(&state,&server.id,None).await.unwrap();
        assert_eq!(tools["tools"][0]["name"],"lookup");
        let result=execute(&state,&server.id,Some(("lookup".into(),json!({"name":"fixture-argument"})))).await.unwrap();
        assert_eq!(result["content"][0]["text"],"fixture-private-result");
        fixture.await.unwrap();
        let (total,leaks)=state.with_db(|db|db.query_row(
            "SELECT count(*),sum(details_json LIKE '%fixture-%' OR message LIKE '%fixture-%') FROM technical_logs WHERE category='mcp_client'",
            [],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,i64>(1)?)))).unwrap();
        assert_eq!((total,leaks),(4,0));
        let changed=Server{target:format!("{target}-changed"),..server};
        let list=save(&state,changed,"",false).unwrap();
        assert!(!list[0].token_present);
        drop(state);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn stdio_launches_a_local_mcp_process() {
        let name=id();
        let dir=std::env::temp_dir();
        let db=dir.join(format!("cpt-mcp-{name}.sqlite3"));
        let script=dir.join(format!("cpt-mcp-{name}.ps1"));
        let state=AppState::open(&db).unwrap();
        std::fs::write(&script,r#"
while ($null -ne ($line = [Console]::ReadLine())) {
    $request = ConvertFrom-Json -InputObject $line
    if ($request.method -eq 'initialize') {
        [Console]::WriteLine('{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}}}}')
    } elseif ($request.method -eq 'tools/list') {
        [Console]::WriteLine('{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"local_fixture","inputSchema":{"type":"object"}}]}}')
        break
    }
}
"#).unwrap();
        #[cfg(windows)]
        let exe=std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        #[cfg(not(windows))]
        let exe=["/usr/bin/pwsh","/opt/microsoft/powershell/7/pwsh","/snap/bin/pwsh"].iter().map(std::path::PathBuf::from).find(|p|p.is_file()).expect("Test wymaga PowerShell 7 (pwsh)");
        let args=["-NoLogo","-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass","-File"].map(str::to_owned);
        let mut args=args.to_vec(); args.push(script.to_string_lossy().into());
        let cfg=Server{id:String::new(),name:"Local fixture".into(),transport:"stdio".into(),target:exe.to_string_lossy().into(),args,token_present:false};
        let server=save(&state,cfg,"",false).unwrap().remove(0);
        let result=execute(&state,&server.id,None).await.unwrap();
        assert_eq!(result["tools"][0]["name"],"local_fixture");
        drop(state);
        std::fs::remove_file(db).unwrap();
        std::fs::remove_file(script).unwrap();
    }
}

