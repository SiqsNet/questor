//! Bounded provider diagnostics. Keep only error fields, never the request or raw body.
use crate::store::{redact, AppState};
use serde_json::{json, Value};

const MAX_BODY: usize = 64 * 1024;
const MAX_MESSAGE: usize = 4000;

pub async fn read(state: &AppState, mut response: reqwest::Response, credential: &str) -> Value {
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if bytes.len() + chunk.len() <= MAX_BODY => bytes.extend_from_slice(&chunk),
            Ok(Some(_)) => return json!({"body_status":"too_large","limit_bytes":MAX_BODY}),
            Ok(None) => break,
            Err(_) => return json!({"body_status":"interrupted"}),
        }
    }
    if bytes.is_empty() { return json!({"body_status":"empty"}); }
    let Ok(data) = serde_json::from_slice::<Value>(&bytes) else { return json!({"body_status":"non_json"}); };
    let mut result = json!({"body_status":"json"});
    let mut truncated = false;
    for (field, cap) in [("message", MAX_MESSAGE), ("type", 256), ("code", 256), ("param", 256)] {
        let value = &data["error"][field];
        if let Some(text) = value.as_str() {
            let text = if credential.is_empty() { text.to_string() } else { text.replace(credential, "[REDACTED]") };
            let text = redact(&text);
            truncated |= text.chars().count() > cap;
            result[field] = json!(text.chars().take(cap).collect::<String>());
        } else if field == "code" && value.is_number() {
            result[field] = value.clone();
        }
    }
    if truncated { result["truncated"] = json!(true); }
    crate::vault::scrub_json(state, &mut result);
    result
}

pub fn message(provider: &str, status: u16, error: &Value, request_id: Option<&str>, structured: bool) -> String {
    let detail = error["message"].as_str().filter(|s| !s.trim().is_empty());
    let lower = detail.unwrap_or_default().to_lowercase();
    let unsupported = status == 400 && structured && lower.contains("tool")
        && ["unsupported", "not support", "not allowed", "unavailable"].iter().any(|w| lower.contains(w));
    let marker = if unsupported { " [LIBRARY_TOOLS_UNSUPPORTED]" } else { "" };
    let mut text = format!("{provider} HTTP {status}.{marker}");
    match detail {
        Some(detail) => { text.push(' '); text.push_str(detail); }
        None => text.push_str(&format!(" Brak szczegółów błędu API ({}).", error["body_status"].as_str().unwrap_or("unavailable"))),
    }
    for field in ["type", "code", "param"] {
        if !error[field].is_null() {
            text.push_str(&format!(" [{field}: {}]", error[field].as_str().map(str::to_string).unwrap_or_else(|| error[field].to_string())));
        }
    }
    if error["truncated"] == true { text.push_str(" [Szczegóły skrócone do limitu diagnostyki.]"); }
    if let Some(id) = request_id { text.push_str(&format!(" [request_id: {id}]")); }
    text
}
