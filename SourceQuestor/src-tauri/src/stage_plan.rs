//! B6: opt-in linear plans. Each command and verification remains an ordinary approval card.
use crate::{core::{self,Exec,Staged,StepOutcome},store::{AppState,id,now}};
use rusqlite::{params,Connection,OptionalExtension};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{sync::{Arc,atomic::{AtomicBool,Ordering}},time::Duration};

pub const INSTRUCTIONS:&str="PLAN ETAPÓW (opcjonalny): gdy użytkownik włączył plan w panelu zadania, możesz zaproponować stage_plan. Podaj explanation, target (local/shared_terminal), working_directory i 1–8 stages. Każdy etap: title, command, verify_command (wyłącznie odczyt potwierdzający rzeczywisty stan; exit 0 tylko po spełnieniu warunku), timeout_seconds 1–7200. Backend wykonuje sekwencję polecenie→weryfikacja, z osobnymi zwykłymi zgodami, bez wywołań modelu pomiędzy krokami. Zgoda na plan nie zastępuje zgód na polecenia. Błąd/Stop/restart/zmiana kierunku zatrzymuje plan. Nie planuj automatycznych ponowień migracji ani rollbacku. Po przerwaniu najpierw odczytaj rzeczywisty stan; zaproponuj nowy plan dopiero na tej podstawie. Kopia i jej odczytowa weryfikacja muszą poprzedzać etap zmieniający system.";

