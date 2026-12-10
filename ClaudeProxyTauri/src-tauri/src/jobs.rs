//! Zadania harmonogramu. Zegar oznacza terminy (`tick`); samo oznaczenie nigdy nie woła API.
//! Zadanie z przełącznikiem „uruchamiaj automatycznie” (`auto_run`) uruchamia dopiero `auto_tick` (pętla w `main.rs`), w jednej rozmowie
//! zadania, pod polityką zgód trybu autonomicznego. Terminy starsze niż `AUTO_RUN_GRACE_MINUTES` (aplikacja była wyłączona albo zajęta)
//! nie są nadrabiane: dostają status `missed`, a cykliczne zadanie czeka na następny termin.

use crate::store::{id, now, redact, AppState};
use chrono::{DateTime, Duration, LocalResult, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::Europe::Warsaw;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::sync::Arc;

/// Jak długo po terminie zadanie automatyczne może jeszcze wystartować (np. gdy w chwili terminu trwała inna tura).
pub const AUTO_RUN_GRACE_MINUTES: i64 = 10;
/// Najkrótszy dozwolony odstęp między uruchomieniami zadania automatycznego z cronem (wstrzyknięty harmonogram `* * * * *` nie może uruchamiać agenta co minutę).
pub const MIN_AUTO_INTERVAL_MINUTES: i64 = 15;
const RECURRENCES: [&str; 4] = ["once", "daily", "weekly", "cron"];
const JOB_PROVIDERS: [&str; 3] = ["claude", "openrouter", "openai"];

pub fn install_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS scheduled_jobs (
          id TEXT PRIMARY KEY,title TEXT NOT NULL,prompt TEXT NOT NULL,
          scheduled_at TEXT NOT NULL,anchor_local TEXT NOT NULL,
          recurrence TEXT NOT NULL,enabled INTEGER NOT NULL,status TEXT NOT NULL,
          last_run_at TEXT,last_error TEXT,conversation_id TEXT,
          created_at TEXT NOT NULL,updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS jobs_due ON scheduled_jobs(enabled,scheduled_at,status);
        CREATE TABLE IF NOT EXISTS scheduled_job_runs (
          id TEXT PRIMARY KEY,job_id TEXT NOT NULL,scheduled_for TEXT NOT NULL,
          started_at TEXT NOT NULL,finished_at TEXT,status TEXT NOT NULL,
          conversation_id TEXT,last_error TEXT
        );
        CREATE INDEX IF NOT EXISTS job_runs_history ON scheduled_job_runs(job_id,started_at);",
    )
}

/// Migracja 14: wyrażenie cron, przełącznik automatu, folder pracy i dostawca zadania.
pub fn install_automation(db: &Connection) -> rusqlite::Result<()> {
    for (column, definition) in [("cron_expr","TEXT NOT NULL DEFAULT ''"),("auto_run","INTEGER NOT NULL DEFAULT 0"),
        ("working_directory","TEXT NOT NULL DEFAULT ''"),("provider","TEXT NOT NULL DEFAULT ''")] {
        let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('scheduled_jobs') WHERE name=?1)",[column],|r|r.get(0))?;
        if !present {db.execute_batch(&format!("ALTER TABLE scheduled_jobs ADD COLUMN {column} {definition};"))?;}
    }
    Ok(())
}

fn utc_string(date: DateTime<Utc>) -> String {
    date.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_utc(value: &str) -> Result<DateTime<Utc>, String> {
    DateTime::parse_from_rfc3339(value)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| "Podaj prawidłową datę RFC3339 ze strefą czasową".into())
}

fn anchor_from(date: DateTime<Utc>) -> String {
    date.with_timezone(&Warsaw).naive_local()
        .format("%Y-%m-%dT%H:%M:%S%.f").to_string()
}

pub(crate) fn resolve_local(mut local: NaiveDateTime) -> Result<DateTime<Utc>, String> {
    // Spring gap: move by an hour (02:30 -> 03:30) for that occurrence only.
    // Autumn overlap: choose its first instant, so a day never runs twice.
    for _ in 0..3 {
        match Warsaw.from_local_datetime(&local) {
            LocalResult::Single(value) => return Ok(value.with_timezone(&Utc)),
            LocalResult::Ambiguous(a,b) => return Ok(a.min(b).with_timezone(&Utc)),
            LocalResult::None => {
                local = local.checked_add_signed(Duration::hours(1))
                    .ok_or("Data harmonogramu przekracza obsługiwany zakres")?;
            }
        }
    }
    Err("Nie można ustalić lokalnej godziny zadania w Europe/Warsaw".into())
}

fn next_after(anchor: &str, recurrence: &str, after: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    let days = match recurrence {
        "daily" => 1,
        "weekly" => 7,
        _ => return Err("Nieznany cykl zadania".into()),
    };
    let base = NaiveDateTime::parse_from_str(anchor,"%Y-%m-%dT%H:%M:%S%.f")
        .map_err(|_| "Niepoprawna data bazowa zadania")?;
    let elapsed_days = (after.with_timezone(&Warsaw).naive_local().date()-base.date())
        .num_days().max(0);
    let skipped_days = (elapsed_days / days) * days;
    let mut candidate = base.checked_add_signed(Duration::days(skipped_days))
        .ok_or("Data harmonogramu przekracza obsługiwany zakres")?;
    for _ in 0..3 {
        let resolved = resolve_local(candidate)?;
        if resolved > after { return Ok(resolved); }
        candidate = candidate.checked_add_signed(Duration::days(days))
            .ok_or("Data harmonogramu przekracza obsługiwany zakres")?;
    }
    Err("Nie można wyznaczyć kolejnego terminu zadania".into())
}

/// Następny termin cyklicznego zadania po `after`: `daily`/`weekly` od kotwicy lokalnej, `cron` z wyrażenia.
fn next_occurrence(anchor: &str, recurrence: &str, cron: &str, after: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    if recurrence=="cron" {crate::cron::Cron::parse(cron)?.next_after(after)} else {next_after(anchor,recurrence,after)}
}

/// Podgląd najbliższych terminów wyrażenia cron (edytor zadań); błąd zawiera powód odrzucenia wyrażenia.
pub fn cron_preview(expression: &str, count: usize) -> Result<Vec<String>,String> {
    Ok(crate::cron::Cron::parse(expression)?.upcoming(Utc::now(),count.clamp(1,10))?.into_iter().map(utc_string).collect())
}

fn changed(state: &AppState) {
    state.emit("jobs_changed", json!(null));
}

pub fn list(state: &AppState) -> Result<Value,String> {
    state.with_read(|db| {
        let mut stmt=db.prepare("SELECT id,title,prompt,scheduled_at,recurrence,enabled,status,last_run_at,last_error,conversation_id,cron_expr,auto_run,working_directory,provider FROM scheduled_jobs ORDER BY enabled DESC,scheduled_at,id")?;
        let rows=stmt.query_map([],|r|Ok(json!({
            "id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,
            "prompt":r.get::<_,String>(2)?,"scheduled_at":r.get::<_,String>(3)?,
            "recurrence":r.get::<_,String>(4)?,"enabled":r.get::<_,bool>(5)?,
            "status":r.get::<_,String>(6)?,"last_run_at":r.get::<_,Option<String>>(7)?,
            "last_error":r.get::<_,Option<String>>(8)?,"conversation_id":r.get::<_,Option<String>>(9)?,
            "cron_expr":r.get::<_,String>(10)?,"auto_run":r.get::<_,bool>(11)?,
            "working_directory":r.get::<_,String>(12)?,"provider":r.get::<_,String>(13)?
        })))?;
        Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
    })
}

/// Pola automatyzacji zadania. `None` oznacza „bez zmiany” (nowe zadanie dostaje wartości domyślne).
#[derive(Default, Clone, Debug)]
pub struct Patch {
    pub cron_expr: Option<String>,
    pub auto_run: Option<bool>,
    pub working_directory: Option<String>,
    pub provider: Option<String>,
}

