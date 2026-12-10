//! Adapter Codex App Server (JSON-RPC/stdio). Wspólne zgody i podgląd z Claude Code.
use crate::{agent_runtime, claude_code::{Decision, Event}, store::AppState};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::{HashMap, BTreeMap}, path::{Path,PathBuf}, sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}, time::Duration};
use tokio::{io::{AsyncBufReadExt,AsyncReadExt,AsyncWriteExt,BufReader}, sync::{mpsc,oneshot}};

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub struct Config {
    pub enabled:bool, pub binary:String, pub model:String, pub effort:String,
    pub permission_mode:String, pub add_dirs:Vec<String>, pub timeout_minutes:u64, pub system_append:String,
}
impl Default for Config { fn default()->Self {Self {enabled:false,binary:String::new(),model:String::new(),effort:"high".into(),permission_mode:"manual".into(),add_dirs:vec![],timeout_minutes:30,system_append:String::new()}} }
pub fn config(state:&AppState)->Result<Config,String> {
    use rusqlite::OptionalExtension;
    let raw:Option<String>=state.with_read(|db|db.query_row("SELECT value FROM settings WHERE key='codex.config'",[],|r|r.get(0)).optional())?;
    raw.map(|r|serde_json::from_str(&r).map_err(|_|"Uszkodzone ustawienia Codexa.".into())).unwrap_or_else(||Ok(Config::default()))
}
pub fn save_config(state:&AppState,mut c:Config)->Result<Config,String> {
    c.binary=c.binary.trim().into(); c.model=c.model.trim().into();
    if c.binary.len()>1024 || c.binary.chars().any(char::is_control) || c.model.len()>100 || !c.model.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_.".contains(&b)) {return Err("Nieprawidłowa ścieżka lub model Codexa.".into());}
    if !["low","medium","high","xhigh"].contains(&c.effort.as_str()) || !["manual","acceptEdits","plan"].contains(&c.permission_mode.as_str()) || !(1..=240).contains(&c.timeout_minutes) {return Err("Nieprawidłowy wysiłek, tryb zgód lub limit czasu Codexa.".into());}
    if c.add_dirs.len()>50 || c.add_dirs.iter().any(|p|!Path::new(p).is_absolute()||p.chars().any(char::is_control)) || c.system_append.chars().count()>20000 {return Err("Sprawdź dodatkowe foldery i długość instrukcji Codexa.".into());}
    state.with_db(|db|db.execute("INSERT INTO settings(key,value) VALUES('codex.config',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[serde_json::to_string(&c).unwrap()]))?;
    state.changed(); Ok(c)
}
pub fn resolve_binary(c:&Config)->Result<PathBuf,String> {
    if !c.binary.is_empty() {return Path::new(&c.binary).is_file().then(||PathBuf::from(&c.binary)).ok_or("Nie znaleziono programu Codex pod podaną ścieżką.".into());}
    let names=if cfg!(windows) {vec!["codex.exe","codex.cmd"]} else {vec!["codex"]};
    let mut paths=vec![];
    if let Some(path)=std::env::var_os("PATH") {for dir in std::env::split_paths(&path) {for n in &names {paths.push(dir.join(n));}}}
    if let Some(h)=std::env::var_os(if cfg!(windows){"USERPROFILE"}else{"HOME"}) {let h=PathBuf::from(h);for n in &names {paths.push(h.join(".local/bin").join(n));paths.push(h.join(".cargo/bin").join(n));}}
    if let Some(a)=std::env::var_os("APPDATA") {paths.push(PathBuf::from(a).join("npm/codex.cmd"));}
    paths.into_iter().find(|p|p.is_file()).ok_or("Zainstaluj Codex CLI i wykonaj codex login albo podaj ścieżkę programu w Ustawienia → Codex.".into())
}
fn environment()->BTreeMap<String,String> {
    // Poświadczeniami zarządza Codex. Nie dziedziczymy kluczy modeli z procesu Quaestor.
    let mut env=crate::claude_code::environment(&crate::claude_code::Config::default());
    env.retain(|k,_|!k.starts_with("CLAUDE_") && !k.starts_with("ANTHROPIC_") && k!="OPENAI_API_KEY");
    for k in ["CODEX_HOME","HOME"] {if let Ok(v)=std::env::var(k) {env.insert(k.into(),v);}}
    env
}
fn command(binary:&Path)->tokio::process::Command {
    #[cfg(windows)]
    let mut cmd=if binary.extension().is_some_and(|e|e.eq_ignore_ascii_case("cmd")) {let mut c=tokio::process::Command::new("cmd.exe");c.args(["/d","/c"]).arg(binary);c} else {tokio::process::Command::new(binary)};
    #[cfg(not(windows))] let mut cmd=tokio::process::Command::new(binary);
    cmd.env_clear().envs(environment()).kill_on_drop(true);
    #[cfg(windows)] cmd.creation_flags(0x08000000);
    #[cfg(unix)] cmd.process_group(0);
    cmd
}
struct Tree(Option<u32>);
impl Drop for Tree {fn drop(&mut self) {if let Some(pid)=self.0 {
    #[cfg(windows)] {use std::os::windows::process::CommandExt;let _=std::process::Command::new("taskkill.exe").args(["/T","/F","/PID",&pid.to_string()]).creation_flags(0x08000000).output();}
    #[cfg(unix)] unsafe {libc::kill(-(pid as i32),libc::SIGKILL);}
}}}
enum Control {Reply(Value),Steer(String,oneshot::Sender<Result<(),String>>)}
#[derive(Default)] pub struct Sessions {inner:Mutex<HashMap<String,mpsc::UnboundedSender<Control>>>,pub live:crate::claude_code_live::Live}
impl Sessions {
    pub fn active(&self,t:&str)->bool {self.inner.lock().is_ok_and(|m|m.contains_key(t))}
    pub async fn steer(&self,t:&str,text:String)->Result<(),String> {
        let sender=self.inner.lock().map_err(|_|"Blokada sesji Codexa")?.get(t).cloned().ok_or("Sesja Codexa już się zakończyła.")?;
        let (tx,rx)=oneshot::channel(); sender.send(Control::Steer(text,tx)).map_err(|_|"Codex nie przyjmuje korekty.")?;
        tokio::time::timeout(Duration::from_secs(15),rx).await.map_err(|_|"Codex nie potwierdził korekty w 15 s.")?.map_err(|_|"Sesja zakończona przed korektą.".to_string())?
    }
}
struct Registration {state:Arc<AppState>,task:String}
impl Drop for Registration {fn drop(&mut self) {self.state.codex.inner.lock().ok().map(|mut m|m.remove(&self.task));agent_runtime::interrupt_pending(&self.state,&self.task);}}

fn thread_params(c:&Config,cwd:&str,task:&str,exe:&Path,resume:Option<&str>)->Value {
    let mut p=json!({"cwd":cwd,"approvalPolicy":if c.permission_mode=="plan" {"never"}else if c.permission_mode=="manual" {"untrusted"} else {"on-request"},"sandbox":if c.permission_mode=="plan" {"read-only"} else {"workspace-write"},"approvalsReviewer":"user",
        "config":{"mcp_servers":{"quaestor":{"command":exe,"args":["--mcp","--permission-task",task]}},"sandbox_workspace_write":{"writable_roots":c.add_dirs}},
        "developerInstructions":format!("{}\n{}\n{}",crate::claude_code_tools::PROMPT_NOTE,crate::library::NOTE,c.system_append)});
    if !c.model.is_empty() {p["model"]=json!(c.model);}
    if let Some(id)=resume {p["threadId"]=json!(id);p["excludeTurns"]=json!(true);}
    p
}
fn approval_card(v:&Value)->Option<Value> {
    let p=&v["params"];let method=v["method"].as_str()?;
    let (name,input)=match method {
        "item/commandExecution/requestApproval" => ("Polecenie",json!({"command":p["command"],"reason":p["reason"],"network":p["networkApprovalContext"]})),
        "item/fileChange/requestApproval" => ("Zmiana plików",json!({"changes":p["changes"],"reason":p["reason"],"grantRoot":p["grantRoot"]})),
        "item/tool/requestUserInput" => ("Pytanie do użytkownika",json!({"questions":p["questions"]})),
        _=>return None,
    };
    Some(json!({"tool_name":name,"tool_use_id":p["itemId"],"input":input,"request_kind":if method=="item/tool/requestUserInput" {"question"}else{"approval"}}))
}
async fn line(reader:&mut BufReader<tokio::process::ChildStdout>)->Result<Value,String> {
    let mut buf=vec![];
    let count=(&mut *reader).take(2_000_001).read_until(b'\n',&mut buf).await.map_err(|e|e.to_string())?;
    if count==0 {return Err("Codex zakończył połączenie przed wynikiem.".into());}
    if count>2_000_000 {return Err("Komunikat Codexa przekroczył 2 MB.".into());}
    serde_json::from_slice(&buf).map_err(|_|"Codex zwrócił nieprawidłowy JSON.".into())
}
async fn write(stdin:&mut tokio::process::ChildStdin,value:&Value)->Result<(),String> {stdin.write_all(format!("{value}\n").as_bytes()).await.map_err(|e|format!("Połączenie z Codexem: {e}"))}

/// Weryfikacja nie wysyła promptu modelowi: initialize + account/read.
pub async fn check(state:&AppState)->Result<Value,String> {
    let c=config(state)?;let binary=match resolve_binary(&c) {Ok(b)=>b,Err(e)=>return Ok(json!({"login_ok":false,"error":e}))};
    let result=async {
        let version=tokio::time::timeout(Duration::from_secs(15),command(&binary).arg("--version").output()).await.map_err(|_|"Brak odpowiedzi codex --version")?.map_err(|e|e.to_string())?;
        if !version.status.success() {return Err("Nie można odczytać wersji Codexa.".into());}
        let mut child=command(&binary).args(["app-server","--listen","stdio://"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e|e.to_string())?;
        let _tree=Tree(child.id());let mut stdin=child.stdin.take().ok_or("Brak stdin")?;let mut reader=BufReader::new(child.stdout.take().ok_or("Brak stdout")?);
        write(&mut stdin,&json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"oait","version":"0.5.1"}}})).await?;
        loop {let r=line(&mut reader).await?;if r["id"]==1 {if r.get("error").is_some(){return Err(r["error"].to_string());}break;}}
        write(&mut stdin,&json!({"method":"initialized"})).await?;
        write(&mut stdin,&json!({"id":2,"method":"account/read","params":{"refreshToken":false}})).await?;
        loop {let r=line(&mut reader).await?;if r["id"]==2 {if r.get("error").is_some(){return Err(r["error"].to_string());}
            let ok=r["result"]["account"].is_object() || r["result"]["requiresOpenaiAuth"]==false;
            return Ok(json!({"binary":binary,"version":String::from_utf8_lossy(&version.stdout).trim(),"login_ok":ok,"model":c.model,"error":if ok {Value::Null} else {json!("Wykonaj codex login w terminalu.")}}));}}
    };
    match tokio::time::timeout(Duration::from_secs(30),result).await {Ok(Ok(v))=>Ok(v),Ok(Err(e))=>Ok(json!({"login_ok":false,"error":crate::store::redact(&e),"binary":binary})),Err(_)=>Ok(json!({"login_ok":false,"error":"Codex nie odpowiedział w 30 s."}))}
}

