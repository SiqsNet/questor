//! B5: one approved foreground process, observed without model polling or retries.
use crate::{runner::{LiveOutput,RunOutput},store::AppState};
use rusqlite::{params,Connection,OptionalExtension};
use serde_json::json;
use std::{future::Future,sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};

pub const MAX_SECONDS:u64=7200;
tokio::task_local! {pub static TASK_TIME_LEFT:Duration;}
pub const INSTRUCTIONS:&str="DŁUGIE PROCESY: użyj run_and_watch zamiast pętli odczytów postępu i sleep. Podaj explanation, command, target (local lub shared_terminal), working_directory (pusty = folder rozmowy; dla shared_terminal zawsze pusty) i timeout_seconds (1–7200). Backend wykonuje zatwierdzone polecenie raz i czeka bez wywołań modelu do zakończenia, błędu lub limitu; postęp jest widoczny w aplikacji. Używaj skończonych, nieinteraktywnych poleceń, nie tail -f ani poleceń odłączonych w tle. Nie omijaj udostępnionej sesji przez target=local. Cisza nie oznacza awarii. Anulowanie/timeout SSH nie potwierdza zatrzymania zdalnego procesu: sprawdź stan przed ponowieniem. Nie ponawiaj automatycznie operacji zmieniającej dane.";

#[derive(Clone,Debug)]
pub struct Spec {pub target:String,pub timeout_seconds:u64}
impl Spec {
    pub fn validate(&self)->Result<(),String> {
        if !matches!(self.target.as_str(),"local"|"shared_terminal") || !(1..=MAX_SECONDS).contains(&self.timeout_seconds) {
            return Err("run_and_watch: target local/shared_terminal, timeout_seconds od 1 do 7200.".into());
        }
        Ok(())
    }
}
pub fn install(db:&Connection)->rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS process_watches(
        tool_run_id TEXT PRIMARY KEY REFERENCES tool_runs(id) ON DELETE CASCADE,
        target TEXT NOT NULL CHECK(target IN ('local','shared_terminal')),
        timeout_seconds INTEGER NOT NULL CHECK(timeout_seconds BETWEEN 1 AND 7200)
    );")
}
pub fn load(state:&AppState,action:&str)->Result<Option<Spec>,String> {
    let spec=state.with_read(|db|db.query_row("SELECT target,timeout_seconds FROM process_watches WHERE tool_run_id=?1",[action],|r|Ok(Spec{target:r.get(0)?,timeout_seconds:r.get(1)?})).optional())?;
    if let Some(spec)=&spec {spec.validate()?;} Ok(spec)
}
pub fn save(db:&Connection,action:&str,spec:&Spec)->rusqlite::Result<usize> {
    db.execute("INSERT INTO process_watches(tool_run_id,target,timeout_seconds) VALUES(?1,?2,?3)",params![action,spec.target,spec.timeout_seconds])
}

/// Bytes only: progress never stores command/output text or sends anything to a model.
/// Counts raw bytes read from the process, so it keeps growing after the 32 KB preview cap and for output without newlines.
#[derive(Default)]
pub struct Progress {total:crate::runner::ByteCounter}
impl Progress {
    pub fn counter(&self)->crate::runner::ByteCounter {self.total.clone()}
    fn bytes(&self)->u64 {self.total.load(Ordering::Relaxed)}
}
struct Observer<'a> {state:&'a AppState,conv:&'a str,action:&'a str,task:&'a str,spec:&'a Spec}
impl Observer<'_> {
    fn report(&self,status:&str,elapsed:Duration,bytes:u64,delta:u64)->Result<(),String> {
        let details=json!({"tool_run_id":self.action,"target":self.spec.target,"elapsed_seconds":elapsed.as_secs(),"timeout_seconds":self.spec.timeout_seconds,"observed_bytes":bytes,"delta_bytes":delta,"model_polling":false,"output_scope":if self.spec.target=="local"{"process_preview"}else{"shared_terminal_transport"}});
        crate::task_events::publish(self.state,self.task,Some(self.conv),"process.watch",status,details.clone())?;
        if status!="progress" {self.state.log("info","process_watch","observe",status,Some(self.conv),details,"Nadzór procesu bez odpytywania modelu")?;}
        Ok(())
    }
}

