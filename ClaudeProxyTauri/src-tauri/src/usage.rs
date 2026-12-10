//! Durable API usage metadata. Missing values remain NULL, never estimated zeros.

use crate::store::{now, redact, AppState};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

pub fn install_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS api_usage (
          request_id TEXT PRIMARY KEY,
          conversation_id TEXT,
          purpose TEXT NOT NULL,
          started_at TEXT NOT NULL,
          finished_at TEXT,
          status TEXT NOT NULL,
          model TEXT,
          input_tokens INTEGER CHECK(input_tokens IS NULL OR input_tokens>=0),
          output_tokens INTEGER CHECK(output_tokens IS NULL OR output_tokens>=0),
          cache_read_tokens INTEGER CHECK(cache_read_tokens IS NULL OR cache_read_tokens>=0),
          cache_creation_tokens INTEGER CHECK(cache_creation_tokens IS NULL OR cache_creation_tokens>=0),
          total_tokens INTEGER CHECK(total_tokens IS NULL OR total_tokens>=0),
          cost_usd REAL CHECK(cost_usd IS NULL OR cost_usd>=0)
        );
        CREATE INDEX IF NOT EXISTS api_usage_conversation ON api_usage(conversation_id,started_at);
        CREATE INDEX IF NOT EXISTS api_usage_started ON api_usage(started_at);",
    )?;
    // No foreign key: usage totals survive conversation deletion. No recovery here:
    // schema installation can also occur in the token-configuration CLI process.
    db.execute(
        "INSERT OR IGNORE INTO settings(key,value) VALUES('usage_tracking_started_at',?1)",
        [now()],
    )?;
    Ok(())
}

/// Register the request before sending HTTP. Repeated registration is harmless.
pub fn start(
    state: &AppState,
    request_id: &str,
    conversation_id: Option<&str>,
    purpose: &str,
) -> Result<(), String> {
    if request_id.is_empty() || request_id.len() > 200 {
        return Err("Nieprawidłowy identyfikator pomiaru API".into());
    }
    let purpose = redact(&purpose.chars().take(160).collect::<String>());
    let changed = state.with_db(|db| {
        db.execute(
            "INSERT OR IGNORE INTO api_usage(request_id,conversation_id,purpose,started_at,status)
             VALUES(?1,?2,?3,?4,'running')",
            params![request_id, conversation_id, purpose, now()],
        )
    })?;
    if changed > 0 {
        state.emit("usage_changed", json!({"conversation_id":conversation_id}));
    }
    Ok(())
}

// A single bounded API response cannot plausibly contain more than one billion
// tokens. Reject absurd metadata instead of accepting a numeric overflow.
fn token_count(value: Option<&Value>) -> Option<i64> {
    value?.as_u64().filter(|n| *n <= 1_000_000_000).map(|n| n as i64)
}

fn reported_cost(value: Option<&Value>) -> Option<f64> {
    value?.as_f64().filter(|v| v.is_finite() && *v >= 0.0 && *v <= 1_000_000.0)
}

#[derive(Debug, Default)]
struct Metered {
    input: Option<i64>,
    output: Option<i64>,
    cache_read: Option<i64>,
    cache_creation: Option<i64>,
    total: Option<i64>,
    cost: Option<f64>,
    cost_source: Option<String>,
    cost_basis: Option<String>,
    service_tier: Option<String>,
    model: Option<String>,
}

impl Metered {
    fn from_response(response: Option<&Value>) -> Self {
        let Some(response) = response else { return Self::default() };
        let usage = response.get("usage").filter(|v| v.is_object());
        let field = |key: &str| usage.and_then(|u| u.get(key));
        let estimated=response["cost_source"]=="estimated_openai";
        let basis=response.get("cost_basis").filter(|v|v.is_object()&&v.to_string().len()<=16384).map(Value::to_string);
        let cost=if estimated && basis.is_none(){None}else{reported_cost(response.get("cost_usd"))};
        Self {
            input: token_count(field("input_tokens")),
            output: token_count(field("output_tokens")),
            cache_read: token_count(field("cache_read_tokens")),
            cache_creation: token_count(field("cache_creation_tokens")),
            // Use the server's total literally: caches may already be included.
            // Even complete input/output metadata is not a substitute for total.
            total: token_count(field("total_tokens")),
            cost,
            cost_source:cost.map(|_|if estimated{"estimated_openai".into()}else{"reported".into()}),
            cost_basis:if estimated{basis}else{None},
            service_tier:response["service_tier"].as_str().filter(|s|s.len()<=80).map(str::to_string),
            model: response.get("model").and_then(Value::as_str)
                .map(|s| redact(&s.chars().take(160).collect::<String>())),
        }
    }
}