/// Treść zadania przy zapisie: id (brak = nowe), nazwa, prompt, termin, cykl i włączenie.
pub struct Draft { pub job_id: Option<String>, pub title: String, pub prompt: String, pub scheduled_at: String, pub recurrence: String, pub enabled: bool }

/// Zapis z interfejsu: pełna władza nad automatyzacją (przełącznik, folder, dostawca, cron).
pub fn save_gui(state: &AppState, draft: Draft, patch: Patch) -> Result<(),String> {
    save_inner(state,draft,patch,true)
}

/// Zapis z mostu MCP/CLI, pakietu konfiguracji i od modelu (karta `app_config`): może zmieniać treść i termin, ale nigdy nie włącza automatu,
/// nie zmienia folderu ani dostawcy, a zmiana treści zadania automatycznego wyłącza jego automat (prompt wstrzyknięty przez dane nie może
/// zacząć działać sam). Wyrażenie cron wolno ustawić, bo zmienia tylko termin.
pub fn save(state: &AppState, job_id: Option<String>, title: String, prompt: String,
    scheduled_at: String, recurrence: String, enabled: bool) -> Result<(),String> {
    save_with_cron(state,Draft{job_id,title,prompt,scheduled_at,recurrence,enabled},None)
}
pub fn save_with_cron(state: &AppState, draft: Draft, cron_expr: Option<String>) -> Result<(),String> {
    save_inner(state,draft,Patch{cron_expr,..Patch::default()},false)
}

fn save_inner(state: &AppState, draft: Draft, patch: Patch, trusted: bool) -> Result<(),String> {
    let Draft{job_id,title,prompt,scheduled_at,recurrence,enabled}=draft;
    let title=title.trim();let prompt=prompt.trim();
    if title.is_empty()||title.chars().count()>150 { return Err("Nazwa zadania musi mieć od 1 do 150 znaków".into()); }
    if prompt.is_empty()||prompt.chars().count()>80000 { return Err("Prompt zadania musi mieć od 1 do 80 000 znaków".into()); }
    if !RECURRENCES.contains(&recurrence.as_str()) { return Err("Nieznany cykl zadania".into()); }
    let date=parse_utc(&scheduled_at)?;
    let anchor=anchor_from(date);
    let time=Utc::now();
    let provider_patch=patch.provider.as_deref().map(str::trim);
    if let Some(provider)=provider_patch {
        if !provider.is_empty()&&!JOB_PROVIDERS.contains(&provider) {return Err("Dostawca zadania: AI Proxy, OpenRouter albo OpenAI".into());}
    }
    let folder_patch=patch.working_directory.as_deref().map(str::trim);
    if let Some(folder)=folder_patch {
        if !folder.is_empty()&&!std::path::Path::new(folder).is_dir() {return Err("Folder pracy zadania nie istnieje".into());}
    }
    let time_string=utc_string(time);
    let saved=state.with_db(|db| {
        let tx=db.unchecked_transaction()?;
        let invalid=|message:&str|rusqlite::Error::InvalidParameterName(message.into());
        let old=match &job_id {
            Some(existing)=>Some(tx.query_row("SELECT scheduled_at,anchor_local,recurrence,cron_expr,auto_run,working_directory,provider,prompt FROM scheduled_jobs WHERE id=?1",[existing],
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?,r.get::<_,String>(5)?,r.get::<_,String>(6)?,r.get::<_,String>(7)?)))?),
            None=>None,
        };
        let old_cron=old.as_ref().map(|o|o.3.clone()).unwrap_or_default();
        let cron_expr=if recurrence=="cron" {patch.cron_expr.as_deref().map(str::trim).map(str::to_string).unwrap_or(old_cron.clone())} else {String::new()};
        if recurrence=="cron" {
            if cron_expr.is_empty() {return Err(invalid("Podaj wyrażenie cron (5 pól: minuta godzina dzień miesiąc dzień-tygodnia)"));}
            crate::cron::Cron::parse(&cron_expr).map_err(|e|invalid(&e))?;
        }
        let folder=if trusted {folder_patch.map(str::to_string).unwrap_or_else(||old.as_ref().map(|o|o.5.clone()).unwrap_or_default())} else {old.as_ref().map(|o|o.5.clone()).unwrap_or_default()};
        let provider=if trusted {provider_patch.map(str::to_string).unwrap_or_else(||old.as_ref().map(|o|o.6.clone()).unwrap_or_default())} else {old.as_ref().map(|o|o.6.clone()).unwrap_or_default()};
        // Ścieżka niezaufana (most MCP, pakiet, model) zachowuje automat tylko przy tej samej treści i tym samym harmonogramie.
        let auto_run=if trusted {patch.auto_run.unwrap_or_else(||old.as_ref().map(|o|o.4).unwrap_or(false))}
            else {old.as_ref().map(|o|o.4&&o.7==prompt&&o.2==recurrence&&o.3==cron_expr).unwrap_or(false)};
        if auto_run&&recurrence=="cron" {min_interval(&cron_expr,time).map_err(|e|invalid(&e))?;}
        let scheduled=if recurrence=="once" {date} else {next_occurrence(&anchor,&recurrence,&cron_expr,time).map_err(|e|invalid(&e))?};
        let status=if enabled&&scheduled<=time {"due"}else{"scheduled"};
        let id=if let Some(existing)=job_id.clone() {
            let old=old.as_ref().ok_or_else(||invalid("Nie można zmienić wykonywanego lub nieistniejącego zadania"))?;
            // Editing a title, prompt or enable flag must not permanently change
            // a 02:30 anchor after its spring occurrence was moved to 03:30.
            let preserve=old.0==utc_string(date)&&old.2==recurrence&&old.3==cron_expr;
            let effective_anchor=if preserve {old.1.clone()}else{anchor.clone()};
            let effective_scheduled=if preserve {date}else{scheduled};
            let effective_status=if enabled&&effective_scheduled<=time {"due"}else{"scheduled"};
            let affected=tx.execute("UPDATE scheduled_jobs SET title=?2,prompt=?3,scheduled_at=?4,anchor_local=?5,recurrence=?6,enabled=?7,status=?8,last_error=NULL,updated_at=?9,cron_expr=?10,auto_run=?11,working_directory=?12,provider=?13 WHERE id=?1 AND status!='running'",
                params![existing,redact(title),redact(prompt),utc_string(effective_scheduled),effective_anchor,recurrence,enabled,effective_status,time_string,cron_expr,auto_run,folder,provider])?;
            if affected!=1 {return Err(invalid("Nie można zmienić wykonywanego lub nieistniejącego zadania"));}
            existing
        } else {
            let id=id();
            tx.execute("INSERT INTO scheduled_jobs(id,title,prompt,scheduled_at,anchor_local,recurrence,enabled,status,created_at,updated_at,cron_expr,auto_run,working_directory,provider) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10,?11,?12,?13)",
                params![id,redact(title),redact(prompt),utc_string(scheduled),anchor,recurrence,enabled,status,time_string,cron_expr,auto_run,folder,provider])?;
            id
        };
        tx.commit()?;Ok(id)
    });
    let job_id=match saved {
        Ok(job_id)=>job_id,
        Err(error)=>{
            let _=state.log("warn","jobs","save","rejected",None,json!({"recurrence":recurrence,"trusted":trusted}),&format!("Odrzucono zapis zadania: {error}"));
            return Err(error);
        }
    };
    // Naprawione zadanie przestaje straszyć powiadomieniem o błędzie.
    crate::notices::dismiss_key(state,&format!("job:{job_id}"));
    state.log("info","jobs","save","success",None,json!({"job_id":job_id,"recurrence":recurrence,"enabled":enabled,"trusted":trusted}),"Zapisano zadanie harmonogramu")?;
    changed(state);Ok(())
}