#[derive(Clone,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {pub title:String,pub command:String,pub verify_command:String,pub timeout_seconds:u64}
#[derive(Clone,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {pub explanation:String,pub target:String,pub working_directory:String,pub stages:Vec<Stage>}
impl Draft {
    pub fn validate(&self)->Result<(),String> {
        if self.explanation.trim().is_empty() || self.explanation.len()>4000 || self.working_directory.len()>4096 || self.stages.is_empty() || self.stages.len()>8 {return Err("Plan: wymagane 1–8 etapów i opis do 4000 bajtów.".into());}
        for s in &self.stages {
            crate::process_watch::Spec{target:self.target.clone(),timeout_seconds:s.timeout_seconds}.validate()?;
            if s.title.trim().is_empty() || s.title.len()>300 || s.command.trim().is_empty() || s.verify_command.trim().is_empty() || s.command.len()>12000 || s.verify_command.len()>12000 {return Err("Etap wymaga tytułu, polecenia i weryfikacji (polecenia do 12 KB).".into());}
            if crate::autonomy::is_destructive(&s.verify_command) || crate::autonomy::egress_reason(&s.verify_command,true).is_some() {return Err("Weryfikacja nie może być poleceniem destrukcyjnym ani operacją na danych wrażliwych. Zaproponuj odczyt stanu.".into());}
            if self.target=="shared_terminal" {crate::ssh_protocol::validate_script(&s.command)?;crate::ssh_protocol::validate_script(&s.verify_command)?;}
        }
        if self.target=="shared_terminal" && !self.working_directory.is_empty(){return Err("Plan terminala wymaga pustego working_directory.".into());}Ok(())
    }
}
pub fn install(db:&Connection)->rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS stage_plans(
        id TEXT PRIMARY KEY,conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        run_id TEXT NOT NULL,status TEXT NOT NULL,reason TEXT NOT NULL DEFAULT '',payload BLOB NOT NULL,public_json TEXT NOT NULL,
        target TEXT NOT NULL,cwd TEXT NOT NULL,grant_token TEXT,user_rowid INTEGER NOT NULL,
        current_stage INTEGER NOT NULL DEFAULT 0,phase TEXT NOT NULL DEFAULT 'action',created_at TEXT NOT NULL,started_at TEXT,
        max_steps INTEGER NOT NULL,max_minutes INTEGER NOT NULL,max_cost REAL NOT NULL,baseline_cost REAL NOT NULL);
        CREATE UNIQUE INDEX IF NOT EXISTS one_active_stage_plan ON stage_plans(conversation_id) WHERE status='active';
        CREATE TABLE IF NOT EXISTS stage_plan_actions(
        tool_run_id TEXT PRIMARY KEY REFERENCES tool_runs(id) ON DELETE CASCADE,
        plan_id TEXT NOT NULL REFERENCES stage_plans(id) ON DELETE CASCADE,stage_index INTEGER NOT NULL,phase TEXT NOT NULL,
        UNIQUE(plan_id,stage_index,phase));")
}
pub fn enabled(state:&AppState,conv:&str)->Result<bool,String> {
    Ok(state.with_read(|db|db.query_row("SELECT value FROM settings WHERE key=?1",[format!("stage_plans:{conv}")],|r|r.get::<_,String>(0)).optional())?.as_deref()==Some("1"))
}
pub fn enable(state:&AppState,conv:&str,on:bool)->Result<(),String> {
    let _boundary=state.runtime.boundary.lock().map_err(|_|"Blokada planu")?;
    state.with_db(|db|{db.query_row("SELECT id FROM conversations WHERE id=?1",[conv],|r|r.get::<_,String>(0))?;db.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![format!("stage_plans:{conv}"),if on{"1"}else{"0"}])})?;
    if !on {stop_conversation(state,conv,"Wyłączono wykonywanie planów.")?;}state.changed();Ok(())
}
pub fn add_schema(state:&AppState,conv:&str,schema:&mut Value,local:bool,shared:bool)->Result<(),String> {
    if !local || !enabled(state,conv)? {return Ok(());}
    let stage=json!({"type":"object","properties":{"title":{"type":"string"},"command":{"type":"string"},"verify_command":{"type":"string"},"timeout_seconds":{"type":"integer"}},"required":["title","command","verify_command","timeout_seconds"],"additionalProperties":false});
    schema["properties"]["proposal"]["anyOf"].as_array_mut().ok_or("Brak schematu planu")?.push(core::tagged_schema("stage_plan",json!({"explanation":{"type":"string"},"target":{"type":"string","enum":[if shared{"shared_terminal"}else{"local"}]},"working_directory":{"type":"string"},"stages":{"type":"array","items":stage}}),&["explanation","target","working_directory","stages"]));Ok(())
}
struct Plan {id:String,conv:String,status:String,run_id:String,draft:Draft,cwd:String,grant:Option<String>,user_rowid:i64,index:usize,phase:String}
fn load(state:&AppState,plan:&str)->Result<Plan,String> {
    let (conv,status,run_id,payload,cwd,grant,user_rowid,index,phase)=state.with_read(|db|db.query_row("SELECT conversation_id,status,run_id,payload,cwd,grant_token,user_rowid,current_stage,phase FROM stage_plans WHERE id=?1",[plan],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,Vec<u8>>(3)?,r.get::<_,String>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,i64>(6)?,r.get::<_,usize>(7)?,r.get::<_,String>(8)?))))?;
    let draft:Draft=serde_json::from_str(&crate::secrets::unprotect(&payload)?).map_err(|_|"Niepoprawny zapis planu")?;draft.validate()?;
    Ok(Plan{id:plan.into(),conv,status,run_id,draft,cwd,grant,user_rowid,index,phase})
}
fn link(state:&AppState,action:&str)->Result<Option<(String,usize,String)>,String> {
    state.with_read(|db|db.query_row("SELECT plan_id,stage_index,phase FROM stage_plan_actions WHERE tool_run_id=?1",[action],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional())
}
pub fn link_card(db:&Connection,action:&str,plan:&str,index:usize,phase:&str)->rusqlite::Result<()> {
    db.execute("INSERT INTO stage_plan_actions VALUES(?1,?2,?3,?4)",params![action,plan,index,phase])?;
    db.execute("UPDATE stage_plans SET current_stage=?2,phase=?3 WHERE id=?1 AND status='active'",params![plan,index,phase])?;Ok(())
}
fn halt(state:&AppState,plan:&str,status:&str,reason:&str)->Result<(),String> {
    let reason=crate::results::clean(state,reason);
    state.with_db(|db|{let tx=db.unchecked_transaction()?;
        tx.execute("UPDATE stage_plans SET status=?2,reason=?3 WHERE id=?1 AND status='active'",params![plan,status,reason])?;
        tx.execute("UPDATE tool_runs SET status='rejected' WHERE status='pending_approval' AND id IN (SELECT tool_run_id FROM stage_plan_actions WHERE plan_id=?1)",[plan])?;tx.commit()})?;
    state.changed();Ok(())
}
pub fn stop_conversation(state:&AppState,conv:&str,reason:&str)->Result<(),String> {
    let plans=state.with_read(|db|{let mut q=db.prepare("SELECT id FROM stage_plans WHERE conversation_id=?1 AND status='active'")?;let rows=q.query_map([conv],|r|r.get::<_,String>(0))?;rows.collect::<rusqlite::Result<Vec<_>>>()})?;
    for plan in plans {halt(state,&plan,"stopped",reason)?;}Ok(())
}
pub fn recover(state:&AppState)->Result<(),String> {
    state.with_db(|db|db.execute("UPDATE stage_plans SET status='unknown',reason='Przerwano sesję aplikacji. Najpierw odczytaj stan systemu; plan nie zostanie ponowiony.' WHERE status='active' AND run_id<>?1",[&state.run_id]))?;Ok(())
}
pub fn pending(state:&AppState,conv:&str)->Result<bool,String> {
    state.with_read(|db|db.query_row("SELECT EXISTS(SELECT 1 FROM stage_plan_actions a JOIN stage_plans p ON p.id=a.plan_id JOIN tool_runs t ON t.id=a.tool_run_id WHERE p.conversation_id=?1 AND p.status='active' AND t.status='pending_approval')",[conv],|r|r.get(0)))
}
fn stage(state:&AppState,plan:&Plan,index:usize,phase:&str,at:&Exec)->Result<(),String> {
    let s=plan.draft.stages.get(index).ok_or("Brak etapu planu")?;
    let command=if phase=="action"{&s.command}else{&s.verify_command};
    let spec=crate::process_watch::Spec{target:plan.draft.target.clone(),timeout_seconds:s.timeout_seconds};
    let explanation=format!("{}\nEtap {}/{}: {} — {}. Limit {} s. Weryfikacja musi zakończyć się kodem 0.",plan.draft.explanation,index+1,plan.draft.stages.len(),s.title,if phase=="action"{"wykonanie"}else{"sprawdzenie wyniku"},s.timeout_seconds);
    core::stage_shell(state,&plan.conv,&crate::results::clean(state,&explanation),command,&Exec{cwd:&plan.cwd,..*at},Staged::Planned{grant:plan.grant.as_deref(),spec:&spec,plan:&plan.id,index,phase})?;Ok(())
}
pub fn create(state:&AppState,conv:&str,mut draft:Draft,at:&Exec)->Result<(),String> {
    draft.validate()?;if !enabled(state,conv)? {return Err("Włącz plan etapów w panelu zadania.".into());}
    let interrupted=state.with_read(|db|db.query_row("SELECT user_rowid,coalesce((SELECT max(t.rowid) FROM stage_plan_actions a JOIN tool_runs t ON t.id=a.tool_run_id WHERE a.plan_id=stage_plans.id),0) FROM stage_plans WHERE conversation_id=?1 AND status IN ('unknown','failed','stopped') AND started_at IS NOT NULL ORDER BY rowid DESC LIMIT 1",[conv],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional())?;
    if let Some((prior_user,last_action))=interrupted {
        let current_user=state.with_read(|db|db.query_row("SELECT coalesce(max(rowid),0) FROM messages WHERE conversation_id=?1 AND role='user'",[conv],|r|r.get::<_,i64>(0)))?;
        let read=state.with_read(|db|db.query_row("SELECT script FROM tool_runs t WHERE conversation_id=?1 AND rowid>?2 AND status='success' AND NOT EXISTS(SELECT 1 FROM stage_plan_actions a WHERE a.tool_run_id=t.id) ORDER BY rowid DESC LIMIT 1",params![conv,last_action],|r|r.get::<_,String>(0)).optional())?;
        if current_user<=prior_user || read.as_deref().is_none_or(|s|crate::autonomy::is_destructive(s) || crate::autonomy::egress_reason(s,true).is_some()) {return Err("Po przerwanym planie wymagane są nowa wiadomość użytkownika i osobny odczyt stanu zakończony sukcesem. Nie ponawiaj automatycznie zmian.".into());}
    }
    if state.with_read(|db|db.query_row("SELECT EXISTS(SELECT 1 FROM tool_runs WHERE conversation_id=?1 AND status IN ('pending_approval','running'))",[conv],|r|r.get::<_,bool>(0)))? {return Err("Najpierw zakończ oczekujące działania tej rozmowy.".into());}
    let grant=state.ssh_terminal.grant(conv);
    if (draft.target=="shared_terminal")!=grant.is_some(){return Err("Cel planu musi odpowiadać aktualnie udostępnionemu terminalowi.".into());}
    let cwd=if draft.target=="local" {
        for s in &draft.stages {if crate::ssh_policy::requires_suggestion(state,conv,&s.command) || crate::ssh_policy::requires_suggestion(state,conv,&s.verify_command) {return Err("Udostępnij terminal SSH i użyj celu shared_terminal.".into());}}
        let path=std::fs::canonicalize(if draft.working_directory.trim().is_empty(){at.cwd}else{&draft.working_directory}).map_err(|_|"Folder planu nie istnieje")?;
        if !path.is_dir(){return Err("Folder planu nie jest katalogiem".into());}path.to_string_lossy().to_string()
    } else {at.cwd.into()};
    draft.working_directory=if draft.target=="local"{cwd.clone()}else{String::new()};
    let settings=crate::autonomy::settings(state)?;
    if draft.stages.len()*2>settings.max_steps as usize {return Err("Plan wraz z weryfikacjami przekracza budżet kroków.".into());}
    let payload=crate::secrets::protect(&serde_json::to_string(&draft).map_err(|_|"Nie można zapisać planu")?)?;
    let mut public=draft.clone();public.explanation=crate::results::clean(state,&public.explanation);public.working_directory=crate::results::clean(state,&public.working_directory);
    for stage in &mut public.stages {stage.title=crate::results::clean(state,&stage.title);stage.command=crate::results::clean(state,&stage.command);stage.verify_command=crate::results::clean(state,&stage.verify_command);}
    let public=serde_json::to_string(&public).map_err(|_|"Nie można zapisać widoku planu")?;
    let plan=id();state.with_db(|db|db.execute("INSERT INTO stage_plans(id,conversation_id,run_id,status,payload,public_json,target,cwd,grant_token,user_rowid,created_at,max_steps,max_minutes,max_cost,baseline_cost) VALUES(?1,?2,?3,'active',?4,?5,?6,?7,?8,(SELECT coalesce(max(rowid),0) FROM messages WHERE conversation_id=?2 AND role='user'),?9,?10,?11,?12,(SELECT coalesce(sum(cost_usd),0) FROM api_usage WHERE conversation_id=?2))",params![plan,conv,state.run_id,payload,public,draft.target,cwd,grant,now(),settings.max_steps,settings.max_minutes,settings.max_cost_usd]))?;
    let result=stage(state,&load(state,&plan)?,0,"action",at);if let Err(error)=&result {halt(state,&plan,"failed",error)?;}result
}

/// Called under the same boundary as admission, before changing pending -> running.
pub fn check(state:&AppState,action:&str)->Result<Option<Duration>,String> {
    let Some((plan_id,index,phase))=link(state,action)? else {return Ok(None);};
    let status=state.with_read(|db|db.query_row("SELECT status FROM tool_runs WHERE id=?1",[action],|r|r.get::<_,String>(0)))?;
    if status!="pending_approval" {return Err("Ta karta etapu nie oczekuje już na zgodę.".into());}
    let result:Result<Duration,String>=(||{
        let p=load(state,&plan_id)?;
        if p.status!="active" || p.run_id!=state.run_id || !enabled(state,&p.conv)? {return Err("Plan zatrzymany lub pochodzi z poprzedniej sesji.".into());}
        if p.index!=index || p.phase!=phase {return Err("Nieaktualna karta etapu.".into());}
        let newest=state.with_read(|db|db.query_row("SELECT coalesce(max(rowid),0) FROM messages WHERE conversation_id=?1 AND role='user'",[&p.conv],|r|r.get::<_,i64>(0)))?;
        if newest!=p.user_rowid || crate::task_runtime::conversation_has_steering(state,&p.conv)? {return Err("Zmiana kierunku unieważniła plan. Najpierw sprawdź stan systemu.".into());}
        if state.ssh_terminal.grant(&p.conv)!=p.grant {return Err("Udostępnienie terminala uległo zmianie.".into());}
        let (script,cwd)=state.with_read(|db|db.query_row("SELECT script,working_directory FROM tool_runs WHERE id=?1",[action],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))))?;
        let s=p.draft.stages.get(index).ok_or("Brak etapu")?;let expected=if phase=="action"{&s.command}else{&s.verify_command};
        let original=crate::redaction::peek_original(action).unwrap_or(script);
        if &original!=expected || cwd!=p.cwd {return Err("Zmieniono polecenie lub folder. Wymagany nowy plan i zgody.".into());}
        let watch=crate::process_watch::load(state,action)?.ok_or("Brak limitu etapu")?;
        if watch.target!=p.draft.target || watch.timeout_seconds!=s.timeout_seconds {return Err("Zmieniono limit lub cel etapu.".into());}
        let settings=crate::autonomy::settings(state)?;
        let (steps,minutes,cost,elapsed,spent)=state.with_read(|db|db.query_row("SELECT min(max_steps,?2),min(max_minutes,?3),CASE WHEN max_cost=0 THEN ?4 WHEN ?4=0 THEN max_cost ELSE min(max_cost,?4) END,coalesce((julianday('now')-julianday(started_at))*86400,0),max(0,(SELECT coalesce(sum(cost_usd),0) FROM api_usage WHERE conversation_id=stage_plans.conversation_id AND started_at>=stage_plans.created_at)) FROM stage_plans WHERE id=?1",params![plan_id,settings.max_steps,settings.max_minutes,settings.max_cost_usd],|r|Ok((r.get::<_,u64>(0)?,r.get::<_,u64>(1)?,r.get::<_,f64>(2)?,r.get::<_,f64>(3)?,r.get::<_,f64>(4)?))))?;
        let used=state.with_read(|db|db.query_row("SELECT count(*) FROM stage_plan_actions a JOIN tool_runs t ON t.id=a.tool_run_id WHERE a.plan_id=?1 AND t.status<>'pending_approval'",[&plan_id],|r|r.get::<_,u64>(0)))?;
        if used>=steps || elapsed>=minutes as f64*60.0 || (cost>0.0 && spent>=cost){return Err("Wyczerpano budżet planu.".into());}
        state.with_db(|db|db.execute("UPDATE stage_plans SET started_at=coalesce(started_at,?2) WHERE id=?1",params![plan_id,now()]))?;
        Ok(Duration::from_secs_f64((minutes as f64*60.0-elapsed).max(0.0)))
    })();
    match result {Ok(left)=>Ok(Some(left)),Err(error)=>{halt(state,&plan_id,"stopped",&error)?;Err(error)}}
}
pub fn after(state:&AppState,action:&str,cancel:&AtomicBool,result:Result<StepOutcome,String>)->Result<StepOutcome,String> {
    let Some((plan_id,index,phase))=link(state,action)? else{return result;};
    let _boundary=state.runtime.boundary.lock().map_err(|_|"Blokada etapu planu")?;
    let p=load(state,&plan_id)?;
    let (status,code,step,provider,model)=state.with_read(|db|db.query_row("SELECT t.status,t.exit_code,t.step,mp.provider,mp.model FROM tool_runs t LEFT JOIN message_provider mp ON mp.message_id=t.message_id WHERE t.id=?1",[action],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i32>>(1)?,r.get::<_,i64>(2)?,r.get::<_,Option<String>>(3)?,r.get::<_,Option<String>>(4)?))))?;
    if p.status!="active" {return Ok(StepOutcome::Stop);}
    if cancel.load(Ordering::SeqCst) || status!="success" || code!=Some(0) || !matches!(result,Ok(StepOutcome::Continue{..})) {
        halt(state,&plan_id,if matches!(status.as_str(),"timeout"|"cancelled"|"interrupted"|"running"){"unknown"}else{"failed"},"Etap nie został potwierdzony. Dalsze etapy zatrzymane; sprawdź stan przed nowym planem.")?;return Ok(StepOutcome::Stop);
    }
    let newest=state.with_read(|db|db.query_row("SELECT coalesce(max(rowid),0) FROM messages WHERE conversation_id=?1 AND role='user'",[&p.conv],|r|r.get::<_,i64>(0)))?;
    if newest!=p.user_rowid || crate::task_runtime::conversation_has_steering(state,&p.conv)? || state.ssh_terminal.grant(&p.conv)!=p.grant {halt(state,&plan_id,"stopped","Zmieniono kierunek lub udostępnienie. Dalsze etapy zatrzymane.")?;return Ok(StepOutcome::Stop);}
    if phase=="verify" && index+1==p.draft.stages.len() {
        state.with_db(|db|db.execute("UPDATE stage_plans SET status='completed',reason='Wszystkie etapy i weryfikacje zakończyły się kodem 0.' WHERE id=?1",[&plan_id]))?;state.changed();return result;
    }
    let at=Exec{cwd:&p.cwd,step,cancel,provider:provider.as_deref().and_then(crate::openrouter::Provider::from_name),model:model.as_deref()};
    if let Err(error)=stage(state,&p,if phase=="action"{index}else{index+1},if phase=="action"{"verify"}else{"action"},&at) {halt(state,&plan_id,"failed",&error)?;return Err(error);}
    Ok(StepOutcome::Stop)
}
pub fn reject(state:&AppState,action:&str)->Result<(),String> {if let Some((plan,..))=link(state,action)?{halt(state,&plan,"stopped","Odrzucono kartę etapu.")?;}Ok(())}
pub fn view(state:&AppState,conv:&str)->Result<Value,String> {
    let plans=state.with_read(|db|{let mut q=db.prepare("SELECT id,status,reason,public_json,current_stage,phase FROM stage_plans WHERE conversation_id=?1 ORDER BY rowid DESC LIMIT 10")?;
        let rows=q.query_map([conv],|r|Ok(json!({"id":r.get::<_,String>(0)?,"status":r.get::<_,String>(1)?,"reason":r.get::<_,String>(2)?,"draft":serde_json::from_str::<Value>(&r.get::<_,String>(3)?).unwrap_or(Value::Null),"current_stage":r.get::<_,usize>(4)?,"phase":r.get::<_,String>(5)?})))?;rows.collect::<rusqlite::Result<Vec<_>>>()})?;
    let mut plans=plans;for p in &mut plans {p["actions"]=state.with_read(|db|{let mut q=db.prepare("SELECT a.stage_index,a.phase,t.id,t.status,t.exit_code FROM stage_plan_actions a JOIN tool_runs t ON t.id=a.tool_run_id WHERE a.plan_id=?1 ORDER BY a.stage_index,a.phase")?;let rows=q.query_map([p["id"].as_str().unwrap_or_default()],|r|Ok(json!({"stage":r.get::<_,usize>(0)?,"phase":r.get::<_,String>(1)?,"result_id":format!("R{}",r.get::<_,String>(2)?),"status":r.get::<_,String>(3)?,"exit_code":r.get::<_,Option<i32>>(4)?})))?;Ok(json!(rows.collect::<rusqlite::Result<Vec<_>>>()?))})?;}
    Ok(json!({"enabled":enabled(state,conv)?,"plans":plans}))
}