/// Finalize once. Neither retries nor repeated callbacks add a second charge.
/// Errors/cancellations without usage are recorded with NULL numeric values.
pub fn finish(
    state: &AppState,
    request_id: &str,
    status: &str,
    response: Option<&Value>,
) -> Result<(), String> {
    if !["success", "error", "cancelled", "unknown", "timeout"].contains(&status) {
        return Err("Nieprawidłowy status pomiaru API".into());
    }
    let metered = Metered::from_response(response);
    let (changed, conversation_id) = state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        // Missing registration is an error, not an untracked successful request.
        let conversation_id = tx.query_row(
            "SELECT conversation_id FROM api_usage WHERE request_id=?1",
            [request_id], |r| r.get::<_, Option<String>>(0),
        )?;
        let changed = tx.execute(
            "UPDATE api_usage SET finished_at=?2,status=?3,model=?4,input_tokens=?5,
             output_tokens=?6,cache_read_tokens=?7,cache_creation_tokens=?8,
             total_tokens=?9,cost_usd=?10,cost_source=?11,cost_basis=?12,service_tier=?13 WHERE request_id=?1 AND finished_at IS NULL",
            params![request_id, now(), status, metered.model, metered.input,
                metered.output, metered.cache_read, metered.cache_creation,
                metered.total, metered.cost,metered.cost_source,metered.cost_basis,metered.service_tier],
        )?;
        tx.commit()?;
        Ok((changed, conversation_id))
    })?;
    if changed > 0 {
        state.emit("usage_changed", json!({"conversation_id":conversation_id}));
    }
    Ok(())
}

/// Call only during genuine application startup, after excluding another GUI
/// instance. The result is unknown because the server may have processed it.
pub fn recover(state: &AppState) -> Result<usize, String> {
    state.with_db(|db| db.execute(
        "UPDATE api_usage SET status='unknown',finished_at=?1
         WHERE status='running' AND finished_at IS NULL", [now()],
    ))
}

pub fn summary(state: &AppState, conversation_id: Option<&str>) -> Result<Value, String> {
    state.with_read(|db| {
        let tracking_started = db.query_row(
            "SELECT value FROM settings WHERE key='usage_tracking_started_at'", [],
            |r| r.get::<_, String>(0),
        )?;
        db.query_row(
            "SELECT COUNT(*),
             COUNT(CASE WHEN input_tokens IS NOT NULL AND output_tokens IS NOT NULL
                        AND total_tokens IS NOT NULL THEN 1 END),
             COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0),
             COALESCE(SUM(cache_read_tokens),0), COALESCE(SUM(cache_creation_tokens),0),
             COALESCE(SUM(total_tokens),0), COALESCE(SUM(cost_usd),0.0),
             COUNT(CASE WHEN cost_usd IS NOT NULL AND coalesce(cost_source,'reported')='reported' THEN 1 END), COUNT(input_tokens), COUNT(output_tokens),
             COUNT(cache_read_tokens), COUNT(cache_creation_tokens), COUNT(total_tokens),
             COUNT(CASE WHEN status='running' THEN 1 END),
             COUNT(CASE WHEN cost_source='estimated_openai' AND cost_usd IS NOT NULL THEN 1 END),
             coalesce(sum(CASE WHEN cost_source='estimated_openai' THEN cost_usd ELSE 0 END),0.0),
             coalesce(sum(CASE WHEN coalesce(cost_source,'reported')='reported' THEN cost_usd ELSE 0 END),0.0)
             FROM api_usage WHERE (?1 IS NULL OR conversation_id=?1)",
            [conversation_id], |r| {
                let requests: i64 = r.get(0)?;
                let reported: i64 = r.get(1)?;
                Ok(json!({
                    "requests": requests,
                    "reported_requests": reported,
                    "unknown_requests": requests-reported,
                    "input_tokens": r.get::<_,i64>(2)?,
                    "output_tokens": r.get::<_,i64>(3)?,
                    "cache_read_tokens": r.get::<_,i64>(4)?,
                    "cache_creation_tokens": r.get::<_,i64>(5)?,
                    "total_tokens": r.get::<_,i64>(6)?,
                    "cost_usd": r.get::<_,f64>(7)?,
                    "reported_cost_requests": r.get::<_,i64>(8)?,
                    "input_reported_requests": r.get::<_,i64>(9)?,
                    "output_reported_requests": r.get::<_,i64>(10)?,
                    "cache_read_reported_requests": r.get::<_,i64>(11)?,
                    "cache_creation_reported_requests": r.get::<_,i64>(12)?,
                    "total_reported_requests": r.get::<_,i64>(13)?,
                    "running_requests": r.get::<_,i64>(14)?,
                    "estimated_cost_requests":r.get::<_,i64>(15)?,
                    "estimated_cost_usd":r.get::<_,f64>(16)?,
                    "reported_cost_usd":r.get::<_,f64>(17)?,
                    "tracking_started_at": tracking_started,
                    "source": "provider_usage_and_local_cost_estimates"
                }))
            },
        )
    })
}