pub async fn chat_turn(state:Arc<AppState>,conv:&str,task:&str,prompt:&str,images:&[crate::images::ImageInput],cancel:Arc<AtomicBool>)->Result<(),String> {
    let c=config(&state)?;if !c.enabled {return Err("Włącz integrację w Ustawienia → Codex.".into());}
    let (cwd,resume):(String,Option<String>)=state.with_read(|db|db.query_row("SELECT working_directory,codex_thread_id FROM conversations WHERE id=?1",[conv],|r|Ok((r.get(0)?,r.get(1)?))))?;
    if !Path::new(&cwd).is_dir() {return Err("Wybierz istniejący folder roboczy dla Codexa.".into());}
    let binary=resolve_binary(&c)?;let exe=std::env::current_exe().map_err(|e|e.to_string())?;
    let request=crate::store::id();crate::usage::start(&state,&request,Some(conv),"codex_chat")?;
    state.codex.live.start_codex(task,conv);
    let result=tokio::time::timeout(Duration::from_secs(c.timeout_minutes*60),run(state.clone(),&Job{conv,task,prompt,images,cwd:&cwd,resume:resume.as_deref(),config:&c,binary:&binary,exe:&exe},cancel.clone())).await.unwrap_or_else(|_|Err("Codex przekroczył limit czasu.".into()));
    let ok=result.is_ok();let cancelled=cancel.load(Ordering::SeqCst);
    state.codex.live.finish(task,if ok {"finished"} else if cancelled {"cancelled"} else {"error"},result.as_ref().err().map(String::as_str).unwrap_or("Zakończono pracę Codexa"),None);
    let _=crate::usage::finish(&state,&request,if ok {"success"} else if cancelled {"cancelled"} else {"error"},result.as_ref().ok());
    result.map(|_|())
}
/// Jedna tura Codexa: rozmowa, zadanie, treść, obrazy, folder, wznawiany wątek, konfiguracja oraz ścieżki do `codex` i do tej aplikacji.
#[derive(Clone,Copy)]
struct Job<'a> {conv:&'a str,task:&'a str,prompt:&'a str,images:&'a [crate::images::ImageInput],cwd:&'a str,resume:Option<&'a str>,config:&'a Config,binary:&'a Path,exe:&'a Path}
async fn run(state:Arc<AppState>,job:&Job<'_>,cancel:Arc<AtomicBool>)->Result<Value,String> {
    let Job{conv,task,prompt,images,cwd,resume,config:c,binary,exe}=*job;
    let mut child=command(binary).args(["app-server","--listen","stdio://"]).current_dir(cwd).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e|format!("Nie można uruchomić Codexa: {e}"))?;
    let _tree=Tree(child.id());let mut stdin=child.stdin.take().ok_or("Brak stdin Codexa")?;let mut reader=BufReader::new(child.stdout.take().ok_or("Brak stdout Codexa")?);
    // Czytaj stderr na bieżąco, z ograniczeniem pamięci i bez blokowania strumienia.
    let mut stderr=child.stderr.take().ok_or("Brak stderr")?;
    let stderr_task=tokio::spawn(async move {let mut b=[0;4096];while let Ok(n)=stderr.read(&mut b).await {if n==0 {break;}}});
    struct Abort(tokio::task::JoinHandle<()>);impl Drop for Abort {fn drop(&mut self){self.0.abort();}}
    let _stderr=Abort(stderr_task);
    let (tx,mut rx)=mpsc::unbounded_channel();
    {let mut sessions=state.codex.inner.lock().map_err(|_|"Blokada sesji")?;if sessions.len()>=2 {return Err("Codex ma już dwa działające zadania.".into());}sessions.insert(task.into(),tx.clone());}
    let _registration=Registration {state:state.clone(),task:task.into()};
    write(&mut stdin,&json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"oait","version":"0.5.1"}}})).await?;
    let mut thread=String::new();let mut turn=String::new();let mut next_id=100u64;let mut steering:HashMap<u64,oneshot::Sender<Result<(),String>>>=HashMap::new();
    let mut items:HashMap<String,Value>=HashMap::new();let mut usage=Value::Null;let mut effective_model=c.model.clone();
    loop {
        tokio::select! {
            _=crate::core::cancelled(cancel.clone())=>{
                // Najpierw przerwij turę natywnie. Po krótkim oczekiwaniu Tree domyka proces i potomków.
                if !turn.is_empty() {
                    let _=tokio::time::timeout(Duration::from_secs(3),async {
                        write(&mut stdin,&json!({"id":99999,"method":"turn/interrupt","params":{"threadId":thread,"turnId":turn}})).await?;
                        loop {let value=line(&mut reader).await?;if value["method"]=="turn/completed" {break;}}
                        Ok::<(),String>(())
                    }).await;
                }
                return Err("Zatrzymano pracę Codexa.".into());
            },
            control=rx.recv()=>match control {
                Some(Control::Reply(reply))=>write(&mut stdin,&reply).await?,
                Some(Control::Steer(text,ack))=>{
                    if turn.is_empty() {let _=ack.send(Err("Poczekaj na rozpoczęcie tury Codexa.".into()));continue;}
                    next_id+=1;write(&mut stdin,&json!({"id":next_id,"method":"turn/steer","params":{"threadId":thread,"expectedTurnId":turn,"input":[{"type":"text","text":text}]}})).await?;steering.insert(next_id,ack);
                },None=>return Err("Zamknięto sterowanie Codexa.".into())
            },
            response=line(&mut reader)=>{
                let v=response?;state.codex.live.raw(task,&v.to_string());
                if v.get("method").is_none() {
                    if let Some(id)=v["id"].as_u64() {if let Some(ack)=steering.remove(&id) {let _=ack.send(if v.get("error").is_some(){Err(crate::store::redact(&v["error"].to_string()))}else{Ok(())});continue;}}
                    if v.get("error").is_some() {return Err(format!("Codex: {}",crate::store::redact(&v["error"].to_string())));}
                    if v["id"]==1 {
                        write(&mut stdin,&json!({"method":"initialized"})).await?;
                        write(&mut stdin,&json!({"id":2,"method":if resume.is_some(){"thread/resume"}else{"thread/start"},"params":thread_params(c,cwd,task,exe,resume)})).await?;
                    } else if v["id"]==2 {
                        thread=v["result"]["thread"]["id"].as_str().ok_or("Codex nie zwrócił id sesji.")?.into();
                        if let Some(model)=v["result"]["model"].as_str() {effective_model=model.to_string();}
                        state.with_db(|db|db.execute("UPDATE conversations SET codex_thread_id=?2 WHERE id=?1",params![conv,thread]))?;
                        agent_runtime::event(&state,"codex",task,conv,&Event::Init {session_id:thread.clone(),model:effective_model.clone(),mcp_connected:true});
                        let knowledge=crate::knowledge::for_turn_tools(&state,conv,prompt,"codex",true)?;let handoff=agent_runtime::handoff(&state,conv,"codex")?;
                        let text=format!("{knowledge}\n{handoff}\n\n{prompt}");
                        let mut input=vec![json!({"type":"text","text":text})];
                        input.extend(images.iter().map(|i|json!({"type":"image","url":format!("data:{};base64,{}",i.mime,i.data)})));
                        write(&mut stdin,&json!({"id":3,"method":"turn/start","params":{"threadId":thread,"input":input,"effort":c.effort}})).await?;
                    } else if v["id"]==3 {turn=v["result"]["turn"]["id"].as_str().unwrap_or_default().into();}
                    continue;
                }
                let method=v["method"].as_str().unwrap_or_default();let p=&v["params"];
                if v.get("id").is_some() {
                    let mut request=v.clone();
                    if method=="item/fileChange/requestApproval" {if let Some(item)=items.get(p["itemId"].as_str().unwrap_or_default()){request["params"]["changes"]=item["changes"].clone();}}
                    if let Some(card)=approval_card(&request) {
                        let question=card["request_kind"]=="question";
                        let (s,t,a,id,sender)=(state.clone(),task.to_string(),"codex",v["id"].clone(),tx.clone());
                        tokio::spawn(async move {let decision=agent_runtime::permission(s,&t,a,card).await;
                            let result=if question {if let Ok(Decision::Answer(answers))=decision {answers}else{json!({"answers":{}})}}else{json!({"decision":if matches!(decision,Ok(Decision::Allow)){"accept"}else{"decline"}})};
                            let _=sender.send(Control::Reply(json!({"id":id,"result":result})));});
                    } else {
                        // Nie udajemy odpowiedzi użytkownika na nieobsługiwane pytania ani przyznania nowych uprawnień.
                        write(&mut stdin,&json!({"id":v["id"],"error":{"code":-32601,"message":"Quaestor nie obsługuje tego pytania. Przekaż je użytkownikowi w wiadomości."}})).await?;
                    }
                    continue;
                }
                match method {
                    "turn/started"=>turn=p["turn"]["id"].as_str().unwrap_or_default().into(),
                    "item/started"=>{let item=&p["item"];let id=item["id"].as_str().unwrap_or_default().to_string();items.insert(id.clone(),item.clone());
                        if matches!(item["type"].as_str(),Some("commandExecution"|"fileChange"|"mcpToolCall")) {agent_runtime::event(&state,"codex",task,conv,&Event::ToolUse {id,name:item["type"].as_str().unwrap_or_default().into(),input:item.clone()});}},
                    "item/completed"=>{let item=&p["item"];let id=item["id"].as_str().unwrap_or_default();
                        if item["type"]=="agentMessage" {let text=item["text"].as_str().unwrap_or_default();if !text.is_empty(){state.append_provider(conv,"assistant",text,"success",Some("codex"),Some(&effective_model))?;state.codex.live.text(task,id,text,false);}}
                        else if matches!(item["type"].as_str(),Some("commandExecution"|"fileChange"|"mcpToolCall")) {
                            let failed=matches!(item["status"].as_str(),Some("failed"|"declined"))||item["exitCode"].as_i64().is_some_and(|n|n!=0);
                            let out=crate::claude_code_live::cut(item["aggregatedOutput"].as_str().unwrap_or_else(||item["status"].as_str().unwrap_or("Zakończono")),16000);
                            state.with_db(|db|db.execute("UPDATE tool_runs SET status=?3,stdout=?4 WHERE external_id=?1 AND kind='codex_tool' AND conversation_id IN (?2,(SELECT conversation_id FROM runtime_tasks WHERE id=?5)) AND status='running'",params![id,conv,if failed{"error"}else{"success"},out,task]))?;
                            agent_runtime::event(&state,"codex",task,conv,&Event::ToolResult {tool_use_id:id.into(),content:out,is_error:failed});state.changed();
                        }items.remove(id);},
                    "item/agentMessage/delta"=>state.codex.live.text(task,p["itemId"].as_str().unwrap_or_default(),p["delta"].as_str().unwrap_or_default(),true),
                    "thread/tokenUsage/updated"=>{let u=&p["tokenUsage"]["last"];usage=json!({"input_tokens":u["inputTokens"],"output_tokens":u["outputTokens"],"cache_read_input_tokens":u["cachedInputTokens"],"total_tokens":u["totalTokens"]});},
                    "turn/completed"=>{let status=p["turn"]["status"].as_str().unwrap_or_default();if status!="completed" {return Err(format!("Codex: {status}. {}",crate::store::redact(&p["turn"]["error"].to_string())));}return Ok(json!({"usage":usage,"model":effective_model}));},
                    "error"=>{if p["willRetry"]!=true {return Err(format!("Codex: {}",crate::store::redact(&p["error"].to_string())));}},
                    _=>{}
                }
            }
        }
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn policies_and_approval_preview_do_not_bypass_host() {
        let c=Config::default();let p=thread_params(&c,"C:/work","T",Path::new("C:/oait.exe"),None);
        assert_eq!(p["approvalPolicy"],"untrusted");assert_eq!(p["sandbox"],"workspace-write");assert_eq!(p["approvalsReviewer"],"user");
        let plan=thread_params(&Config {permission_mode:"plan".into(),..Default::default()},"C:/work","T",Path::new("C:/oait.exe"),None);assert_eq!(plan["approvalPolicy"],"never");assert_eq!(plan["sandbox"],"read-only");
        assert_eq!(p["config"]["mcp_servers"]["quaestor"]["args"][2],"T");
        let card=approval_card(&json!({"method":"item/commandExecution/requestApproval","params":{"itemId":"I","command":"echo ok"}})).unwrap();assert_eq!(card["input"]["command"],"echo ok");
        assert!(approval_card(&json!({"method":"item/permissions/requestApproval"})).is_none());
    }
    #[test] fn config_is_isolated_and_validated() {
        let d=tempfile::tempdir().unwrap();let s=AppState::open(&d.path().join("t.sqlite3")).unwrap();let mut c=Config::default();c.enabled=true;save_config(&s,c.clone()).unwrap();assert_eq!(config(&s).unwrap(),c);assert!(!crate::claude_code::config(&s).unwrap().enabled);
        c.permission_mode="never".into();assert!(save_config(&s,c).is_err());
    }
    fn fixture()->(tempfile::TempDir,Arc<AppState>,String) {
        let d=tempfile::tempdir().unwrap();let root=d.path();
        std::fs::write(root.join("fixture.cjs"),include_str!("codex_fixture.cjs")).unwrap();
        #[cfg(windows)] let binary={
            let node=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Wydanie/browser-runtime/node.exe");
            assert!(node.is_file(),"Brak Node w docelowym Wydanie");
            let path=root.join("fixture.cmd");std::fs::write(&path,format!("@echo off\r\n\"{}\" \"{}\"\r\n",node.display(),root.join("fixture.cjs").display())).unwrap();path
        };
        #[cfg(unix)] let binary={use std::os::unix::fs::PermissionsExt;let path=root.join("fixture");std::fs::write(&path,format!("#!/bin/sh\nexec node '{}'\n",root.join("fixture.cjs").display())).unwrap();std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o755)).unwrap();path};
        let state=Arc::new(AppState::open(&root.join("test.sqlite3")).unwrap());
        save_config(&state,Config {enabled:true,binary:binary.to_string_lossy().into(),timeout_minutes:1,..Default::default()}).unwrap();
        let conv=state.create_with_provider("codex").unwrap()["id"].as_str().unwrap().to_string();
        state.with_db(|db|db.execute("UPDATE conversations SET working_directory=?2 WHERE id=?1",params![conv,root.to_string_lossy()])).unwrap();
        (d,state,conv)
    }
    async fn wait_card(state:&AppState,conv:&str)->String {
        tokio::time::timeout(Duration::from_secs(20),async {
            loop {let messages=state.messages(conv).unwrap();if let Some(id)=messages.as_array().unwrap().iter().find(|m|m["action"]["status"]=="pending_approval").and_then(|m|m["action"]["id"].as_str()) {break id.to_string();}tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("Codex powinien wyświetlić kartę zgody")
    }
    #[tokio::test] async fn protocol_approval_steering_and_resume_are_correlated() {
        let (d,state,conv)=fixture();
        for allow in [true,false] {
            let cancel=Arc::new(AtomicBool::new(false));let task=crate::task_runtime::begin_foreground(&state,&conv,cancel.clone()).unwrap();
            let (s,c,t)=(state.clone(),conv.clone(),task.clone());
            let work=tokio::spawn(async move {chat_turn(s,&c,&t,"TEST",&[],cancel).await});
            let card=wait_card(&state,&conv).await;
            assert_eq!(state.provider(&conv).unwrap(),"codex");
            state.codex.steer(&task,"Korekta fixture".into()).await.unwrap();
            agent_runtime::decide(&state,&card,if allow{Decision::Allow}else{Decision::Deny("Nie wykonuj".into())}).unwrap();
            work.await.unwrap().unwrap();assert!(!state.codex.active(&task));
            assert!(agent_runtime::decide(&state,&card,Decision::Allow).is_err(),"Nie można drugi raz wydać tej samej zgody");
            crate::task_runtime::finish_foreground(&state,&task,Ok(())).unwrap();
        }
        let calls=std::fs::read_to_string(d.path().join("calls.jsonl")).unwrap();assert!(calls.contains("thread/resume")&&calls.contains("turn/steer")&&calls.contains("expectedTurnId"));
        assert_eq!(state.with_read(|db|db.query_row("SELECT codex_thread_id FROM conversations WHERE id=?1",[&conv],|r|r.get::<_,String>(0))).unwrap(),"cx-fixture");
        assert!(state.messages(&conv).unwrap().to_string().contains("Odrzucone fixture"));
    }
    #[tokio::test] async fn cancellation_clears_pending_approvals_and_process_registration() {
        let (_d,state,conv)=fixture();let cancel=Arc::new(AtomicBool::new(false));let task=crate::task_runtime::begin_foreground(&state,&conv,cancel.clone()).unwrap();
        let (s,c,t,stop)=(state.clone(),conv.clone(),task.clone(),cancel.clone());
        let work=tokio::spawn(async move {chat_turn(s,&c,&t,"HOLD",&[],stop).await});
        let card=wait_card(&state,&conv).await;cancel.store(true,Ordering::SeqCst);
        assert!(tokio::time::timeout(Duration::from_secs(10),work).await.unwrap().unwrap().is_err());
        assert!(!state.codex.active(&task));assert!(state.agent_approvals.0.lock().unwrap().is_empty());
        assert!(agent_runtime::decide(&state,&card,Decision::Allow).is_err());
        assert_eq!(state.codex.live.snapshot(crate::claude_code_live::Selector::Task(&task),false).unwrap()["phase"],"cancelled");
    }
    #[tokio::test] #[ignore = "Wymaga zainstalowanego Codexa; nie wysyła promptu do modelu"]
    async fn installed_app_server_handshake() {
        let d=tempfile::tempdir().unwrap();let s=AppState::open(&d.path().join("t.sqlite3")).unwrap();
        let binary=std::env::var("CPT_CODEX_TEST_BINARY").expect("Podaj CPT_CODEX_TEST_BINARY");
        save_config(&s,Config {binary,..Default::default()}).unwrap();let result=check(&s).await.unwrap();
        assert!(result["version"].as_str().is_some_and(|v|v.contains("codex")),"{}",result["error"]);
        assert!(result["login_ok"].is_boolean());
    }
    #[tokio::test] async fn questions_require_answers_and_do_not_auto_approve() {
        let (_d,state,conv)=fixture();let cancel=Arc::new(AtomicBool::new(false));let task=crate::task_runtime::begin_foreground(&state,&conv,cancel.clone()).unwrap();
        let (s,c,t)=(state.clone(),conv.clone(),task.clone());let work=tokio::spawn(async move {chat_turn(s,&c,&t,"QUESTION",&[],cancel).await});
        let card=wait_card(&state,&conv).await;
        assert!(agent_runtime::decide(&state,&card,Decision::Allow).is_err());
        assert!(agent_runtime::answer(&state,&card,HashMap::new()).is_err());
        agent_runtime::answer(&state,&card,HashMap::from([("choice".into(),"Opcja A".into())])).unwrap();
        work.await.unwrap().unwrap();assert!(state.agent_approvals.0.lock().unwrap().is_empty());
    }
    #[test] fn switching_agents_preserves_sessions_and_passes_recent_context() {
        let (_d,state,conv)=fixture();
        state.with_db(|db|db.execute("UPDATE conversations SET claude_session_id='claude-s',codex_thread_id='codex-s' WHERE id=?1",[&conv])).unwrap();
        state.append_provider(&conv,"assistant","Wdrożono zmianę w pliku A","success",Some("claude_code"),None).unwrap();
        assert!(agent_runtime::handoff(&state,&conv,"codex").unwrap().contains("Wdrożono zmianę"));
        state.change_provider(&conv,"claude_code").unwrap();state.change_provider(&conv,"codex").unwrap();
        let sessions:(String,String)=state.with_read(|db|db.query_row("SELECT claude_session_id,codex_thread_id FROM conversations WHERE id=?1",[&conv],|r|Ok((r.get(0)?,r.get(1)?)))).unwrap();assert_eq!(sessions,("claude-s".into(),"codex-s".into()));
        state.append_provider(&conv,"assistant","Kontynuuję","success",Some("codex"),None).unwrap();assert!(agent_runtime::handoff(&state,&conv,"codex").unwrap().is_empty());
    }
}
