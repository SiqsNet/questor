//! Request lifecycle and fallback policy. Public command boundaries still use String errors.
use crate::{store::{AppState, id}, usage};
use serde_json::{json, Value};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);
/// Limit jednego wywołania modelu w turze (ustawienie `model_call_timeout_seconds`, domyślnie 180 s).
pub fn turn_timeout(state: &AppState) -> Duration {
    Duration::from_secs(crate::autonomy::settings(state).map(|s| s.model_call_timeout_seconds as u64).unwrap_or(180))
}
tokio::task_local! {pub static TURN_DEADLINE:tokio::time::Instant;}
pub fn remaining(limit:Duration)->Duration {TURN_DEADLINE.try_with(|d|limit.min(d.saturating_duration_since(tokio::time::Instant::now()).saturating_sub(Duration::from_millis(250)))).unwrap_or(limit)}

tokio::task_local! {pub static TASK_ID: String;}
tokio::task_local! {pub static IN_FALLBACK: bool;}
// Ustawiane na czas ponownej próby po odrzuceniu historii natywnej przez dostawcę (HTTP 400): żądanie idzie z transkryptem tekstowym.
tokio::task_local! {pub static FORCE_TEXT_HISTORY: bool;}
pub fn task_id()->String {TASK_ID.try_with(Clone::clone).unwrap_or_else(|_|id())}
pub fn safe_id(value:&str)->Option<String> {
    (value.len()<=200 && !value.is_empty() && value.bytes().all(|c|c.is_ascii_alphanumeric() || b"-_.:/".contains(&c)) && crate::store::redact(value)==value).then(||value.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind { Timeout, Connection, Interrupted, InvalidJson, Contract, Incomplete, OutputLimit, Refusal, Authentication, RateLimit, Server, InvalidRequest, ResponseTooLarge, Cancelled, Local, Internal }
impl FailureKind {
    pub fn code(self)->&'static str {match self {
        Self::Timeout=>"timeout", Self::Connection=>"connection", Self::Interrupted=>"response_interrupted",
        Self::InvalidJson=>"invalid_json", Self::Contract=>"invalid_agent_response", Self::Incomplete=>"incomplete_response", Self::OutputLimit=>"output_limit",
        Self::Refusal=>"refusal", Self::Authentication=>"authentication", Self::RateLimit=>"rate_limit",
        Self::Server=>"provider_error", Self::InvalidRequest=>"invalid_request", Self::ResponseTooLarge=>"response_too_large", Self::Cancelled=>"cancelled",
        Self::Local=>"local_error", Self::Internal=>"internal_error"
    }}
    pub fn allows_fallback(self)->bool {matches!(self,Self::Timeout|Self::Connection|Self::Interrupted|Self::InvalidJson|Self::Contract|Self::Incomplete|Self::RateLimit|Self::Server)}
    pub fn validation(self)->&'static str {if matches!(self,Self::InvalidJson|Self::Contract|Self::Incomplete|Self::OutputLimit|Self::Refusal) {"failed"} else {"not_completed"}}
}

pub fn http_status(error:&str)->Option<u16> {
    let rest=error.strip_prefix("HTTP ").or_else(||error.strip_prefix("OpenAI HTTP ")).or_else(||error.strip_prefix("OpenRouter HTTP "))?;
    rest.get(..3)?.parse().ok()
}