pub fn remove(state: &AppState, job_id: &str) -> Result<(),String> {
    let removed=state.with_db(|db|db.execute("DELETE FROM scheduled_jobs WHERE id=?1 AND status!='running'",[job_id]))?;
    if removed!=1 { return Err("Nie można usunąć wykonywanego lub nieistniejącego zadania".into()); }
    // Its run records and conversation history deliberately remain.
    state.log("info","jobs","remove","success",None,json!({"job_id":job_id}),"Usunięto zadanie; historia wykonania pozostaje w bazie")?;
    changed(state);Ok(())
}

fn tick_at(state: &AppState, time: DateTime<Utc>) -> Result<(),String> {
    let count=state.with_db(|db|db.execute("UPDATE scheduled_jobs SET status='due',updated_at=?1 WHERE enabled=1 AND scheduled_at<=?1 AND (status='scheduled' OR (recurrence!='once' AND status IN ('success','error','missed','waiting')))",[utc_string(time)]))?;
    if count>0 {
        state.log("info","jobs","due","success",None,json!({"count":count}),"Zadania czekają na uruchomienie")?;
        changed(state);
    }
    Ok(())
}

pub fn tick(state: &AppState) -> Result<(),String> { tick_at(state,Utc::now()) }

/// Jeden krok automatu: oznacza terminy, pomija zaległe zadania automatyczne i zwraca id zadania do uruchomienia (najwyżej jedno naraz,
/// i tylko gdy żadne zadanie nie jest w toku). Uruchomienie robi wywołujący (`run_as`), żeby pętla zegara nie czekała na zadanie.
pub fn auto_tick(state: &AppState, time: DateTime<Utc>) -> Result<Option<String>,String> {
    // Błędne zadanie nie może zatrzymać zegara dla pozostałych: jest zatrzymywane z komunikatem, a reszta działa dalej.
    quarantine_invalid(state,time)?;
    tick_at(state,time)?;
    skip_stale(state,time)?;
    let cutoff=utc_string(time-Duration::minutes(AUTO_RUN_GRACE_MINUTES));
    state.with_read(|db| {
        let running:i64=db.query_row("SELECT COUNT(*) FROM scheduled_jobs WHERE status='running'",[],|r|r.get(0))?;
        if running>0 {return Ok(None);}
        db.query_row("SELECT id FROM scheduled_jobs WHERE enabled=1 AND auto_run=1 AND status='due' AND scheduled_at>=?1 ORDER BY scheduled_at,id LIMIT 1",[cutoff],|r|r.get::<_,String>(0))
            .map(Some).or_else(|e|if matches!(e,rusqlite::Error::QueryReturnedNoRows) {Ok(None)} else {Err(e)})
    })
}