#[tauri::command] pub fn stage_plans(state:tauri::State<'_,Arc<AppState>>,conversation_id:String)->Result<Value,String>{view(&state,&conversation_id)}
#[tauri::command] pub fn set_stage_plans_enabled(state:tauri::State<'_,Arc<AppState>>,conversation_id:String,enabled:bool)->Result<(),String>{enable(&state,&conversation_id,enabled)}
#[tauri::command] pub fn stop_stage_plan(state:tauri::State<'_,Arc<AppState>>,conversation_id:String)->Result<(),String>{
    let _boundary=state.runtime.boundary.lock().map_err(|_|"Blokada planu")?;
    let running=state.with_read(|db|db.query_row("SELECT EXISTS(SELECT 1 FROM stage_plan_actions a JOIN stage_plans p ON p.id=a.plan_id JOIN tool_runs t ON t.id=a.tool_run_id WHERE p.conversation_id=?1 AND p.status='active' AND t.status='running')",[&conversation_id],|r|r.get::<_,bool>(0)))?;
    stop_conversation(&state,&conversation_id,"Zatrzymano plan na polecenie użytkownika.")?;
    if running {if let Some(active)=state.active.lock().map_err(|_|"Blokada zadania")?.as_ref().filter(|a|a.conversation_id==conversation_id){active.cancel.store(true,Ordering::SeqCst);}}Ok(())
}