pub fn classify(error:&str)->FailureKind {
    if error.starts_with("Anulowano") || error.starts_with("[CANCELLED]") {return FailureKind::Cancelled;}
    if error.starts_with("[MODEL_REFUSAL]") {return FailureKind::Refusal;}
    if error.starts_with("[MODEL_TIMEOUT]") || error.starts_with("[TASK_TIMEOUT]") {return FailureKind::Timeout;}
    if error.starts_with("[MODEL_CONNECTION]") {return FailureKind::Connection;}
    if error.starts_with("[MODEL_RESPONSE_INTERRUPTED]") {return FailureKind::Interrupted;}
    if error.starts_with("[INVALID_PROVIDER_JSON]") {return FailureKind::InvalidJson;}
    if error.starts_with("[INVALID_AGENT_RESPONSE]") || error.starts_with("[MODEL_EMPTY_RESPONSE]") {return FailureKind::Contract;}
    if error.starts_with("[MODEL_OUTPUT_LIMIT]") {return FailureKind::OutputLimit;}
    if error.starts_with("[MODEL_INCOMPLETE]") {return FailureKind::Incomplete;}
    if error.starts_with("[MODEL_FAILED]") {return FailureKind::Server;}
    if error.starts_with("[RESPONSE_TOO_LARGE]") {return FailureKind::ResponseTooLarge;}
    if let Some(status)=http_status(error) {return match status {401|403=>FailureKind::Authentication,408|504=>FailureKind::Timeout,429=>FailureKind::RateLimit,500..=599=>FailureKind::Server,_=>FailureKind::InvalidRequest};}
    // Compatibility for existing proxy/team callers; new request errors use stable codes above.
    if error.starts_with("Nie można użyć klucza AI Proxy") {return FailureKind::Connection;}
    if error.starts_with("Błąd połączenia lub timeout") {return FailureKind::Timeout;}
    if error.starts_with("Niepełna odpowiedź proxy") {return FailureKind::Interrupted;}
    if error.starts_with("Niepoprawny JSON odpowiedzi proxy") {return FailureKind::InvalidJson;}
    if error.starts_with("Claude zwrócił odpowiedź w nieprawidłowym formacie") || error.starts_with("Pusta odpowiedź modelu") {return FailureKind::Contract;}
    if error.starts_with("Nie uzyskano żadnej opinii") {return FailureKind::Server;}
    if error.starts_with("[TOOL_") || error.starts_with("[ACCESS_DENIED]") || error.starts_with("[DATA_") || error.starts_with("Folder") {return FailureKind::Local;}
    FailureKind::Internal
}

/// Co jest wysyłane: dostawca, rodzaj akcji, model, identyfikator żądania i cel kosztu (`api_usage.purpose`).
pub struct AttemptSpec<'a> {pub provider:&'static str,pub action:&'static str,pub model:Option<&'a str>,pub request_id:String,pub purpose:&'a str}

/// Ensures dropped/timed-out futures cannot leave usage rows in 'running'.
pub struct Attempt<'a> {
    state:&'a AppState, pub request_id:String, provider:&'static str, action:&'static str,
    conv:Option<&'a str>, model:Option<String>, started:Instant, cancel:Arc<AtomicBool>,
    task_id:String, fallback:bool, finished:bool,
}
impl<'a> Attempt<'a> {
    pub fn start(state:&'a AppState,conv:Option<&'a str>,spec:AttemptSpec<'_>,cancel:Arc<AtomicBool>)->Result<Self,String> {
        let AttemptSpec{provider,action,model,request_id,purpose}=spec;
        usage::start(state,&request_id,conv,purpose)?;
        let usage_provider=if provider=="proxy"{"claude"}else{provider};
        state.with_db(|db|db.execute("UPDATE api_usage SET provider=?2 WHERE request_id=?1 AND finished_at IS NULL",rusqlite::params![request_id,usage_provider]))?;
        let attempt=Self{state,request_id,provider,action,conv,model:model.map(str::to_owned),started:Instant::now(),cancel,task_id:task_id(),fallback:IN_FALLBACK.try_with(|v|*v).unwrap_or(false),finished:false};
        state.log("info",provider,action,"started",conv,attempt.details(None,None,json!({"validation":"pending"})),"Wysłano żądanie AI")?;
        crate::task_events::publish(state,&attempt.task_id,conv,"model.request","running",attempt.details(None,None,json!({"validation":"pending"})))?;
        Ok(attempt)
    }
    fn details(&self,error:Option<&str>,metrics:Option<&Value>,extra:Value)->Value {
        let kind=if self.cancel.load(Ordering::SeqCst) {Some(FailureKind::Cancelled)} else {error.map(classify)};
        let reported_model=metrics.and_then(|m|crate::store::reported_model(&m["model"]));
        let mut value=json!({"provider":self.provider,"model":self.model.as_ref().or(reported_model.as_ref()),"reported_model":reported_model,"request_id":self.request_id,"task_id":self.task_id,"duration_ms":self.started.elapsed().as_millis() as u64,"error_type":kind.map(FailureKind::code),"validation":kind.map(FailureKind::validation).unwrap_or("passed"),"fallback":self.fallback});
        if let Some(metrics)=metrics {value["reasoning_tokens"]=metrics["usage"]["reasoning_tokens"].clone();value["output_tokens"]=metrics["usage"]["output_tokens"].clone();}
        if let Some(fields)=extra.as_object() {value.as_object_mut().unwrap().extend(fields.clone());}
        value
    }
    pub fn finish(&mut self,error:Option<&str>,metrics:Option<&Value>,extra:Value)->Result<(),String> {
        let status=if self.cancel.load(Ordering::SeqCst) {"cancelled"} else {match error.map(classify) {None=>"success",Some(FailureKind::Timeout)=>"timeout",Some(FailureKind::Cancelled)=>"cancelled",_=>"error"}};
        usage::finish(self.state,&self.request_id,status,metrics)?;
        self.state.log(if status=="success" {"info"} else {"error"},self.provider,self.action,status,self.conv,self.details(error,metrics,extra),error.unwrap_or(if status=="cancelled" {"Anulowano przed przyjęciem odpowiedzi"} else {"Odpowiedź AI przeszła walidację"}))?;
        crate::task_events::publish(self.state,&self.task_id,self.conv,"model.response",status,self.details(error,metrics,json!({})))?;
        self.finished=true;
        Ok(())
    }
}
impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let status=if self.cancel.load(Ordering::SeqCst) {"cancelled"} else {"unknown"};
            let _=usage::finish(self.state,&self.request_id,status,None);
            let _=self.state.log("warn",self.provider,self.action,status,self.conv,self.details(Some("[MODEL_RESPONSE_INTERRUPTED] Przerwano oczekiwanie"),None,json!({"validation":"not_completed","error_type":"attempt_dropped"})),"Zakończono przerwane żądanie. Dostawca mógł już je przetworzyć.");
            let _=crate::task_events::publish(self.state,&self.task_id,self.conv,"model.interrupted",status,self.details(None,None,json!({"validation":"not_completed"})));
        }
    }
}