/// Zadania automatyczne, których termin minął o więcej niż okres karencji: `missed` + następny termin (jednorazowe się wyłączają).
fn skip_stale(state: &AppState, time: DateTime<Utc>) -> Result<usize,String> {
    let cutoff=utc_string(time-Duration::minutes(AUTO_RUN_GRACE_MINUTES));
    let rows=state.with_read(|db| {
        let mut stmt=db.prepare("SELECT id,scheduled_at,anchor_local,recurrence,cron_expr FROM scheduled_jobs WHERE enabled=1 AND auto_run=1 AND status='due' AND scheduled_at<?1")?;
        let rows=stmt.query_map([cutoff],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    for (job,scheduled,anchor,recurrence,cron) in &rows {
        let scheduled_at=parse_utc(scheduled)?;
        let next=if recurrence=="once" {scheduled_at} else {next_occurrence(anchor,recurrence,cron,time.max(scheduled_at))?};
        let message="Termin minął, gdy aplikacja nie działała albo była zajęta; zadanie nie jest nadrabiane.";
        state.with_db(|db| {
            let tx=db.unchecked_transaction()?;
            tx.execute("UPDATE scheduled_jobs SET status='missed',scheduled_at=?2,enabled=?3,last_error=?4,updated_at=?5 WHERE id=?1 AND status='due'",params![job,utc_string(next),recurrence!="once",message,utc_string(time)])?;
            tx.execute("INSERT INTO scheduled_job_runs(id,job_id,scheduled_for,started_at,finished_at,status,last_error) VALUES(?1,?2,?3,?4,?4,'missed',?5)",params![id(),job,scheduled,utc_string(time),message])?;
            tx.commit()
        })?;
    }
    if !rows.is_empty() {
        state.log("warn","jobs","skip_stale","missed",None,json!({"count":rows.len()}),"Pominięto zaległe zadania automatyczne")?;
        crate::notices::push(state,"warning","jobs","jobs_missed","Pominięto zaległe zadania",&format!("Liczba zadań automatycznych, których termin minął bez uruchomienia: {}. Nie są nadrabiane.",rows.len()));
        changed(state);
    }
    Ok(rows.len())
}

#[derive(Debug)]
struct Claimed {
    id:String,title:String,prompt:String,scheduled_for:DateTime<Utc>,anchor:String,
    recurrence:String,run_id:String,cron:String,working_directory:String,provider:String,
}

fn claim(state: &AppState, job_id: &str) -> Result<Claimed,String> {
    // This lock is released before any await. save/remove do not acquire it:
    // approved config changes may already hold the same admission lock.
    let active=state.active.lock().map_err(|_|"Blokada zadania")?;
    if active.is_some() {return Err("Inne zadanie nadal trwa. Poczekaj przed uruchomieniem zadania.".into());}
    let claimed=state.with_db(|db| {
        let tx=db.unchecked_transaction()?;
        let running=tx.query_row("SELECT COUNT(*) FROM scheduled_jobs WHERE status='running'",[],|r|r.get::<_,i64>(0))?;
        if running>0 {return Err(rusqlite::Error::InvalidParameterName("Inne zadanie jest już uruchamiane".into()));}
        let row=tx.query_row("SELECT title,prompt,scheduled_at,anchor_local,recurrence,enabled,status,cron_expr,working_directory,provider FROM scheduled_jobs WHERE id=?1",[job_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,bool>(5)?,r.get::<_,String>(6)?,r.get::<_,String>(7)?,r.get::<_,String>(8)?,r.get::<_,String>(9)?)))?;
        if !row.5||row.6=="running" {return Err(rusqlite::Error::InvalidParameterName("Zadanie jest wyłączone lub już wykonywane".into()));}
        parse_utc(&row.2).map_err(rusqlite::Error::InvalidParameterName)?;
        let run_id=id();let time=now();
        let changed=tx.execute("UPDATE scheduled_jobs SET status='running',last_run_at=?2,last_error=NULL,updated_at=?2 WHERE id=?1 AND enabled=1 AND status!='running'",params![job_id,time])?;
        if changed!=1 {return Err(rusqlite::Error::InvalidParameterName("Zadanie zostało już przejęte".into()));}
        tx.execute("INSERT INTO scheduled_job_runs(id,job_id,scheduled_for,started_at,status) VALUES(?1,?2,?3,?4,'running')",params![run_id,job_id,row.2,time])?;
        tx.commit()?;
        Ok((row,run_id))
    })?;
    drop(active);
    Ok(Claimed{id:job_id.to_string(),title:claimed.0.0,prompt:claimed.0.1,
        scheduled_for:parse_utc(&claimed.0.2)?,anchor:claimed.0.3,
        recurrence:claimed.0.4,run_id:claimed.1,cron:claimed.0.7,working_directory:claimed.0.8,provider:claimed.0.9})
}

fn finalize(state:&AppState,job:&Claimed,status:&str,error:Option<&str>,conversation_id:Option<&str>,admission_rejected:bool)->Result<(),String> {
    let time=Utc::now();
    let next=if job.recurrence=="once"||admission_rejected {job.scheduled_for}
        else {next_occurrence(&job.anchor,&job.recurrence,&job.cron,time.max(job.scheduled_for))?};
    let enabled=job.recurrence!="once"||admission_rejected;
    let job_status=if admission_rejected {"due"}else{status};
    let error=error.map(redact);
    state.with_db(|db| {
        let tx=db.unchecked_transaction()?;
        tx.execute("UPDATE scheduled_job_runs SET status=?2,finished_at=?3,last_error=?4,conversation_id=?5 WHERE id=?1 AND status='running'",params![job.run_id,if admission_rejected{"missed"}else{status},utc_string(time),error,conversation_id])?;
        tx.execute("UPDATE scheduled_jobs SET status=?2,scheduled_at=?3,enabled=?4,last_error=?5,conversation_id=COALESCE(?6,conversation_id),updated_at=?7 WHERE id=?1 AND status='running'",params![job.id,job_status,utc_string(next),enabled,error,conversation_id,utc_string(time)])?;
        tx.commit()
    })?;
    let level=match status {"success"=>"info","waiting"=>"warn",_=>"error"};
    state.log(level,"jobs","run",if admission_rejected{"rejected"}else{status},conversation_id,json!({"job_id":job.id,"job_run_id":job.run_id,"next_scheduled_at":utc_string(next)}),match status {"success"=>"Zakończono zadanie","waiting"=>"Zadanie czeka na zgodę użytkownika",_=>if admission_rejected{"Zadanie czeka: inne zapytanie przejęło wykonanie"}else{"Zadanie zakończone błędem"}})?;
    changed(state);Ok(())
}

/// Rozmowa zadania: dostawca zadania (pusty = domyślny), a przy folderze pracy tryb lokalny z włączonym trybem autonomicznym, żeby zadanie
/// nie utknęło na pierwszej karcie. Zgody nadal wydaje polityka z Ustawień → Tryb autonomiczny (karty `delegate`/`app_config` zawsze
/// czekają na człowieka, a polecenia destrukcyjne przy włączonej blokadzie też). Zwraca (id rozmowy, tryb lokalny, folder).
fn prepare_conversation(state:&AppState,job:&Claimed)->Result<(String,bool,String),String> {
    let conversation=if job.provider.is_empty() {state.create()?} else {state.create_with_provider(&job.provider)?};
    let conv=conversation["id"].as_str().ok_or("Nie można odczytać rozmowy zadania")?.to_string();
    let local=!job.working_directory.trim().is_empty();
    state.with_db(|db| {
        db.execute("UPDATE conversations SET title=?2 WHERE id=?1",params![conv,format!("Zadanie · {}",job.title)])?;
        db.execute("UPDATE scheduled_job_runs SET conversation_id=?2 WHERE id=?1",params![job.run_id,conv])?;
        db.execute("UPDATE scheduled_jobs SET conversation_id=?2 WHERE id=?1",params![job.id,conv])?;
        Ok(())
    })?;
    if local {crate::autonomy::set_enabled(state,&conv,true)?;}
    Ok((conv,local,job.working_directory.trim().to_string()))
}

#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum Trigger {Manual,Auto}

pub async fn run(state:Arc<AppState>,job_id:String)->Result<(),String> { run_as(state,job_id,Trigger::Manual).await }

pub async fn run_as(state:Arc<AppState>,job_id:String,trigger:Trigger)->Result<(),String> {
    let job=claim(&state,&job_id)?;
    let message=if trigger==Trigger::Auto {"Harmonogram uruchomił zadanie automatycznie"} else {"Użytkownik uruchomił zadanie ręcznie"};
    if let Err(e)=state.log("info","jobs","run","started",None,json!({"job_id":job.id,"job_run_id":job.run_id,"trigger":if trigger==Trigger::Auto{"auto"}else{"manual"}}),message) {
        let _=finalize(&state,&job,"error",Some(&e),None,true);return Err(e);
    }
    changed(&state);
    let mut conversation_id=None;
    let result=async {
        let (conv,local,cwd)=prepare_conversation(&state,&job)?;
        conversation_id=Some(conv.clone());
        crate::core::send(state.clone(),conv,job.prompt.clone(),local,cwd).await
    }.await;
    let admission_rejected=result.as_ref().err().map(|e|e.starts_with("Inne zadanie nadal trwa")).unwrap_or(false);
    // Karta czekająca na człowieka (zgoda, zlecenie, zmiana konfiguracji) to nie sukces: zadanie dostaje status `waiting`.
    let waiting=result.is_ok()&&conversation_id.as_deref().map(|conv|crate::autonomy::pending_card(&state,conv).ok().flatten().is_some()).unwrap_or(false);
    let status=if result.is_err() {"error"} else if waiting {"waiting"} else {"success"};
    finalize(&state,&job,status,result.as_ref().err().map(String::as_str),conversation_id.as_deref(),admission_rejected)?;
    if trigger==Trigger::Auto&&!admission_rejected {
        let key=format!("job:{}",job.id);
        match status {
            "success"=>crate::notices::push(&state,"info","jobs",&key,&format!("Zadanie „{}” zakończone",job.title),"Harmonogram wykonał zadanie automatycznie."),
            "waiting"=>crate::notices::push(&state,"warning","jobs",&key,&format!("Zadanie „{}” czeka na Ciebie",job.title),"Zadanie zatrzymało się na karcie wymagającej zgody. Otwórz jego rozmowę."),
            _=>crate::notices::push(&state,"error","jobs",&key,&format!("Zadanie „{}” zakończone błędem",job.title),result.as_ref().err().map(String::as_str).unwrap_or("Nieznany błąd")),
        }
    }
    result
}

/// Wiersz zadania do walidacji.
struct JobRow {id:String,title:String,prompt:String,scheduled_at:String,anchor:String,recurrence:String,cron:String,auto_run:bool,folder:String,provider:String}

/// Najkrótszy odstęp między kolejnymi terminami wyrażenia cron (z najbliższych 8) musi wynosić co najmniej `MIN_AUTO_INTERVAL_MINUTES`.
fn min_interval(cron_expr:&str,time:DateTime<Utc>)->Result<(),String> {
    let times=crate::cron::Cron::parse(cron_expr)?.upcoming(time,8)?;
    let shortest=times.windows(2).map(|w|(w[1]-w[0]).num_minutes()).min().unwrap_or(i64::MAX);
    if shortest<MIN_AUTO_INTERVAL_MINUTES {
        return Err(format!("Zadanie automatyczne z cronem „{cron_expr}” uruchamiałoby się co {shortest} min; najkrótszy dozwolony odstęp to {MIN_AUTO_INTERVAL_MINUTES} min."));
    }
    Ok(())
}

/// Czy zadanie da się bezpiecznie wykonywać: treść, cykl, termin, wyrażenie cron (i odstęp dla automatu), folder pracy i dostawca.
fn check_job(row:&JobRow,time:DateTime<Utc>)->Result<(),String> {
    if row.title.trim().is_empty() {return Err("Zadanie nie ma nazwy.".into());}
    if row.prompt.trim().is_empty() {return Err("Zadanie nie ma treści (prompt jest pusty).".into());}
    if !RECURRENCES.contains(&row.recurrence.as_str()) {return Err(format!("Nieznany cykl zadania „{}”.",row.recurrence));}
    parse_utc(&row.scheduled_at).map_err(|_|format!("Nieprawidłowy termin zadania „{}”.",row.scheduled_at))?;
    if row.recurrence=="cron" {
        if row.cron.trim().is_empty() {return Err("Brak wyrażenia cron.".into());}
        crate::cron::Cron::parse(&row.cron).map_err(|e|format!("Błędne wyrażenie cron „{}”: {e}",row.cron))?;
        if row.auto_run {min_interval(&row.cron,time)?;}
    }
    if row.recurrence!="once" {next_occurrence(&row.anchor,&row.recurrence,&row.cron,time).map_err(|e|format!("Nie da się wyliczyć następnego terminu: {e}"))?;}
    let folder=row.folder.trim();
    if !folder.is_empty()&&!std::path::Path::new(folder).is_dir() {return Err(format!("Folder pracy „{folder}” nie istnieje."));}
    if !row.provider.is_empty()&&!JOB_PROVIDERS.contains(&row.provider.as_str()) {return Err(format!("Nieznany dostawca zadania „{}”.",row.provider));}
    Ok(())
}

/// Zadania włączone, ale błędne, są zatrzymywane: status `error`, wyłączone, powód w `last_error`, wpis w dzienniku i powiadomienie.
/// Zwraca liczbę zatrzymanych zadań. Pozostałe zadania nie są dotykane.
fn quarantine_invalid(state:&AppState,time:DateTime<Utc>)->Result<usize,String> {
    let rows:Vec<JobRow>=state.with_read(|db| {
        let mut stmt=db.prepare("SELECT id,title,prompt,scheduled_at,anchor_local,recurrence,cron_expr,auto_run,working_directory,provider FROM scheduled_jobs WHERE enabled=1 AND status!='running'")?;
        let rows=stmt.query_map([],|r|Ok(JobRow{id:r.get(0)?,title:r.get(1)?,prompt:r.get(2)?,scheduled_at:r.get(3)?,anchor:r.get(4)?,recurrence:r.get(5)?,cron:r.get(6)?,auto_run:r.get(7)?,folder:r.get(8)?,provider:r.get(9)?}))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    let mut stopped=0;
    for row in &rows {
        let Err(reason)=check_job(row,time) else {continue};
        let reason=redact(&reason);
        state.with_db(|db| {
            let tx=db.unchecked_transaction()?;
            let changed=tx.execute("UPDATE scheduled_jobs SET status='error',enabled=0,last_error=?2,updated_at=?3 WHERE id=?1 AND status!='running'",params![row.id,reason,utc_string(time)])?;
            if changed==1 {tx.execute("INSERT INTO scheduled_job_runs(id,job_id,scheduled_for,started_at,finished_at,status,last_error) VALUES(?1,?2,?3,?4,?4,'error',?5)",params![id(),row.id,row.scheduled_at,utc_string(time),reason])?;}
            tx.commit()
        })?;
        let _=state.log("error","jobs","validate","error",None,json!({"job_id":row.id,"title":row.title}),&format!("Zadanie jest błędne i zostało zatrzymane: {reason}"));
        crate::notices::push(state,"error","jobs",&format!("job:{}",row.id),&format!("Zadanie „{}” jest błędne i zostało zatrzymane",row.title),&reason);
        stopped+=1;
    }
    if stopped>0 {changed(state);}
    Ok(stopped)
}

/// Przegląd po starcie aplikacji: zatrzymuje błędne zadania, a o zadaniach z błędem, pominiętych i czekających na człowieka oraz o aktywnym
/// automacie powiadamia (klucz `job:<id>`, więc ponowny przegląd nie dubluje kart).
pub fn startup_review(state:&AppState)->Result<(),String> {
    let time=Utc::now();
    let stopped=quarantine_invalid(state,time)?;
    let rows:Vec<(String,String,String,bool,bool,String,Option<String>)>=state.with_read(|db| {
        let mut stmt=db.prepare("SELECT id,title,status,enabled,auto_run,scheduled_at,last_error FROM scheduled_jobs ORDER BY scheduled_at,id")?;
        let rows=stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    let (mut errors,mut missed,mut waiting)=(0,0,0);
    for (job,title,status,_,_,_,last_error) in &rows {
        let key=format!("job:{job}");
        let detail=last_error.clone().unwrap_or_default();
        match status.as_str() {
            "error"=>{errors+=1;crate::notices::push(state,"error","jobs",&key,&format!("Zadanie „{title}” ma błąd"),&detail);}
            "missed"=>{missed+=1;crate::notices::push(state,"warning","jobs",&key,&format!("Zadanie „{title}” pominięte"),&detail);}
            "waiting"=>{waiting+=1;crate::notices::push(state,"warning","jobs",&key,&format!("Zadanie „{title}” czeka na Ciebie"),"Zadanie zatrzymało się na karcie wymagającej zgody. Otwórz jego rozmowę.");}
            _=>{}
        }
    }
    let automatic:Vec<_>=rows.iter().filter(|r|r.3&&r.4).collect();
    if !automatic.is_empty() {
        let next=automatic.iter().filter_map(|r|parse_utc(&r.5).ok().map(|d|(d,r.1.clone()))).min();
        let next_text=next.map(|(d,t)|format!(" Najbliższe: „{t}” {}.",d.with_timezone(&Warsaw).format("%d.%m.%Y %H:%M"))).unwrap_or_default();
        crate::notices::push(state,"info","jobs","jobs_summary","Harmonogram po starcie",&format!("Aktywne zadania automatyczne: {}.{next_text} Zadania działają tylko przy otwartej aplikacji.",automatic.len()));
    }
    state.log("info","jobs","startup_review","success",None,json!({"jobs":rows.len(),"automatic":automatic.len(),"stopped":stopped,"errors":errors,"missed":missed,"waiting":waiting}),"Przegląd zadań po starcie aplikacji")?;
    Ok(())
}

pub fn recover(state:&AppState)->Result<(),String> {
    let rows=state.with_db(|db| {
        let mut stmt=db.prepare("SELECT id,scheduled_at,anchor_local,recurrence,cron_expr FROM scheduled_jobs WHERE status='running'")?;
        let rows=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    if rows.is_empty(){return Ok(());}
    let time=Utc::now();
    for (id,scheduled,anchor,recurrence,cron) in &rows {
        let scheduled=parse_utc(scheduled)?;
        let next=if recurrence=="once"{scheduled}else{next_occurrence(anchor,recurrence,cron,time.max(scheduled))?};
        state.with_db(|db| {
            let tx=db.unchecked_transaction()?;
            tx.execute("UPDATE scheduled_jobs SET status='missed',last_error='Poprzednie wykonanie przerwano; wynik API może być nieznany. Nie ponowiono automatycznie.',scheduled_at=?2,enabled=?3,updated_at=?4 WHERE id=?1 AND status='running'",params![id,utc_string(next),recurrence!="once",utc_string(time)])?;
            tx.execute("UPDATE scheduled_job_runs SET status='missed',finished_at=?2,last_error='Wynik poprzedniego wykonania jest nieznany po przerwaniu aplikacji' WHERE job_id=?1 AND status='running'",params![id,utc_string(time)])?;
            tx.commit()
        })?;
    }
    state.log("warn","jobs","recovery","unknown",None,json!({"count":rows.len()}),"Oznaczono przerwane zadania; bez automatycznego ponowienia")?;
    changed(state);Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn state()->(AppState,PathBuf) {
        let path=std::env::temp_dir().join(format!("claude-jobs-{}.sqlite3",id()));
        let state=AppState::open(&path).unwrap();state.with_db(install_schema).unwrap();(state,path)
    }
    fn date(s:&str)->DateTime<Utc>{parse_utc(s).unwrap()}
    fn first_id(state:&AppState)->String {list(state).unwrap()[0]["id"].as_str().unwrap().to_string()}

    #[test]
    fn daily_and_weekly_follow_warsaw_clock_across_dst() {
        let anchor="2026-03-28T02:30:00";
        let spring=next_after(anchor,"daily",date("2026-03-28T03:00:00Z")).unwrap();
        assert_eq!(spring,date("2026-03-29T01:30:00Z"));
        assert_eq!(next_after(anchor,"daily",spring).unwrap(),date("2026-03-30T00:30:00Z"));
        let autumn=next_after("2026-10-24T02:30:00","daily",date("2026-10-24T03:00:00Z")).unwrap();
        assert_eq!(autumn,date("2026-10-25T00:30:00Z"));
        assert_eq!(next_after("2026-10-24T02:30:00","daily",date("2026-10-25T00:45:00Z")).unwrap(),date("2026-10-26T01:30:00Z"));
        let weekly=next_after("2026-03-22T02:30:00","weekly",date("2026-03-22T03:00:00Z")).unwrap();
        assert_eq!(weekly,date("2026-03-29T01:30:00Z"));
        assert_eq!(next_after("2026-03-22T02:30:00","weekly",weekly).unwrap(),date("2026-04-05T00:30:00Z"));
    }

    #[test]
    fn tick_marks_due_once_and_never_starts_api() {
        let (state,path)=state();
        save(&state,None,"Test".into(),"Read-only question".into(),"2030-01-01T10:00:00Z".into(),"once".into(),true).unwrap();
        tick_at(&state,date("2030-01-01T10:01:00Z")).unwrap();
        assert_eq!(list(&state).unwrap()[0]["status"],"due");
        let logs=state.with_db(|db|db.query_row("SELECT COUNT(*) FROM technical_logs",[],|r|r.get::<_,i64>(0))).unwrap();
        tick_at(&state,date("2030-01-01T10:02:00Z")).unwrap();
        assert_eq!(state.with_db(|db|db.query_row("SELECT COUNT(*) FROM technical_logs",[],|r|r.get::<_,i64>(0))).unwrap(),logs);
        assert_eq!(state.with_db(|db|db.query_row("SELECT COUNT(*) FROM conversations",[],|r|r.get::<_,i64>(0))).unwrap(),0);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn running_claim_blocks_duplicates_and_mutations() {
        let (state,path)=state();
        save(&state,None,"Test".into(),"question".into(),"2030-01-01T10:00:00Z".into(),"once".into(),true).unwrap();
        let id=first_id(&state);let job=claim(&state,&id).unwrap();
        assert!(claim(&state,&id).is_err());assert!(remove(&state,&id).is_err());
        assert!(save(&state,Some(id.clone()),"Changed".into(),"other".into(),"2030-01-02T10:00:00Z".into(),"once".into(),true).is_err());
        finalize(&state,&job,"error",Some("admission busy"),None,true).unwrap();
        let row=&list(&state).unwrap()[0];assert_eq!(row["status"],"due");assert_eq!(row["enabled"],true);
        remove(&state,&id).unwrap();
        assert_eq!(state.with_db(|db|db.query_row("SELECT COUNT(*) FROM scheduled_job_runs",[],|r|r.get::<_,i64>(0))).unwrap(),1);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn editing_metadata_preserves_original_local_anchor() {
        let (state,path)=state();
        save(&state,None,"Daily".into(),"question".into(),"2030-03-30T01:30:00Z".into(),"daily".into(),true).unwrap();
        let id=first_id(&state);
        state.with_db(|db|db.execute("UPDATE scheduled_jobs SET scheduled_at='2030-03-31T01:30:00.000Z',anchor_local='2030-03-30T02:30:00' WHERE id=?1",[&id])).unwrap();
        save(&state,Some(id.clone()),"Renamed".into(),"question".into(),"2030-03-31T01:30:00Z".into(),"daily".into(),true).unwrap();
        let anchor=state.with_db(|db|db.query_row("SELECT anchor_local FROM scheduled_jobs WHERE id=?1",[id],|r|r.get::<_,String>(0))).unwrap();
        assert_eq!(anchor,"2030-03-30T02:30:00");
        assert_eq!(next_after(&anchor,"daily",date("2030-03-31T01:30:00Z")).unwrap(),date("2030-04-01T00:30:00Z"));
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn overdue_cycles_skip_catchup_and_recovery_never_repeats() {
        let (state,path)=state();
        assert_eq!(next_after("2026-01-01T08:00:00","daily",date("2026-10-28T12:00:00Z")).unwrap(),date("2026-10-29T07:00:00Z"));
        save(&state,None,"Once".into(),"question".into(),"2030-01-01T10:00:00Z".into(),"once".into(),true).unwrap();
        let id=first_id(&state);let _job=claim(&state,&id).unwrap();recover(&state).unwrap();
        let row=&list(&state).unwrap()[0];assert_eq!(row["status"],"missed");assert_eq!(row["enabled"],false);
        tick_at(&state,date("2031-01-01T10:00:00Z")).unwrap();
        assert_eq!(list(&state).unwrap()[0]["status"],"missed");
        assert!(state.with_db(|db|db.query_row("SELECT COUNT(*) FROM conversations",[],|r|r.get::<_,i64>(0))).unwrap()==0);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    // ---- cron, automat, karencja ----
    fn row(state:&AppState,id:&str)->Value {list(state).unwrap().as_array().unwrap().iter().find(|j|j["id"]==id).unwrap().clone()}
    fn by_title(state:&AppState,title:&str)->String {
        list(state).unwrap().as_array().unwrap().iter().find(|j|j["title"]==title).unwrap()["id"].as_str().unwrap().to_string()
    }
    /// Nowe zadanie z interfejsu; tytuł jest unikalny w teście, więc po nim odnajdujemy id.
    fn gui(state:&AppState,title:&str,prompt:&str,recurrence:&str,cron:Option<&str>,auto:bool)->String {
        save_gui(state,Draft{job_id:None,title:title.into(),prompt:prompt.into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:recurrence.into(),enabled:true},Patch{cron_expr:cron.map(str::to_string),auto_run:Some(auto),..Patch::default()}).unwrap();
        by_title(state,title)
    }
    fn set_scheduled(state:&AppState,id:&str,when:&str) {
        state.with_db(|db|db.execute("UPDATE scheduled_jobs SET scheduled_at=?2,status='scheduled' WHERE id=?1",params![id,when])).unwrap();
    }

    #[test]
    fn cron_job_is_scheduled_from_its_expression_and_advances_after_a_run() {
        let (state,path)=state();
        let id=gui(&state,"Raport","Raport","cron",Some("30 8 * * 1-5"),false);
        let job=row(&state,&id);
        assert_eq!(job["recurrence"],"cron");assert_eq!(job["cron_expr"],"30 8 * * 1-5");
        let scheduled=parse_utc(job["scheduled_at"].as_str().unwrap()).unwrap();
        assert!(scheduled>Utc::now());
        let local=scheduled.with_timezone(&Warsaw);
        assert_eq!(local.format("%H:%M").to_string(),"08:30");
        assert!(!matches!(local.format("%a").to_string().as_str(),"Sat"|"Sun"));
        // Po wykonaniu następny termin liczy się z wyrażenia, a nie z kotwicy dobowej.
        let claimed=claim(&state,&id).unwrap();
        finalize(&state,&claimed,"success",None,None,false).unwrap();
        let after=row(&state,&id);
        assert_eq!(after["status"],"success");assert_eq!(after["enabled"],true);
        assert_eq!(parse_utc(after["scheduled_at"].as_str().unwrap()).unwrap().with_timezone(&Warsaw).format("%H:%M").to_string(),"08:30");
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_or_missing_cron_is_rejected_and_other_recurrences_drop_the_expression() {
        let (state,path)=state();
        let attempt=|recurrence:&str,cron:Option<&str>|save_gui(&state,Draft{job_id:None,title:"X".into(),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:recurrence.into(),enabled:true},Patch{cron_expr:cron.map(str::to_string),..Patch::default()});
        assert!(attempt("cron",None).unwrap_err().contains("cron"));
        assert!(attempt("cron",Some("")).is_err());
        assert!(attempt("cron",Some("61 * * * *")).unwrap_err().contains("zakresem"));
        assert!(attempt("monthly",None).is_err());
        assert!(list(&state).unwrap().as_array().unwrap().is_empty());
        let id=gui(&state,"d","p","daily",Some("* * * * *"),false);
        assert_eq!(row(&state,&id)["cron_expr"],"");
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_bridge_and_the_model_can_never_turn_automation_on() {
        let (state,path)=state();
        // Nowe zadanie z mostu/modelu: bez automatu, folderu i dostawcy.
        save(&state,None,"Z mostu".into(),"p".into(),"2030-01-01T10:00:00Z".into(),"once".into(),true).unwrap();
        let id=first_id(&state);
        let job=row(&state,&id);assert_eq!(job["auto_run"],false);assert_eq!(job["working_directory"],"");assert_eq!(job["provider"],"");
        // Użytkownik włącza automat, folder i dostawcę.
        let dir=tempfile::tempdir().unwrap();
        save_gui(&state,Draft{job_id:Some(id.clone()),title:"Z mostu".into(),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:"once".into(),enabled:true},Patch{auto_run:Some(true),working_directory:Some(dir.path().to_string_lossy().into()),provider:Some("openai".into()),..Patch::default()}).unwrap();
        let job=row(&state,&id);assert_eq!(job["auto_run"],true);assert_eq!(job["provider"],"openai");
        // Zmiana tytułu/terminu z mostu przy tej samej treści zostawia automat, ale nie zmienia folderu ani dostawcy.
        save(&state,Some(id.clone()),"Nowy tytuł".into(),"p".into(),"2030-01-02T10:00:00Z".into(),"once".into(),true).unwrap();
        let job=row(&state,&id);assert_eq!(job["auto_run"],true);assert_eq!(job["provider"],"openai");assert_eq!(job["working_directory"],dir.path().to_string_lossy().to_string());
        // Zmiana treści z mostu wyłącza automat (wstrzyknięty prompt nie startuje sam).
        save(&state,Some(id.clone()),"Nowy tytuł".into(),"inna treść".into(),"2030-01-02T10:00:00Z".into(),"once".into(),true).unwrap();
        assert_eq!(row(&state,&id)["auto_run"],false);
        // Interfejs edytujący treść bez dotykania automatu zachowuje jego stan.
        save_gui(&state,Draft{job_id:Some(id.clone()),title:"Nowy tytuł".into(),prompt:"jeszcze inna".into(),scheduled_at:"2030-01-02T10:00:00Z".into(),recurrence:"once".into(),enabled:true},Patch{auto_run:Some(true),..Patch::default()}).unwrap();
        save_gui(&state,Draft{job_id:Some(id.clone()),title:"Nowy tytuł".into(),prompt:"jeszcze inna 2".into(),scheduled_at:"2030-01-02T10:00:00Z".into(),recurrence:"once".into(),enabled:true},Patch::default()).unwrap();
        assert_eq!(row(&state,&id)["auto_run"],true);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn job_folder_and_provider_are_validated() {
        let (state,path)=state();
        let attempt=|patch:Patch|save_gui(&state,Draft{job_id:None,title:"X".into(),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:"once".into(),enabled:true},patch);
        assert!(attempt(Patch{working_directory:Some("/nie-ma-takiego-folderu-xyz".into()),..Patch::default()}).unwrap_err().contains("Folder"));
        assert!(attempt(Patch{provider:Some("claude_code".into()),..Patch::default()}).unwrap_err().contains("Dostawca"));
        assert!(attempt(Patch{provider:Some("codex".into()),..Patch::default()}).is_err());
        assert!(attempt(Patch{provider:Some("openrouter".into()),..Patch::default()}).is_ok());
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn auto_tick_picks_only_due_auto_jobs_within_the_grace_window_one_at_a_time() {
        let (state,path)=state();
        let manual=gui(&state,"ręczne","p","once",None,false);
        let first=gui(&state,"auto 1","p","once",None,true);
        // Dwa zadania automatyczne: wybierane po kolei od najstarszego terminu.
        let second=gui(&state,"auto 2","p","once",None,true);
        set_scheduled(&state,&manual,"2030-01-01T10:00:00.000Z");
        set_scheduled(&state,&first,"2030-01-01T10:00:00.000Z");
        set_scheduled(&state,&second,"2030-01-01T10:01:00.000Z");
        let now=date("2030-01-01T10:02:00Z");
        assert_eq!(auto_tick(&state,now).unwrap(),Some(first.clone()),"najstarszy termin, nigdy zadanie ręczne");
        assert_eq!(row(&state,&manual)["status"],"due","zadanie ręczne tylko oznaczone jako do wykonania");
        // Gdy jedno zadanie jest w toku, nic więcej nie startuje.
        let _job=claim(&state,&first).unwrap();
        assert_eq!(auto_tick(&state,now).unwrap(),None);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn stale_auto_jobs_are_skipped_not_caught_up() {
        let (state,path)=state();
        let once=gui(&state,"jednorazowe","p","once",None,true);
        save_gui(&state,Draft{job_id:None,title:"cykliczne".into(),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:"cron".into(),enabled:true},Patch{cron_expr:Some("0 10 * * *".into()),auto_run:Some(true),..Patch::default()}).unwrap();
        let cyclic=by_title(&state,"cykliczne");
        let manual=gui(&state,"ręczne","p","once",None,false);
        for id in [&once,&cyclic,&manual] {set_scheduled(&state,id,"2030-01-01T09:00:00.000Z");}
        // Aplikacja wstaje 3 godziny po terminie (okno karencji to 10 minut).
        let now=date("2030-01-01T12:00:00Z");
        assert_eq!(auto_tick(&state,now).unwrap(),None);
        let once_row=row(&state,&once);
        assert_eq!(once_row["status"],"missed");assert_eq!(once_row["enabled"],false);
        assert!(once_row["last_error"].as_str().unwrap().contains("nie jest nadrabiane"));
        let cyclic_row=row(&state,&cyclic);
        assert_eq!(cyclic_row["status"],"missed");assert_eq!(cyclic_row["enabled"],true);
        let next=parse_utc(cyclic_row["scheduled_at"].as_str().unwrap()).unwrap();
        assert!(next>now,"następny termin jest w przyszłości: {next}");
        assert_eq!(next.with_timezone(&Warsaw).format("%H:%M").to_string(),"10:00");
        assert_eq!(row(&state,&manual)["status"],"due","zadania ręcznego karencja nie dotyczy");
        let missed:i64=state.with_db(|db|db.query_row("SELECT COUNT(*) FROM scheduled_job_runs WHERE status='missed'",[],|r|r.get(0))).unwrap();
        assert_eq!(missed,2);
        // Kolejny tik niczego nie zmienia i nie tworzy rozmów.
        assert_eq!(auto_tick(&state,now).unwrap(),None);
        assert_eq!(state.with_db(|db|db.query_row("SELECT COUNT(*) FROM conversations",[],|r|r.get::<_,i64>(0))).unwrap(),0);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_waiting_recurring_job_becomes_due_again_at_its_next_term() {
        let (state,path)=state();
        let id=gui(&state,"cykl","p","cron",Some("0 * * * *"),true);
        let claimed=claim(&state,&id).unwrap();
        finalize(&state,&claimed,"waiting",None,None,false).unwrap();
        assert_eq!(row(&state,&id)["status"],"waiting");
        let next=parse_utc(row(&state,&id)["scheduled_at"].as_str().unwrap()).unwrap();
        tick_at(&state,next+Duration::minutes(1)).unwrap();
        assert_eq!(row(&state,&id)["status"],"due");
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn job_conversation_uses_the_job_provider_and_autonomy_only_with_a_folder() {
        let (state,path)=state();
        let dir=tempfile::tempdir().unwrap();
        let local_id=gui(&state,"lokalne","p","once",None,true);
        save_gui(&state,Draft{job_id:Some(local_id.clone()),title:"lokalne".into(),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:"once".into(),enabled:true},Patch{auto_run:Some(true),working_directory:Some(dir.path().to_string_lossy().into()),provider:Some("openrouter".into()),..Patch::default()}).unwrap();
        let job=claim(&state,&local_id).unwrap();
        let (conv,local,cwd)=prepare_conversation(&state,&job).unwrap();
        assert!(local);assert_eq!(cwd,dir.path().to_string_lossy().to_string());
        assert!(crate::autonomy::enabled(&state,&conv).unwrap(),"zadanie lokalne działa pod polityką trybu autonomicznego");
        assert_eq!(state.provider(&conv).unwrap(),"openrouter");
        assert_eq!(row(&state,&local_id)["conversation_id"],conv);
        finalize(&state,&job,"success",None,Some(&conv),false).unwrap();
        // Zadanie bez folderu: zwykła rozmowa w trybie Czat, bez automatu agenta.
        let chat_id=gui(&state,"czat","p","once",None,true);
        let job=claim(&state,&chat_id).unwrap();
        let (conv,local,_)=prepare_conversation(&state,&job).unwrap();
        assert!(!local);assert!(!crate::autonomy::enabled(&state,&conv).unwrap());
        drop(state);std::fs::remove_file(path).unwrap();
    }

    // ---- walidacja zadań, odstęp crona, przegląd po starcie ----
    fn corrupt_job(state:&AppState,id:&str,column:&str,value:&str) {
        state.with_db(|db|db.execute(&format!("UPDATE scheduled_jobs SET {column}=?2 WHERE id=?1"),params![id,value])).unwrap();
    }

    #[test]
    fn invalid_job_is_stopped_with_reason_log_and_notice_while_others_keep_running() {
        let (state,path)=state();
        let bad=gui(&state,"zepsute","p","cron",Some("0 10 * * *"),true);
        let good=gui(&state,"dobre","p","cron",Some("0 11 * * *"),true);
        corrupt_job(&state,&bad,"cron_expr","to nie jest cron");
        set_scheduled(&state,&good,"2026-01-01T10:00:00.000Z");
        let picked=auto_tick(&state,date("2026-01-01T10:01:00Z")).unwrap();
        assert_eq!(picked.as_deref(),Some(good.as_str()),"błędne zadanie nie może zatrzymać zegara dla pozostałych");
        let stopped=row(&state,&bad);
        assert_eq!((stopped["status"].as_str().unwrap(),stopped["enabled"].as_bool().unwrap()),("error",false));
        assert!(stopped["last_error"].as_str().unwrap().contains("cron"),"{stopped}");
        assert!(crate::notices::list(&state).iter().any(|n|n.key==format!("job:{bad}")&&n.level=="error"));
        let logs=state.with_read(|db|db.query_row("SELECT COUNT(*) FROM technical_logs WHERE category='jobs' AND action='validate' AND level='error'",[],|r|r.get::<_,i64>(0))).unwrap();
        assert_eq!(logs,1);
        // Ponowny tik nie zatrzymuje go drugi raz.
        auto_tick(&state,date("2026-01-01T10:02:00Z")).unwrap();
        let again=state.with_read(|db|db.query_row("SELECT COUNT(*) FROM technical_logs WHERE action='validate'",[],|r|r.get::<_,i64>(0))).unwrap();
        assert_eq!(again,1);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn missing_folder_provider_and_empty_prompt_stop_the_job() {
        let (state,path)=state();
        let a=gui(&state,"folder","p","once",None,false);
        let b=gui(&state,"dostawca","p","once",None,false);
        let c=gui(&state,"pusty","p","once",None,false);
        corrupt_job(&state,&a,"working_directory","/nie/ma/takiego/folderu");
        corrupt_job(&state,&b,"provider","nieznany");
        corrupt_job(&state,&c,"prompt","   ");
        auto_tick(&state,date("2026-01-01T10:00:00Z")).unwrap();
        for id in [&a,&b,&c] {assert_eq!(row(&state,id)["status"],"error","{}",row(&state,id));}
        assert!(row(&state,&a)["last_error"].as_str().unwrap().contains("Folder pracy"));
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn automatic_cron_must_keep_the_minimum_interval() {
        let (state,path)=state();
        let attempt=|cron:&str,auto:bool|save_gui(&state,Draft{job_id:None,title:format!("c {cron} {auto}"),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:"cron".into(),enabled:true},Patch{cron_expr:Some(cron.into()),auto_run:Some(auto),..Patch::default()});
        assert!(attempt("* * * * *",true).unwrap_err().contains("najkrótszy dozwolony odstęp"));
        assert!(attempt("0,5 * * * *",true).is_err(),"nierówny rytm też liczy się po najkrótszym odstępie");
        attempt("*/15 * * * *",true).unwrap();
        attempt("* * * * *",false).unwrap();
        let rejected=state.with_read(|db|db.query_row("SELECT COUNT(*) FROM technical_logs WHERE category='jobs' AND action='save' AND status='rejected'",[],|r|r.get::<_,i64>(0))).unwrap();
        assert_eq!(rejected,2,"odrzucone zapisy trafiają do dziennika");
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn untrusted_schedule_change_switches_the_automation_off() {
        let (state,path)=state();
        let id=gui(&state,"auto","p","cron",Some("0 10 * * *"),true);
        let same=|cron:&str|save_with_cron(&state,Draft{job_id:Some(id.clone()),title:"auto".into(),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:"cron".into(),enabled:true},Some(cron.into()));
        same("0 10 * * *").unwrap();
        assert_eq!(row(&state,&id)["auto_run"],true,"ten sam harmonogram i treść zachowują automat");
        same("0 12 * * *").unwrap();
        assert_eq!(row(&state,&id)["auto_run"],false,"zmiana harmonogramu z ścieżki niezaufanej wyłącza automat");
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn saving_a_fixed_job_dismisses_its_notice() {
        let (state,path)=state();
        let id=gui(&state,"naprawa","p","cron",Some("0 10 * * *"),false);
        corrupt_job(&state,&id,"cron_expr","zle");
        auto_tick(&state,date("2026-01-01T10:00:00Z")).unwrap();
        assert!(crate::notices::list(&state).iter().any(|n|n.key==format!("job:{id}")));
        save_gui(&state,Draft{job_id:Some(id.clone()),title:"naprawa".into(),prompt:"p".into(),scheduled_at:"2030-01-01T10:00:00Z".into(),recurrence:"cron".into(),enabled:true},Patch{cron_expr:Some("0 10 * * *".into()),..Patch::default()}).unwrap();
        assert!(!crate::notices::list(&state).iter().any(|n|n.key==format!("job:{id}")));
        assert_eq!(row(&state,&id)["status"],"scheduled");
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn startup_review_reports_errors_waiting_and_active_automation() {
        let (state,path)=state();
        let auto=gui(&state,"codzienne","p","cron",Some("0 10 * * *"),true);
        let broken=gui(&state,"zepsute","p","once",None,false);
        let waiting=gui(&state,"czeka","p","once",None,false);
        corrupt_job(&state,&broken,"recurrence","dziwny");
        corrupt_job(&state,&waiting,"status","waiting");
        startup_review(&state).unwrap();
        let notices=crate::notices::list(&state);
        let level=|key:&str|notices.iter().find(|n|n.key==key).map(|n|n.level.clone());
        assert_eq!(level(&format!("job:{broken}")).as_deref(),Some("error"));
        assert_eq!(level(&format!("job:{waiting}")).as_deref(),Some("warning"));
        assert_eq!(level("jobs_summary").as_deref(),Some("info"));
        assert!(notices.iter().find(|n|n.key=="jobs_summary").unwrap().text.contains("codzienne"),"{notices:?}");
        assert!(level(&format!("job:{auto}")).is_none(),"zdrowe zadanie nie dostaje własnego powiadomienia");
        // Ponowny przegląd nie dubluje kart.
        let before=notices.len();startup_review(&state).unwrap();
        assert_eq!(crate::notices::list(&state).len(),before);
        drop(state);std::fs::remove_file(path).unwrap();
    }
}
