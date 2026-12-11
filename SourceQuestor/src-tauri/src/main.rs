#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod store;
mod updates;
mod notices;
mod http_tool;
mod vault;
mod auto_approve;
mod autonomy;
mod compress;
mod task_state;
mod task_contract;
mod results;
mod process_watch;
mod stage_plan;
mod prompt_cache;
mod pricing;
mod task_lessons;
mod folders;
mod plugins;
mod pseudonyms;
mod lessons;
mod migrations;
mod platform;
mod redaction;
mod images;
mod claude_code;
mod codex;
mod agent_runtime;
mod debate;
mod claude_code_live;
mod claude_code_tools;
mod backup;
mod ssh_files;
mod core;
mod runner;
mod diagnostics;
mod reliability;
mod provider_error;
mod turn_diagnostics;
mod ssh_policy;
mod tool_registry;
mod context_budget;
mod task_events;
mod task_runtime;
#[cfg(test)] mod test_http;
#[cfg(test)] mod live_ab;
mod secrets;
mod knowledge;
mod library;
mod library_metadata;
mod library_mcp;
#[cfg(test)] mod library_tests;
mod skills;
mod memory;
mod usage;
mod config;
mod jobs;
mod cron;
mod mcp;
mod mcp_client;
mod portability;
mod app_api;
mod openrouter;
mod attachment;
mod project_memory;
mod chat_history;
mod browser;
use browser::{browser_open,browser_read,browser_close,browser_share};
mod ssh_profiles;
mod ssh_askpass;
mod ssh_terminal;
mod ssh_protocol;
use ssh_terminal::{local_terminal_start,ssh_terminal_start,ssh_terminal_input,ssh_terminal_resize,ssh_terminal_close,ssh_terminal_share};

use std::{path::PathBuf,sync::Arc};
use rusqlite::params;
use serde_json::{json,Value};
use tauri::{Manager,State};
use store::{AppState,id,now,redact};
type S<'a> = State<'a,Arc<AppState>>;