pub async fn bounded<T>(limit:Duration,operation:impl std::future::Future<Output=Result<T,String>>)->Result<T,String> {
    tokio::time::timeout(limit,operation).await.unwrap_or_else(|_|Err("[MODEL_TIMEOUT] Przekroczono limit oczekiwania na odpowiedź AI. Wynik po stronie dostawcy może być nieznany; nie ponowiono poleceń lokalnych.".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback_excludes_auth_refusal_local_and_cancellation() {
        for error in ["HTTP 503: server","OpenAI HTTP 429.","[MODEL_TIMEOUT] x","[INVALID_AGENT_RESPONSE] invalid_json","[INVALID_PROVIDER_JSON] x"] {assert!(classify(error).allows_fallback(),"{error}");}
        for error in ["HTTP 401: token","OpenAI HTTP 400.","[MODEL_REFUSAL] x","Anulowano oczekiwanie","[TOOL_SYNTAX] x","Folder nie istnieje","SQLite: error"] {assert!(!classify(error).allows_fallback(),"{error}");}
    }
    #[tokio::test]
    async fn deadline_and_dropped_attempt_finalize_usage() {
        let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("test.sqlite3")).unwrap();
        let cancel=Arc::new(AtomicBool::new(false));
        let result=bounded(Duration::from_millis(15),async {
            let _guard=Attempt::start(&state,None,AttemptSpec{provider:"openai",action:"chat",model:Some("fixture"),request_id:"dropped".into(),purpose:"test"},cancel.clone())?;
            std::future::pending::<Result<(),String>>().await
        }).await;
        assert!(result.unwrap_err().contains("MODEL_TIMEOUT"));
        assert_eq!(state.with_db(|db|db.query_row("SELECT status FROM api_usage WHERE request_id='dropped'",[],|r|r.get::<_,String>(0))).unwrap(),"unknown");
        let attempt=Attempt::start(&state,None,AttemptSpec{provider:"openai",action:"chat",model:None,request_id:"cancelled".into(),purpose:"test"},cancel.clone()).unwrap();
        cancel.store(true,Ordering::SeqCst);drop(attempt);
        assert_eq!(state.with_db(|db|db.query_row("SELECT status FROM api_usage WHERE request_id='cancelled'",[],|r|r.get::<_,String>(0))).unwrap(),"cancelled");
    }
}