/// Cancellation is linked, not shared: a watch deadline must not cancel the whole conversation flag.
async fn supervise<F,G>(operation:F,parent:Arc<AtomicBool>,stop:Arc<AtomicBool>,limit:Duration,tick:Duration,mut observe:G)->Result<RunOutput,String>
where F:Future<Output=Result<RunOutput,String>>,G:FnMut(Duration)->Result<(),String> {
    struct StopOnDrop(Arc<AtomicBool>);
    impl Drop for StopOnDrop {fn drop(&mut self){self.0.store(true,Ordering::SeqCst);}}
    let _stop_on_drop=StopOnDrop(stop.clone());
    tokio::pin!(operation);
    let started=Instant::now();let mut deadline=false;let mut observer_error=None;
    let mut interval=tokio::time::interval(tick);interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            result=&mut operation=>{
                let mut output=result?;
                if let Some(error)=observer_error {output.status="error".into();output.stderr.push_str(&format!("\n{error}"));}
                if deadline && output.status=="cancelled" {output.status="timeout".into();output.stderr.push_str("\nLimit nadzoru procesu. Nie ponowiono polecenia.");}
                return Ok(output);
            }
            _=interval.tick()=>{
                let elapsed=started.elapsed();
                if parent.load(Ordering::SeqCst) {stop.store(true,Ordering::SeqCst);}
                if elapsed>=limit {deadline=true;stop.store(true,Ordering::SeqCst);}
                if observer_error.is_none() && !stop.load(Ordering::SeqCst) {
                    if let Err(error)=observe(elapsed) {observer_error=Some(error);stop.store(true,Ordering::SeqCst);}
                }
            }
        }
    }
}

pub struct Execution<'a> {pub state:&'a AppState,pub conv:&'a str,pub action:&'a str,pub task:&'a str,pub spec:&'a Spec,pub script:&'a str,pub cwd:&'a str,pub shell:&'a str,pub grant:Option<&'a str>,pub cancel:Arc<AtomicBool>,pub preview:LiveOutput}
pub async fn run(at:Execution<'_>)->Result<RunOutput,String> {
    let Execution{state,conv,action,task,spec,script,cwd,shell,grant,cancel,preview}=at;
    spec.validate()?;
    if (spec.target=="shared_terminal")!=grant.is_some() {return Err("Niezgodny cel nadzoru i zapisane udostępnienie terminala.".into());}
    let limit=TASK_TIME_LEFT.try_with(|left|*left).unwrap_or(Duration::from_secs(spec.timeout_seconds)).min(Duration::from_secs(spec.timeout_seconds));
    if cancel.load(Ordering::SeqCst) {return Ok(RunOutput{stdout:String::new(),stderr:String::new(),exit_code:None,status:"cancelled".into(),duration_ms:0});}
    if limit.is_zero() {return Ok(RunOutput{stdout:String::new(),stderr:"Wyczerpano czas zadania przed uruchomieniem procesu. Niczego nie wykonano.".into(),exit_code:None,status:"timeout".into(),duration_ms:0});}
    let stop=Arc::new(AtomicBool::new(false));let progress=Progress::default();
    let observer=Observer{state,conv,action,task,spec};
    observer.report("started",Duration::ZERO,0,0)?;
    let baseline=grant.and_then(|g|state.ssh_terminal.observed_bytes(conv,g)).unwrap_or(0);
    let mut previous=0;let mut last_report=Duration::ZERO;
    let started=Instant::now();
    let operation=async {
        if let Some(grant)=grant {state.ssh_terminal.run(conv,grant,script,spec.timeout_seconds,stop.clone()).await}
        else {crate::runner::run_watched(script,cwd,shell,spec.timeout_seconds,stop.clone(),Some(preview),progress.counter()).await}
    };
    let result=supervise(operation,cancel,stop.clone(),limit,Duration::from_millis(100),|elapsed|{
        let bytes=if let Some(grant)=grant {
            state.ssh_terminal.observed_bytes(conv,grant).ok_or("Dostęp do nadzorowanego terminala został odebrany. Stan procesu zdalnego wymaga sprawdzenia.")?.saturating_sub(baseline)
        } else {progress.bytes()};
        if elapsed.saturating_sub(last_report)>=Duration::from_secs(5) {
            let delta=bytes.saturating_sub(previous);observer.report(if delta>0{"progress"}else{"waiting"},elapsed,bytes,delta)?;
            previous=bytes;last_report=elapsed;
        }
        Ok(())
    }).await;
    let status=result.as_ref().map(|o|o.status.as_str()).unwrap_or("error");
    let bytes=if let Some(grant)=grant {state.ssh_terminal.observed_bytes(conv,grant).map(|n|n.saturating_sub(baseline)).unwrap_or(previous)}else{progress.bytes()};
    // The process has already run: a failed progress event must not discard its result (the model could repeat a state-changing command).
    if let Err(error)=observer.report(status,started.elapsed(),bytes,bytes.saturating_sub(previous)) {
        let _=state.log("warn","process_watch","observe","report_failed",Some(conv),json!({"tool_run_id":action,"error":error}),"Nie zapisano końcowego zdarzenia nadzoru; wynik procesu zachowano");
    }
    result
}

#[cfg(test)]
#[path="process_watch_tests.rs"]
mod tests;