pub fn dashboard(state:&AppState,days:i64)->Result<Value,String> {
    let days=days.clamp(1,90);
    let today=chrono::Utc::now().with_timezone(&chrono_tz::Europe::Warsaw).date_naive();
    let first=today-chrono::Days::new((days-1) as u64);
    state.with_read(|db| {
        let mut stmt=db.prepare("WITH records AS (
          SELECT *, coalesce(provider,CASE WHEN purpose GLOB 'openrouter_*' THEN 'openrouter' WHEN purpose GLOB 'openai_*' THEN 'openai' WHEN purpose GLOB 'claude_code_*' THEN 'claude_code' WHEN purpose GLOB 'codex_*' THEN 'codex' ELSE 'claude' END) AS usage_provider,
          date(started_at,'localtime') AS day FROM api_usage WHERE started_at>=?1
        ) SELECT day,usage_provider,coalesce(model,''),count(*),sum(status='success'),sum(status='error'),
          coalesce(sum(input_tokens),0),coalesce(sum(output_tokens),0),coalesce(sum(total_tokens),0),
          coalesce(sum(cache_read_tokens),0),coalesce(sum(cache_creation_tokens),0),
          coalesce(sum(cost_usd),0.0),count(CASE WHEN cost_usd IS NOT NULL AND coalesce(cost_source,'reported')='reported' THEN 1 END),count(total_tokens),count(input_tokens),count(output_tokens),
          count(cache_read_tokens),count(cache_creation_tokens),count(CASE WHEN cost_source='estimated_openai' AND cost_usd IS NOT NULL THEN 1 END),
          coalesce(sum(CASE WHEN cost_source='estimated_openai' THEN cost_usd ELSE 0 END),0.0)
          FROM records WHERE day>=?2 AND day<=?3 GROUP BY day,usage_provider,model ORDER BY day,usage_provider,model")?;
        let cutoff=format!("{}T00:00:00Z",first-chrono::Days::new(1));
        let rows=stmt.query_map(params![cutoff,first.to_string(),today.to_string()],|r| Ok(json!({
            "day":r.get::<_,String>(0)?,"provider":r.get::<_,String>(1)?,"model":r.get::<_,String>(2)?,
            "requests":r.get::<_,i64>(3)?,"success":r.get::<_,i64>(4)?,"errors":r.get::<_,i64>(5)?,
            "input":r.get::<_,i64>(6)?,"output":r.get::<_,i64>(7)?,"tokens":r.get::<_,i64>(8)?,
            "cacheRead":r.get::<_,i64>(9)?,"cacheWrite":r.get::<_,i64>(10)?,"cost":r.get::<_,f64>(11)?,
            "costReported":r.get::<_,i64>(12)?,"tokenReported":r.get::<_,i64>(13)?,"inputReported":r.get::<_,i64>(14)?,
            "outputReported":r.get::<_,i64>(15)?,"cacheReadReported":r.get::<_,i64>(16)?,"cacheWriteReported":r.get::<_,i64>(17)?,
            "costEstimated":r.get::<_,i64>(18)?,"estimatedCost":r.get::<_,f64>(19)?
        })))?;
        Ok(json!({"first":first.to_string(),"days":days,"rows":rows.collect::<rusqlite::Result<Vec<_>>>()?}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::id;
    use std::path::PathBuf;

    fn state() -> (AppState, PathBuf) {
        let path = std::env::temp_dir().join(format!("claude-usage-{}.sqlite3", id()));
        let state = AppState::open(&path).unwrap();
        state.with_db(install_schema).unwrap();
        (state, path)
    }

    #[test]
    fn missing_partial_and_zero_are_distinct() {
        let (state, path) = state();
        start(&state,"missing",Some("a"),"ask").unwrap();
        finish(&state,"missing","error",None).unwrap();
        start(&state,"partial",Some("a"),"ask").unwrap();
        finish(&state,"partial","success",Some(&json!({"usage":{"input_tokens":12,"output_tokens":3}}))).unwrap();
        start(&state,"zero",Some("a"),"ask").unwrap();
        finish(&state,"zero","success",Some(&json!({"usage":{"input_tokens":0,"output_tokens":0,"total_tokens":0},"cost_usd":0}))).unwrap();
        let s=summary(&state,Some("a")).unwrap();
        assert_eq!(s["requests"],3);assert_eq!(s["reported_requests"],1);
        assert_eq!(s["unknown_requests"],2);assert_eq!(s["total_tokens"],0);
        assert_eq!(s["input_tokens"],12);assert_eq!(s["output_tokens"],3);
        assert_eq!(s["total_reported_requests"],1);assert_eq!(s["reported_cost_requests"],1);
        let stored=state.with_db(|db|db.query_row("SELECT total_tokens FROM api_usage WHERE request_id='partial'",[],|r|r.get::<_,Option<i64>>(0))).unwrap();
        assert_eq!(stored,None);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn cache_is_not_double_counted_and_finish_is_idempotent() {
        let (state,path)=state();
        let response=json!({"model":"reported-model","usage":{"input_tokens":20,"output_tokens":10,"cache_read_tokens":150,"cache_creation_tokens":7,"total_tokens":30},"cost_usd":0.004});
        start(&state,"one",Some("a"),"role:analyst").unwrap();
        start(&state,"one",Some("a"),"role:analyst").unwrap();
        finish(&state,"one","success",Some(&response)).unwrap();
        finish(&state,"one","error",None).unwrap();
        let s=summary(&state,None).unwrap();
        assert_eq!(s["requests"],1);assert_eq!(s["total_tokens"],30);
        assert_eq!(s["cache_read_tokens"],150);assert_eq!(s["cache_creation_tokens"],7);
        assert_eq!(s["cost_usd"],0.004);assert_eq!(s["reported_requests"],1);
        drop(state);let state=AppState::open(&path).unwrap();
        assert_eq!(summary(&state,Some("a")).unwrap()["total_tokens"],30);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn conversation_global_recovery_and_invalid_metadata() {
        let (state,path)=state();
        start(&state,"one",Some("a"),"ask").unwrap();
        finish(&state,"one","success",Some(&json!({"usage":{"input_tokens":10,"output_tokens":5,"total_tokens":15},"cost_usd":0.1}))).unwrap();
        start(&state,"two",Some("b"),"ask").unwrap();
        finish(&state,"two","success",Some(&json!({"usage":{"input_tokens":-1,"output_tokens":"bad","total_tokens":1e100},"cost_usd":-2}))).unwrap();
        start(&state,"running",None,"test").unwrap();
        assert_eq!(recover(&state).unwrap(),1);
        let a=summary(&state,Some("a")).unwrap();let all=summary(&state,None).unwrap();
        assert_eq!(a["requests"],1);assert_eq!(a["total_tokens"],15);
        assert_eq!(all["requests"],3);assert_eq!(all["total_tokens"],15);
        assert_eq!(all["reported_requests"],1);assert_eq!(all["unknown_requests"],2);
        assert_eq!(all["reported_cost_requests"],1);assert_eq!(all["running_requests"],0);
        assert_eq!(all["input_reported_requests"],1);
        assert!(finish(&state,"unregistered","error",None).is_err());
        drop(state);std::fs::remove_file(path).unwrap();
    }
}