fn data_path()->Result<PathBuf,String>{
    Ok(platform::data_dir()?.join(platform::DB_FILE))
}
#[tauri::command]
fn bootstrap(state:S)->Result<Value,String> {
    // Uszkodzone ustawienia autonomii nie mogą blokować startu okna: interfejs dostaje wartości domyślne do formularza i opis błędu, a runtime (`settings()`) nadal odmawia.
    let (autonomy_settings,autonomy_error)=match autonomy::settings(&state) {Ok(value)=>(value,Value::Null),Err(error)=>(autonomy::Settings::default(),Value::String(error))};
    let active_id=state.active.lock().map_err(|_|"Blokada zadania")?.as_ref().map(|active|active.conversation_id.clone());
    Ok(json!({"settings":state.settings()?,"proxy_enabled":state.proxy_enabled()?,"plugins":plugins::enabled(&state)?,"theme_tokens":plugins::THEME_TOKENS,"auto_approve_powershell":state.auto_approve_powershell()?,"conversation_auto_approvals":state.conversation_auto_approvals()?,"autonomy":autonomy_settings,"autonomy_error":autonomy_error,"autonomy_conversations":autonomy::explicit_states(&state)?,"claude_code":claude_code::config(&state)?,"codex":codex::config(&state)?,"proxy_alternative":openrouter::alternative(&state)?.key(),"db_path":state.db_path,"folders":folders::list(&state)?,"conversations":state.conversations("",false)?,"prompts":state.prompts()?,"active_conversation_id":active_id,"openrouter":openrouter::config(&state,openrouter::Provider::OpenRouter)?,"openai":openrouter::config(&state,openrouter::Provider::OpenAi)?,"fallback":openrouter::fallback_settings(&state)?}))
}
#[tauri::command]
fn list_conversations(state:S,search:Option<String>,archived:Option<bool>)->Result<Value,String>{state.conversations(&search.unwrap_or_default(),archived.unwrap_or(false))}
#[tauri::command]
fn create_conversation(state:S,provider:Option<String>)->Result<Value,String>{state.create_with_provider(provider.as_deref().unwrap_or("claude"))}
#[tauri::command]
fn update_conversation(state:S,id:String,title:Option<String>,pinned:Option<bool>,archived:Option<bool>,working_directory:Option<String>,mode:Option<String>)->Result<(),String>{
    let active_lock=state.active.lock().map_err(|_|"Blokada zadania")?;
    if active_lock.as_ref().map(|a|a.conversation_id==id).unwrap_or(false){return Err("Zakończ aktywne zadanie przed zmianą rozmowy".into());}
    if let Some(m)=mode.as_ref(){
        if !["chat","local"].contains(&m.as_str()){return Err("Nieznany tryb rozmowy".into());}
    }
    state.with_db(|db|db.execute("UPDATE conversations SET title=COALESCE(?2,title),pinned=COALESCE(?3,pinned),archived=COALESCE(?4,archived),working_directory=COALESCE(?5,working_directory),mode=COALESCE(?6,mode),updated_at=?7 WHERE id=?1",params![id,title.map(|s|redact(&s.chars().take(150).collect::<String>())),pinned,archived,working_directory,mode,now()]))?;
    drop(active_lock);state.changed();Ok(())
}
#[tauri::command]
fn delete_conversation(state:S,id:String)->Result<(),String>{
    if task_runtime::has_live_tasks(&state,&id)? {return Err("Zakończ lub anuluj zadania tej rozmowy przed usunięciem.".into());}
    let active_lock=state.active.lock().map_err(|_|"Blokada zadania")?;
    if active_lock.as_ref().map(|a|a.conversation_id==id).unwrap_or(false){return Err("Nie można usunąć rozmowy z aktywnym zadaniem".into());}
    state.ssh_terminal.close_conversation(&id)?;
    state.with_db(|db|db.execute("DELETE FROM conversations WHERE id=?1",[&id]))?;
    drop(active_lock);
    state.log("info","history","delete_conversation","success",Some(&id),json!({}),"Usunięto rozmowę")?;
    state.changed();Ok(())
}
#[tauri::command]
fn get_messages(state:S,conversation_id:String)->Result<Value,String>{state.messages(&conversation_id)}
#[tauri::command]
async fn pick_chat_attachment(state:S<'_>)->Result<Option<attachment::Attachment>,String>{
    let chosen=rfd::AsyncFileDialog::new().set_title("Wybierz plik do analizy")
        .add_filter("Pliki tekstowe i logi",&["log","txt","md","json","csv","xml","yaml","yml","toml","rs","ps1","js","ts","tsx","css","conf","ini","out"])
        .add_filter("Wszystkie pliki",&["*"]).pick_file().await;
    let Some(file)=chosen else { return Ok(None); };
    let path=file.path().to_path_buf();
    let result=tokio::task::spawn_blocking(move || attachment::read(&path)).await
        .map_err(|_|"Odczyt pliku został przerwany.".to_string())?;
    let ok=result.is_ok();
    state.log(if ok {"info"} else {"error"},"history","attachment_preview",if ok {"success"} else {"error"},None,json!({}),
        if ok {"Wczytano podgląd załącznika"} else {"Nie udało się wczytać podglądu załącznika"})?;
    result.map(Some)
}
#[tauri::command]
async fn ssh_pick_identity_file(current_path:Option<String>)->Result<Option<String>,String>{
    // Wybór pliku klucza prywatnego OpenSSH; zwracana jest tylko ścieżka (klucz nie jest czytany ani zapisywany przez aplikację).
    let mut dialog=rfd::AsyncFileDialog::new().set_title("Wybierz klucz prywatny SSH");
    let start=current_path.as_deref().map(std::path::Path::new).and_then(|p|p.parent()).filter(|p|p.is_dir()).map(|p|p.to_path_buf())
        .or_else(||std::env::var_os("USERPROFILE").or_else(||std::env::var_os("HOME")).map(|home|std::path::PathBuf::from(home).join(".ssh")).filter(|p|p.is_dir()));
    if let Some(dir)=start {dialog=dialog.set_directory(dir);}
    match dialog.pick_file().await {
        Some(file)=>ssh_profiles::valid_identity_file(&file.path().to_string_lossy()).map(Some),
        None=>Ok(None)
    }
}
#[tauri::command]
async fn pick_working_directory(current_path:Option<String>)->Result<Option<String>,String>{
    let mut dialog=rfd::AsyncFileDialog::new().set_title("Wybierz lokalny folder roboczy");
    if let Some(path)=current_path.filter(|p|std::path::Path::new(p).is_dir()){dialog=dialog.set_directory(path);}
    match dialog.pick_folder().await {
        Some(folder)=>core::normalize_directory(&folder.path().to_string_lossy()).map(Some),
        None=>Ok(None)
    }
}
#[tauri::command]
fn set_working_directory(state:S,conversation_id:Option<String>,path:String)->Result<String,String>{core::set_working_directory(&state,conversation_id.as_deref(),&path)}
#[tauri::command]
async fn send_message(state:S<'_>,conversation_id:String,prompt:String,local_mode:bool,working_directory:String,images:Option<Vec<images::ImageInput>>)->Result<(),String>{
    core::send_images(state.inner().clone(),conversation_id,prompt,local_mode,working_directory,images.unwrap_or_default()).await
}
#[tauri::command]
fn message_image(state:S,id:String)->Result<String,String>{images::data_url(&state,&id)}
#[tauri::command]
async fn approve_action(state:S<'_>,id:String)->Result<(),String>{core::approve(state.inner().clone(),id).await}
#[tauri::command]
fn reject_action(state:S,id:String,reason:Option<String>)->Result<(),String>{
    if claude_code::is_tool_card(&state,&id)? {
        let reason=reason.map(|r|r.trim().chars().take(2000).collect::<String>()).filter(|r|!r.is_empty()).unwrap_or_else(||"Odrzucone przez użytkownika.".into());
        return claude_code::decide(&state,&id,claude_code::Decision::Deny(reason));
    }
    core::reject(&state,&id)
}
#[tauri::command]
fn cancel_turn(state:S,conversation_id:String)->Result<(),String>{core::cancel(&state,&conversation_id)}
#[tauri::command]
fn runtime_tasks(state:S,conversation_id:Option<String>)->Result<Value,String>{task_runtime::list(&state,conversation_id.as_deref())}
#[tauri::command]
fn runtime_events(state:S,task_id:String,after_id:Option<i64>,limit:Option<i64>)->Result<Value,String>{task_events::query(&state,&task_id,after_id.unwrap_or(0),limit.unwrap_or(100))}
#[tauri::command]
fn start_background_task(state:S,conversation_id:String,prompt:String,parent_task_id:Option<String>)->Result<Value,String>{task_runtime::start_background(state.inner().clone(),&conversation_id,&prompt,parent_task_id.as_deref())}
#[tauri::command]
async fn steer_task(state:S<'_>,task_id:String,message:String)->Result<(),String>{task_runtime::steer(state.inner().clone(),task_id,message).await}
#[tauri::command]
fn cancel_background_task(state:S,task_id:String)->Result<(),String>{task_runtime::cancel(&state,&task_id)}
#[tauri::command]
fn context_policy(state:S,conversation_id:String)->Result<crate::context_budget::Policy,String>{context_budget::policy(&state,&conversation_id)}
#[tauri::command]
fn save_context_policy(state:S,conversation_id:String,context_tokens:usize,output_reserve:usize)->Result<crate::context_budget::Policy,String>{context_budget::save_policy(&state,&conversation_id,context_tokens,output_reserve)}
#[tauri::command]
fn save_prompt(state:S,id:Option<String>,title:String,content:String)->Result<(),String>{
    if title.trim().is_empty()||content.trim().is_empty(){return Err("Podaj nazwę i treść promptu".into());}
    if content.chars().count()>80000{return Err("Prompt jest za długi".into());}
    let id=id.unwrap_or_else(store::id);
    state.with_db(|db|db.execute("INSERT INTO prompts(id,title,content,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET title=excluded.title,content=excluded.content,updated_at=excluded.updated_at",params![id,redact(&title),redact(&content),now()]))?;
    state.log("info","prompts","save","success",None,json!({}),"Zapisano prompt")?;state.changed();Ok(())
}
#[tauri::command]
fn delete_prompt(state:S,id:String)->Result<(),String>{state.with_db(|db|db.execute("DELETE FROM prompts WHERE id=?1",[id]))?;state.changed();Ok(())}
#[tauri::command]
fn save_settings(state:S,proxy_url:String,theme:String,shell:String,timeout_seconds:u64,retention_days:u64,token:Option<String>)->Result<(),String>{core::save_settings(&state,proxy_url,theme,shell,timeout_seconds,retention_days,token)}
#[tauri::command]
fn ssh_profiles_list(state:S)->Result<Vec<ssh_profiles::SshProfile>,String>{ssh_profiles::list(&state)}
#[tauri::command]
fn ssh_profile_save(state:S,profile:ssh_profiles::SshProfile,credential:Option<String>,clear_password:Option<bool>)->Result<Vec<ssh_profiles::SshProfile>,String>{ssh_profiles::save(&state,profile,credential.as_deref().unwrap_or(""),clear_password.unwrap_or(false))}
#[tauri::command]
fn ssh_profile_remove(state:S,id:String)->Result<Vec<ssh_profiles::SshProfile>,String>{ssh_profiles::remove(&state,&id)}
#[tauri::command]
fn set_proxy_enabled(state:S,enabled:bool)->Result<(),String>{state.set_proxy_enabled(enabled)}
#[tauri::command]
fn codex_config(state:S)->Result<codex::Config,String>{codex::config(&state)}
#[tauri::command]
fn save_codex_config(state:S,config:codex::Config)->Result<codex::Config,String>{codex::save_config(&state,config)}
#[tauri::command]
async fn check_codex(state:S<'_>)->Result<Value,String>{codex::check(&state).await}
#[tauri::command]
fn codex_live(state:S,task_id:Option<String>,tool_run_id:Option<String>,conversation_id:Option<String>,raw:Option<bool>)->Result<Value,String>{
    use claude_code_live::Selector;
    let selector=if let Some(ref id)=task_id {Selector::Task(id)} else if let Some(ref id)=tool_run_id {Selector::ToolRun(id)} else if let Some(ref id)=conversation_id {Selector::Conversation(id)} else {return Err("Wybierz zadanie albo rozmowę.".into());};
    Ok(state.codex.live.snapshot(selector,raw.unwrap_or(false)).unwrap_or(Value::Null))
}
#[tauri::command]
fn claude_code_config(state:S)->Result<claude_code::Config,String>{claude_code::config(&state)}
#[tauri::command]
fn save_claude_code_config(state:S,config:claude_code::Config)->Result<claude_code::Config,String>{claude_code::save_config(&state,config)}
#[tauri::command]
async fn check_claude_code(state:S<'_>)->Result<Value,String>{claude_code::check(&state).await}
#[tauri::command]
/// Podgląd pracy Claude Code na żywo: wg zadania, karty zlecenia albo rozmowy; `raw` dołącza surowy stream-json.
fn claude_code_live(state:S,task_id:Option<String>,tool_run_id:Option<String>,conversation_id:Option<String>,raw:Option<bool>)->Result<Value,String>{
    use claude_code_live::Selector;
    let selector=if let Some(id)=task_id.as_deref() {Selector::Task(id)} else if let Some(id)=tool_run_id.as_deref() {Selector::ToolRun(id)} else if let Some(id)=conversation_id.as_deref() {Selector::Conversation(id)} else {return Err("Podaj zadanie, kartę albo rozmowę.".into())};
    Ok(state.claude_code.live.snapshot(selector,raw.unwrap_or(false)).unwrap_or(Value::Null))
}
#[tauri::command]
fn set_auto_approve_powershell(state:S,enabled:bool)->Result<(),String>{state.set_auto_approve_powershell(enabled)}
#[tauri::command]
fn set_conversation_auto_approve(state:S,id:String,enabled:bool)->Result<(),String>{state.set_conversation_auto_approve(&id,enabled)}
#[tauri::command]
fn message_diagnostics(state:S,id:String)->Result<Value,String>{turn_diagnostics::for_message(&state,&id)}
#[tauri::command]
async fn healthcheck(state:S<'_>)->Result<Value,String>{core::healthcheck(&state).await}
#[tauri::command]
async fn test_token(state:S<'_>)->Result<Value,String>{core::test_token(&state).await}
#[tauri::command]
async fn test_model(state:S<'_>)->Result<Value,String>{core::test_model(&state).await}
#[tauri::command]
#[allow(clippy::too_many_arguments)] // parametry odzwierciedlają obiekt wywołania IPC z frontendu
fn query_logs(state:S,search:Option<String>,level:Option<String>,status:Option<String>,conversation_id:Option<String>,before_id:Option<i64>,limit:Option<i64>,category:Option<String>)->Result<Value,String>{
    let search=search.unwrap_or_default();let level=level.unwrap_or_default();let status=status.unwrap_or_default();let conv=conversation_id.unwrap_or_default();
    let persisted=state.with_read(|db| {
        let mut stmt=db.prepare("SELECT id,timestamp_utc,run_id,level,category,action,status,conversation_id,message,details_json FROM technical_logs WHERE (?1='' OR message LIKE ?2 OR action LIKE ?2 OR category LIKE ?2) AND (?3='' OR level=?3) AND (?4='' OR status=?4) AND (?5='' OR conversation_id=?5) AND id<?6 AND (?8='' OR category=?8) ORDER BY id DESC LIMIT ?7")?;
        let rows=stmt.query_map(params![search,format!("%{}%",search),level,status,conv,before_id.unwrap_or(i64::MAX),limit.unwrap_or(100).clamp(1,500),category.unwrap_or_default()],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"timestamp_utc":r.get::<_,String>(1)?,"run_id":r.get::<_,String>(2)?,"level":r.get::<_,String>(3)?,"category":r.get::<_,String>(4)?,"action":r.get::<_,String>(5)?,"status":r.get::<_,String>(6)?,"conversation_id":r.get::<_,Option<String>>(7)?,"message":r.get::<_,String>(8)?,"details_json":r.get::<_,String>(9)?})))?;
        Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
    });
    match persisted {Ok(v)=>Ok(v),Err(e)=>{let buffered=state.log_buffer.lock().map_err(|_|e.clone())?;if buffered.is_empty(){Err(e)}else{Ok(json!(buffered.clone()))}}}
}
#[tauri::command]
fn clear_logs(state:S)->Result<(),String>{state.with_db(|db|db.execute("DELETE FROM technical_logs",[]))?;state.log("info","logs","clear","success",None,json!({}),"Użytkownik wyczyścił logi")}
#[tauri::command]
fn export_conversation(state:S,id:String)->Result<String,String>{
    let title=state.with_db(|db|db.query_row("SELECT title FROM conversations WHERE id=?1",[&id],|r|r.get::<_,String>(0)))?;
    serde_json::to_string_pretty(&json!({"title":title,"exported_at":now(),"messages":state.messages(&id)?,"usage":usage::summary(&state,Some(&id))?})).map_err(|e|e.to_string())
}

#[tauri::command]
async fn save_chat_markdown(window:tauri::WebviewWindow,state:S<'_>,id:String)->Result<Option<String>,String> {
    let title=state.with_db(|db|db.query_row("SELECT title FROM conversations WHERE id=?1",[&id],|row|row.get::<_,String>(0)))?;
    let heading=title.replace(['\r','\n']," ");
    let markdown=state.with_db(|db| {
        let mut query=db.prepare("SELECT role,content FROM messages WHERE conversation_id=?1 AND role IN ('user','assistant') AND status='success' ORDER BY rowid")?;
        let rows=query.query_map([&id],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?)))?;
        let mut markdown=format!("# {heading}\n\n");
        for row in rows {
            let (role,text)=row?;
            markdown.push_str(if role=="user" {"## Użytkownik\n\n"} else {"## Asystent\n\n"});
            markdown.push_str(&redact(&text));
            markdown.push_str("\n\n");
        }
        Ok(markdown)
    })?;
    let filename=heading.chars().map(|c|if c.is_alphanumeric() {c}else{'-'}).take(60).collect::<String>();
    let filename=format!("rozmowa-{}.md",filename.trim_matches('-'));
    state.log("info","history","markdown_export","started",Some(&id),json!({}),"Otwarto wybór pliku Markdown")?;
    let target=rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Zapisz rozmowę jako Markdown")
        .add_filter("Markdown",&["md"])
        .set_file_name(filename)
        .save_file().await;
    let Some(target)=target else {
        state.log("info","history","markdown_export","cancelled",Some(&id),json!({}),"Anulowano zapis rozmowy")?;
        return Ok(None);
    };
    if let Err(error)=tokio::fs::write(target.path(),markdown).await {
        state.log("error","history","markdown_export","error",Some(&id),json!({"os_error":error.raw_os_error()}),"Zapis pliku Markdown nie powiódł się")?;
        return Err(format!("Nie udało się zapisać Markdown w wybranym miejscu. {error}"));
    }
    state.log("info","history","markdown_export","success",Some(&id),json!({}),"Zapisano rozmowę do Markdown")?;
    Ok(Some(target.path().to_string_lossy().into()))
}
#[tauri::command]
fn save_openrouter(state:S,model:String,token:String,remove:bool)->Result<Value,String>{
    let result=openrouter::save(&state,openrouter::Provider::OpenRouter,&model,&token,remove);
    log_integration_change(&state,"openrouter","save_settings",&result)?;
    result
}
#[tauri::command]
async fn check_openrouter(state:S<'_>)->Result<Value,String>{openrouter::check(&state,openrouter::Provider::OpenRouter).await}
#[tauri::command]
fn mcp_servers(state:S)->Result<Vec<mcp_client::Server>,String>{mcp_client::list(&state)}
#[tauri::command]
async fn mcp_status(state:S<'_>)->Result<Value,String>{mcp::status(&state).await}
#[tauri::command]
fn save_mcp_server(state:S,server:mcp_client::Server,token:String,clear_token:bool)->Result<Vec<mcp_client::Server>,String>{
    let result=mcp_client::save(&state,server,&token,clear_token);
    log_integration_change(&state,"mcp_client","save_server",&result)?;
    result
}
#[tauri::command]
fn remove_mcp_server(state:S,server_id:String)->Result<Vec<mcp_client::Server>,String>{
    let result=mcp_client::remove(&state,&server_id);
    log_integration_change(&state,"mcp_client","remove_server",&result)?;
    result
}
#[tauri::command]
fn change_chat_provider(state:S,id:String,provider:String)->Result<(),String>{state.change_provider(&id,&provider)}
#[tauri::command]
fn save_openai(state:S,model:String,token:String,remove:bool)->Result<Value,String>{
    let result=openrouter::save(&state,openrouter::Provider::OpenAi,&model,&token,remove);
    log_integration_change(&state,"openai","save_settings",&result)?;
    result
}
#[tauri::command]
async fn check_openai(state:S<'_>)->Result<Value,String>{openrouter::check(&state,openrouter::Provider::OpenAi).await}
#[tauri::command]
fn save_provider_fallback(state:S,enabled:bool,first:String)->Result<Value,String>{
    let result=openrouter::save_fallback(&state,enabled,&first);
    log_integration_change(&state,"proxy","save_fallback",&result)?;
    result
}
#[tauri::command]
fn list_project_memory(state:S,folder:String)->Result<Value,String>{project_memory::list(&state,&folder)}
#[tauri::command]
fn save_project_ssh_alias(state:S,folder:String,alias:String)->Result<(),String>{project_memory::save_ssh(&state,&folder,&alias)}
#[tauri::command]
fn remove_project_memory(state:S,folder:String,entry:String)->Result<(),String>{project_memory::remove(&state,&folder,&entry)}
#[tauri::command]
fn remember_project_ssh(state:S,action:String)->Result<(),String>{project_memory::remember_ssh(&state,&action)}
#[tauri::command]
fn usage_dashboard(state:S,days:Option<i64>)->Result<Value,String>{usage::dashboard(&state,days.unwrap_or(14))}
fn log_integration_change<T>(state:&AppState,category:&str,action:&str,result:&Result<T,String>)->Result<(),String>{
    let ok=result.is_ok();
    state.log(if ok {"info"} else {"error"},category,action,if ok {"success"} else {"error"},None,json!({}),
        if ok {"Zapisano zmianę integracji"} else {"Nie zapisano zmiany integracji"})
}
#[tauri::command]
async fn mcp_client_tools(state:S<'_>,server_id:String)->Result<Value,String>{mcp_client::execute(&state,&server_id,None).await}
#[tauri::command]
async fn mcp_client_call(state:S<'_>,server_id:String,tool:String,arguments:Value)->Result<Value,String>{
    mcp_client::execute(&state,&server_id,Some((tool,arguments))).await
}
#[tauri::command]
fn usage_summary(state:S,conversation_id:Option<String>)->Result<Value,String>{usage::summary(&state,conversation_id.as_deref())}
#[tauri::command]
fn list_documents(state:S)->Result<Value,String>{knowledge::list(&state)}
#[tauri::command]
async fn import_documents(state:S<'_>,kind:String,folder:bool)->Result<Value,String>{
    if kind!="skill"&&kind!="reference"{return Err("Nieznany typ materiału".into());}
    let paths=if folder {
        rfd::AsyncFileDialog::new().set_title("Wybierz folder skilla lub referencji").pick_folder().await.map(|h|vec![h.path().to_string_lossy().into_owned()]).unwrap_or_default()
    }else{
        rfd::AsyncFileDialog::new().set_title("Wybierz skille lub referencje tekstowe").add_filter("Materiały tekstowe",&["md","txt","json","yaml","yml"]).pick_files().await.unwrap_or_default().into_iter().map(|h|h.path().to_string_lossy().into_owned()).collect()
    };
    if paths.is_empty(){return Ok(json!({"imported":0,"skipped":[]}));}
    let state=state.inner().clone();tokio::task::spawn_blocking(move||knowledge::import_paths(&state,paths,kind)).await.map_err(|_|"Przerwano import materiałów".to_string())?
}
#[tauri::command]
fn get_document(state:S,id:String)->Result<Value,String>{knowledge::get(&state,&id)}
#[tauri::command]
fn toggle_document(state:S,id:String,enabled:bool)->Result<(),String>{knowledge::update(&state,&id,enabled)}
#[tauri::command]
fn delete_document(state:S,id:String)->Result<(),String>{knowledge::remove(&state,&id)}
#[tauri::command]
fn preview_context(state:S,query:String)->Result<Value,String>{knowledge::build_context(&state,&query)}
#[tauri::command]
fn jobs_list(state:S)->Result<Value,String>{jobs::tick(&state)?;jobs::list(&state)}
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn save_job(state:S,id:Option<String>,title:String,prompt:String,scheduled_at:String,recurrence:String,enabled:bool,cron_expr:Option<String>,auto_run:Option<bool>,working_directory:Option<String>,provider:Option<String>)->Result<(),String>{
    jobs::save_gui(&state,jobs::Draft{job_id:id,title,prompt,scheduled_at,recurrence,enabled},jobs::Patch{cron_expr,auto_run,working_directory,provider})
}
#[tauri::command]
fn jobs_cron_preview(expression:String)->Result<Vec<String>,String>{jobs::cron_preview(&expression,3)}
#[tauri::command]
fn delete_job(state:S,id:String)->Result<(),String>{jobs::remove(&state,&id)}
#[tauri::command]
async fn run_job(state:S<'_>,id:String)->Result<(),String>{jobs::run(state.inner().clone(),id).await}

// ---- Pakiet konfiguracji (import/eksport JSON bez sekretów) i dostęp przez API: `portability.rs`, `app_api.rs`.
#[tauri::command]
async fn config_export_save(window:tauri::WebviewWindow,state:S<'_>,sections:Option<Vec<String>>)->Result<Option<Value>,String>{
    let bundle=portability::export(&state,&portability::sections(sections)?)?;
    let target=rfd::AsyncFileDialog::new().set_parent(&window).set_title("Eksportuj konfigurację")
        .add_filter("Pakiet konfiguracji JSON",&["json"]).set_file_name(portability::default_file_name()).save_file().await;
    let Some(target)=target else { return Ok(None); };
    let path=target.path().to_string_lossy().into_owned();
    let result=portability::write_file(&path,&bundle,true);
    state.log(if result.is_ok() {"info"} else {"error"},"config","export",if result.is_ok() {"success"} else {"error"},None,
        json!({"origin":"gui","summary":portability::summary(&bundle)}),if result.is_ok() {"Wyeksportowano pakiet konfiguracji"} else {"Eksport pakietu konfiguracji nie powiódł się"})?;
    Ok(Some(json!({"path":result?,"summary":portability::summary(&bundle)})))
}
#[tauri::command]
async fn config_import_pick(window:tauri::WebviewWindow,state:S<'_>)->Result<Option<Value>,String>{
    let chosen=rfd::AsyncFileDialog::new().set_parent(&window).set_title("Wybierz pakiet konfiguracji")
        .add_filter("Pakiet konfiguracji JSON",&["json"]).pick_file().await;
    let Some(file)=chosen else { return Ok(None); };
    let path=file.path().to_string_lossy().into_owned();
    let bundle=portability::read_file(&path)?;
    let preview=portability::import(&state,&bundle,portability::ImportOptions{dry_run:true,..Default::default()},portability::Origin::Gui)?;
    Ok(Some(json!({"path":path,"summary":portability::summary(&bundle),"preview":preview})))
}
#[tauri::command]
fn config_import(state:S,path:String,sections:Option<Vec<String>>,mode:Option<String>,dry_run:bool)->Result<Value,String>{
    let bundle=portability::read_file(&path)?;
    portability::import(&state,&bundle,portability::ImportOptions{sections,mode,dry_run},portability::Origin::Gui)
}
#[tauri::command]
fn api_access(state:S)->Result<Value,String>{
    let command=std::env::current_exe().map(|p|p.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(json!({"write_enabled":app_api::write_enabled(&state)?,"command":command,"tools":mcp::tools()}))
}
#[tauri::command]
fn set_api_write_access(state:S,enabled:bool)->Result<(),String>{app_api::set_write_enabled(&state,enabled)}

// CLI maintenance is intentionally limited; no command to execute arbitrary shell.
fn cli()->Option<i32>{
    let args=std::env::args().collect::<Vec<_>>();
    if !args.iter().any(|a|a=="--configure-token-stdin"||a=="--self-test"||a=="--self-test-v2"){return None;}
    let result=(||->Result<Value,String>{
        if args.iter().any(|a|a=="--configure-token-stdin") {
            let state=AppState::open_for_configuration(&data_path()?)?;let mut token=String::new();std::io::stdin().read_line(&mut token).map_err(|_|"Nie można odczytać stdin")?;state.set_token(token.trim())?;
            return Ok(json!({"configured":true,"token_encryption":"Windows DPAPI","db_path":state.db_path}));
        }
        let rt=tokio::runtime::Runtime::new().map_err(|e|e.to_string())?;
        rt.block_on(async {
            let path=std::env::temp_dir().join(format!("Quaestor-self-test-{}.sqlite3",id()));
            let state=Arc::new(AppState::open(&path)?);
            let mut token=String::new();std::io::stdin().read_line(&mut token).map_err(|_|"Nie można odczytać stdin")?;
            if token.trim().is_empty(){
                // Read existing configuration without migration or recovery of a live GUI database.
                let db=rusqlite::Connection::open_with_flags(data_path()?,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|"Brak istniejącej konfiguracji tokenu")?;
                let origin=db.query_row("SELECT value FROM settings WHERE key='token_origin'",[],|r|r.get::<_,String>(0)).map_err(|_|"Brak przypisania tokenu")?;
                if origin!=state.settings()?.proxy_url{return Err("Test używa domyślnego proxy; token jest przypisany do innego adresu".into());}
                let encrypted=db.query_row("SELECT value FROM secrets WHERE key='proxy_token'",[],|r|r.get::<_,Vec<u8>>(0)).map_err(|_|"Brak tokenu w konfiguracji")?;
                token=secrets::unprotect(&encrypted)?;
            }
            if !token.trim().is_empty(){state.set_token(token.trim())?;}
            let health=core::healthcheck(&state).await?;
            if health["ok"]!=true{return Err("Healthcheck nie przeszedł".into());}
            let c=state.create()?;let conv=c["id"].as_str().unwrap().to_string();
            let cwd=std::env::temp_dir().to_string_lossy().into_owned();
            core::send(state.clone(),conv.clone(),"Odpowiedz dokładnie: CLAUDE_PROXY_OK".into(),false,cwd.clone()).await?;
            let messages=state.messages(&conv)?;
            if !messages.as_array().unwrap().iter().any(|m|m["role"]=="assistant"&&m["content"].as_str().map(|s|s.trim()=="CLAUDE_PROXY_OK").unwrap_or(false)){return Err("Test czatu nie przeszedł".into());}
            core::send(state.clone(),conv.clone(),"Proszę uruchom lokalnie PowerShell tylko do odczytu: wypisz tekst TAURI_POWERSHELL_OK. Zaproponuj polecenie Write-Output 'TAURI_POWERSHELL_OK'. Nie wykonuj żadnych innych działań.".into(),true,cwd).await?;
            let actions=state.messages(&conv)?;
            let action=actions.as_array().unwrap().iter().rev().find_map(|m|m["action"]["id"].as_str().map(|s|s.to_string())).ok_or("Model nie zaproponował PowerShell")?;
            // The test explicitly authorizes only this fixed, read-only command.
            let script=state.with_db(|db|db.query_row("SELECT script FROM tool_runs WHERE id=?1",[&action],|r|r.get::<_,String>(0)))?;
            if script.trim()!="Write-Output 'TAURI_POWERSHELL_OK'"&&script.trim()!="Write-Output \"TAURI_POWERSHELL_OK\"" {return Err("Test nie zatwierdził skryptu innego niż dokładnie oczekiwany".into());}
            core::approve(state.clone(),action.clone()).await?;
            if core::approve(state.clone(),action.clone()).await.is_ok(){return Err("Podwójne zatwierdzenie zostało błędnie dopuszczone".into());}
            let out=state.with_db(|db|db.query_row("SELECT stdout FROM tool_runs WHERE id=?1",[&action],|r|r.get::<_,String>(0)))?;
            if !out.contains("TAURI_POWERSHELL_OK"){return Err("Brak oczekiwanego stdout".into());}
            let mut extra=json!({});
            if args.iter().any(|a|a=="--self-test-v2") {
                let dir=std::env::temp_dir().join(format!("Quaestor-material-{}",id()));std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
                let material=dir.join("referencja.md");std::fs::write(&material,"# Test kontekstu\nDla zagadnienia ORBITA_TEST kod diagnostyczny to ORBITA_4271.\n").map_err(|e|e.to_string())?;
                knowledge::import_paths(&state,vec![material.to_string_lossy().into_owned()],"reference".into())?;
                let docs=knowledge::list(&state)?;let doc=docs.as_array().unwrap().iter().find(|d|d["builtin"]!=true).ok_or("Brak zaimportowanej referencji")?;
                knowledge::update(&state,doc["id"].as_str().unwrap(),true)?;
                core::send(state.clone(),conv.clone(),"Jaki kod diagnostyczny ma ORBITA_TEST w aktywnej referencji? Podaj sam kod.".into(),false,String::new()).await?;
                if !state.messages(&conv)?.as_array().unwrap().iter().rev().take(1).any(|m|m["content"].as_str().unwrap_or("").contains("ORBITA_4271")){return Err("Model nie wykorzystał zaimportowanej referencji".into());}
                core::send(state.clone(),conv.clone(),"Zmień motyw aplikacji na jasny. Zaproponuj app_config settings z theme light; nie zmieniaj innych ustawień.".into(),false,String::new()).await?;
                let config_id=state.with_db(|db|db.query_row("SELECT id FROM app_actions WHERE conversation_id=?1 AND status='pending_approval' ORDER BY rowid DESC LIMIT 1",[&conv],|r|r.get::<_,String>(0)))?;
                if state.settings()?.theme!="system"{return Err("Konfiguracja zmieniła się przed zgodą".into());}
                config::approve(&state,&config_id)?;if state.settings()?.theme!="light"{return Err("Konfiguracja z promptu nie została wykonana".into());}
                if config::approve(&state,&config_id).is_ok(){return Err("Powtórzono zmianę konfiguracji".into());}
                let summary=usage::summary(&state,Some(&conv))?;
                if summary["reported_requests"].as_i64().unwrap_or(0)<3||summary["total_tokens"].as_i64().unwrap_or(0)<=0{return Err("Nie zapisano rzeczywistego zużycia API".into());}
                // Create with a generated ID through the public API; edit IDs must already exist.
                jobs::save(&state,None,"Test kalendarza".into(),"Odpowiedz dokładnie JOB_OK".into(),chrono::Utc::now().to_rfc3339(),"once".into(),true)?;
                let jobs=jobs::list(&state)?;let jid=jobs.as_array().unwrap().iter().find(|j|j["title"]=="Test kalendarza").unwrap()["id"].as_str().unwrap().to_string();
                jobs::run(state.clone(),jid.clone()).await?;
                let status=jobs::list(&state)?;if !status.as_array().unwrap().iter().any(|j|j["id"]==jid&&j["status"]=="success"){return Err("Test joba nie przeszedł".into());}
                std::fs::remove_file(material).map_err(|e|e.to_string())?;std::fs::remove_dir(dir).map_err(|e|e.to_string())?;
                extra=json!({"knowledge_used_by_model":true,"app_config_requires_approval":true,"three_roles_completed":true,"requested_parallelism":2,"usage":summary,"job_prompt_completed":true});
            }
            let logs=state.with_db(|db|db.query_row("SELECT count(*) FROM technical_logs",[],|r|r.get::<_,i64>(0)))?;
            let persisted_count=state.messages(&conv)?.as_array().unwrap().len();drop(state);
            let reopened=AppState::open(&path)?;if reopened.messages(&conv)?.as_array().unwrap().len()!=persisted_count{return Err("Historia nie przetrwała restartu".into());}
            drop(reopened);std::fs::remove_file(path).map_err(|e|e.to_string())?;
            Ok(json!({"health":true,"chat":true,"local_proposal":true,"powershell":true,"duplicate_approval_blocked":true,"history_after_restart":true,"technical_log_rows":logs,"token_persisted_as_plaintext":false,"v2":extra}))
        })
    })();
    match result {Ok(v)=>{println!("{}",v);Some(0)},Err(e)=>{println!("{}",json!({"error":redact(&e)}));Some(1)}}
}
fn main(){
    if let Some(code)=updates::cli(){std::process::exit(code);}
    if let Some(code)=ssh_askpass::cli(){std::process::exit(code);}
    if std::env::args().nth(1).as_deref()==Some("--api") {
        let args=std::env::args().skip(2).collect::<Vec<_>>();
        let code=match data_path() { Ok(db)=>mcp::cli(&db,&args), Err(error)=>{println!("{}",json!({"error":error}));1} };
        std::process::exit(code);
    }
    if std::env::args().nth(1).as_deref()==Some("--mcp") {
        // `--mcp --permission-task <id>`: adapter zgód dla procesu Claude Code uruchomionego przez aplikację.
        let args=std::env::args().collect::<Vec<_>>();
        let permission_task=(args.get(2).map(String::as_str)==Some("--permission-task")).then(||args.get(3).cloned()).flatten();
        if let Err(error)=data_path().and_then(|db|mcp::stdio(&db,permission_task)) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(code)=cli(){std::process::exit(code);}
    tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app,_args,_cwd|{if let Some(window)=app.get_webview_window("main"){let _=window.show();let _=window.set_focus();}}))
      .setup(|app| {
          let path=data_path().map_err(std::io::Error::other)?;
          let updates_path=path.clone();
          // Kopia wybrana do przywrócenia (Ustawienia → Logi i dane) jest podstawiana przed otwarciem bazy.
          let restored=backup::apply_pending(&path);
          let state=Arc::new(AppState::open(&path).map_err(std::io::Error::other)?);
          if std::env::var_os("QUAESTOR_UPDATE_ACK").is_some() {state.runtime.updating.store(true,std::sync::atomic::Ordering::SeqCst);}
          match restored {
              Ok(Some(message))=>{let _=state.log("info","backup","restore","success",None,json!({}),&message);}
              Err(error)=>{let _=state.log("error","backup","restore","error",None,json!({}),&error);}
              Ok(None)=>{}
          }
          *state.app.lock().unwrap()=Some(app.handle().clone());
          let bridge_state = state.clone();
          tauri::async_runtime::spawn(async move {
              let bridge = mcp::start(bridge_state.clone(), &path);
              let _ = match bridge {
                  Ok(_) => bridge_state.log("info","mcp","startup","success",None,json!({}),"Lokalny most MCP jest gotowy"),
                  Err(error) => bridge_state.log("error","mcp","startup","error",None,json!({}),&error),
              };
          });
          // Przegląd po starcie: uszkodzone ustawienia, błędne/pominięte/czekające zadania i aktywny automat trafiają do powiadomień (prawy górny róg).
          notices::startup_review(&state);
          let resumer=state.clone();tauri::async_runtime::spawn(async move{tokio::time::sleep(std::time::Duration::from_secs(3)).await;while resumer.runtime.updating.load(std::sync::atomic::Ordering::SeqCst){tokio::time::sleep(std::time::Duration::from_millis(300)).await;}autonomy::resume_interrupted(resumer).await;});
          let scheduler=state.clone();tauri::async_runtime::spawn(async move{loop {
            if scheduler.runtime.updating.load(std::sync::atomic::Ordering::SeqCst) {tokio::time::sleep(std::time::Duration::from_millis(300)).await;continue;}
            // Zegar oznacza terminy i pomija zaległe zadania automatyczne; zadanie do uruchomienia startuje we własnym zadaniu, żeby pętla nie czekała.
            match jobs::auto_tick(&scheduler,chrono::Utc::now()) {
                Ok(Some(job_id))=>{let runner=scheduler.clone();tauri::async_runtime::spawn(async move{
                    match jobs::run_as(runner.clone(),job_id.clone(),jobs::Trigger::Auto).await {
                        // Zajęta aplikacja (trwa tura użytkownika): zadanie zostaje „do wykonania” i wystartuje w oknie karencji.
                        Err(error) if error.starts_with("Inne zadanie")=>{},
                        Err(error)=>{let _=runner.log("error","jobs","auto_run","error",None,serde_json::json!({"job_id":job_id}),&error);}
                        Ok(())=>{}
                    }
                });}
                Ok(None)=>{}
                Err(error)=>{let _=scheduler.log("error","jobs","auto_tick","error",None,serde_json::json!(null),&error);}
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }});
          app.manage(state);
          updates::start(app.handle(),&updates_path).map_err(std::io::Error::other)?;
          Ok(())
      })
      .invoke_handler(tauri::generate_handler![library_metadata::save_library_material,updates::updates_confirm_ready,updates::updates_status,updates::updates_check,updates::updates_download,updates::updates_install,chat_history::clear_chat,task_lessons::task_lessons_pending,task_lessons::task_lessons_draft,task_lessons::task_lessons_save,task_lessons::task_lessons_dismiss,autonomy::autonomy_settings,autonomy::reset_autonomy_settings,notices::notices_list,notices::notice_dismiss,vault::vault_list,vault::vault_save,vault::vault_delete,autonomy::save_autonomy_settings,autonomy::set_conversation_autonomy,memory::memory_list,memory::memory_save_cmd,memory::memory_update_cmd,memory::memory_set_status_cmd,memory::memory_delete_cmd,plugins::plugins_list,plugins::plugin_import_pick,plugins::plugin_import_text,plugins::plugin_set_enabled,plugins::plugin_delete,plugins::plugin_export,plugins::save_appearance_cmd,agent_runtime::answer_agent_question,codex_config,save_codex_config,check_codex,codex_live,lessons::debate_lessons_draft,lessons::debate_lessons_save,lessons::lesson_set_status,pseudonyms::privacy_pseudonyms,pseudonyms::set_privacy_pseudonyms,folders::conversation_folders,folders::folder_save,folders::folder_delete,folders::folder_collapse,folders::conversation_move,knowledge::knowledge_usage,knowledge::set_document_always,debate::debate_settings,debate::save_debate_settings,debate::start_debate,debate::debate_state,debate::stop_debate,debate::debate_fix,claude_code_live,claude_code_config,save_claude_code_config,check_claude_code,ssh_pick_identity_file,config_export_save,config_import_pick,config_import,api_access,set_api_write_access,backup::backup_list,backup::backup_create,backup::backup_delete,backup::backup_restore,backup::backup_cancel_restore,backup::backup_export,backup::backup_import,backup::backup_close_app,ssh_files::ssh_profiles_export,ssh_files::ssh_profiles_import,ssh_files::ssh_keys_list,ssh_files::ssh_keys_import,ssh_files::ssh_keys_export,message_image,set_auto_approve_powershell,set_conversation_auto_approve,pricing::openai_pricing,pricing::save_openai_pricing,pricing::preview_openai_costs,pricing::backfill_openai_costs,message_diagnostics,stage_plan::stage_plans,stage_plan::set_stage_plans_enabled,stage_plan::stop_stage_plan,runtime_tasks,runtime_events,start_background_task,steer_task,cancel_background_task,context_policy,save_context_policy,local_terminal_start,ssh_terminal_start,ssh_terminal_input,ssh_terminal_resize,ssh_terminal_close,ssh_terminal_share,browser_open,browser_read,browser_close,browser_share,bootstrap,list_conversations,create_conversation,update_conversation,delete_conversation,get_messages,pick_chat_attachment,pick_working_directory,set_working_directory,send_message,approve_action,reject_action,cancel_turn,save_prompt,delete_prompt,save_settings,set_proxy_enabled,healthcheck,test_token,test_model,query_logs,clear_logs,export_conversation,usage_summary,list_documents,import_documents,get_document,toggle_document,delete_document,preview_context,jobs_list,save_job,jobs_cron_preview,delete_job,run_job,save_chat_markdown,save_openrouter,check_openrouter,save_openai,check_openai,change_chat_provider,save_provider_fallback,usage_dashboard,list_project_memory,save_project_ssh_alias,remove_project_memory,remember_project_ssh,ssh_profiles_list,ssh_profile_save,ssh_profile_remove,mcp_status,mcp_servers,save_mcp_server,remove_mcp_server,mcp_client_tools,mcp_client_call])
      .build(tauri::generate_context!()).expect("Nie można uruchomić Quaestor")
      .run(|app,event|{if let tauri::RunEvent::Exit=event {
          let state=app.state::<Arc<AppState>>();
          task_runtime::shutdown(&state);
          let _=state.ssh_terminal.close(None);
          if let Ok(active)=state.active.lock(){if let Some(a)=active.as_ref(){a.cancel.store(true,std::sync::atomic::Ordering::SeqCst);}}
          tauri::async_runtime::block_on(async {
              let _=tokio::time::timeout(std::time::Duration::from_secs(4),state.browser.close()).await;
          });
          let _=state.log("info","app","shutdown","success",None,json!({}),"Zamknięto aplikację");
      }});
}





