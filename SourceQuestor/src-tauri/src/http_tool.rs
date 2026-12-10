//! Narzędzie `http_request`: zapytania HTTP/HTTPS od agenta (zamiast `curl` w powłoce) jako operacja diagnostyczna.
//!
//! Polityka (22.11.2026): GET i HEAD bez poświadczeń wykonują się automatycznie (np. „czy Zabbix odpowiada i pokazuje stronę logowania”); POST, PUT,
//! PATCH i DELETE, nagłówki z poświadczeniami (Authorization, Cookie, klucze API), wyłączona weryfikacja certyfikatu i adresy metadanych chmury
//! czekają na człowieka. Przekierowania (do 5) nie mogą prowadzić na adresy metadanych. Nazwy hostów są rozwiązywane przez `SafeResolver`: nazwa wskazująca na metadane/link-local jest odrzucana
//! (24.11.2026; `blocked_target`), także w przekierowaniach i przy DNS rebindingu. Nie dotyczy ruchu przez proxy systemowe (tam rozwiązuje nazwę proxy). Wynik ma status, wybrane nagłówki (ciasteczka tylko z nazwy),
//! czas i treść do 24 KB; błąd sieci (DNS, połączenie, TLS, czas) to wynik `unreachable`, a nie błąd narzędzia, bo to zwykle właśnie ustalenie.

use serde_json::{json, Value};
use std::{sync::{atomic::AtomicBool, Arc}, time::{Duration, Instant}};

pub const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_HEADERS: usize = 20;
const READ_LIMIT: usize = 256 * 1024;
const TEXT_LIMIT: usize = 24_000;
const CREDENTIAL_HEADERS: [&str; 7] = ["authorization", "proxy-authorization", "cookie", "x-api-key", "x-auth-token", "x-access-token", "private-token"];
const FORBIDDEN_HEADERS: [&str; 6] = ["host", "content-length", "transfer-encoding", "connection", "upgrade", "te"];

#[derive(Clone, Debug, PartialEq)]
pub struct HttpSpec { pub method: String, pub url: String, pub headers: Vec<String>, pub body: String, pub timeout_seconds: u32, pub follow_redirects: bool, pub insecure_tls: bool }

fn header_pair(line: &str) -> Result<(&str, &str), String> {
    let (name, value) = line.split_once(':').ok_or("Nagłówek ma postać „Nazwa: wartość”.")?;
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) { return Err(format!("Niepoprawna nazwa nagłówka „{name}”.")); }
    if value.len() > 2000 || value.chars().any(char::is_control) { return Err("Wartość nagłówka ma najwyżej 2000 znaków i bez znaków sterujących.".into()); }
    if FORBIDDEN_HEADERS.contains(&name.to_ascii_lowercase().as_str()) { return Err(format!("Nagłówek „{name}” ustawia klient HTTP, nie model.")); }
    Ok((name, value))
}

fn parse_url(raw: &str) -> Result<reqwest::Url, String> {
    if raw.len() > 2000 { return Err("Adres jest zbyt długi (maks. 2000 znaków).".into()); }
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "Podaj pełny adres http:// albo https://.".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() { return Err("Dozwolone są tylko adresy http:// i https://.".into()); }
    if !url.username().is_empty() || url.password().is_some() { return Err("Adres bez danych logowania (user:hasło@). Poświadczenia przekaż nagłówkiem.".into()); }
    Ok(url)
}

pub fn validate(spec: &HttpSpec) -> Result<(), String> {
    if !["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"].contains(&spec.method.as_str()) { return Err("Metoda: GET, HEAD, POST, PUT, PATCH albo DELETE (wielkimi literami).".into()); }
    parse_url(&spec.url)?;
    if spec.headers.len() > MAX_HEADERS { return Err(format!("Najwyżej {MAX_HEADERS} nagłówków.")); }
    for line in &spec.headers { header_pair(line)?; }
    if spec.body.len() > MAX_BODY_BYTES { return Err("Treść zapytania ma najwyżej 64 KB.".into()); }
    if matches!(spec.method.as_str(), "GET" | "HEAD") && !spec.body.is_empty() { return Err("GET i HEAD nie mają treści zapytania.".into()); }
    if !(1..=60).contains(&spec.timeout_seconds) { return Err("Limit czasu: 1–60 sekund.".into()); }
    Ok(())
}

/// Adres IP metadanych chmury albo link-local (dane uwierzytelniające instancji), także jako IPv4 zapisany w IPv6 (`::ffff:169.254.169.254`).
fn is_blocked_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => ip.octets()[0] == 169 && ip.octets()[1] == 254,
        std::net::IpAddr::V6(ip) => ip.to_ipv4_mapped().is_some_and(|mapped| is_blocked_ip(mapped.into()))
            || ip.segments()[0] & 0xffc0 == 0xfe80 || ip == std::net::Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254),
    }
}

/// Adres metadanych chmury albo link-local: nie wolno do niego odpytywać bez człowieka ani przez przekierowanie.
fn is_metadata(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => is_blocked_ip(ip),
        Err(_) => host == "metadata.google.internal" || host == "metadata" || host.ends_with(".metadata.google.internal"),
    }
}

/// Nazwa hosta, która po rozwiązaniu DNS wskazuje na adres metadanych/link-local, jest odrzucana (ochrona przed obejściem filtra adresem w postaci nazwy
/// i przed DNS rebindingiem: sprawdzane są dokładnie te adresy, z którymi klient się łączy, także przy każdym przekierowaniu). Gdy którykolwiek adres jest
/// zablokowany, odrzucana jest cała nazwa. Człowiek może zatwierdzić taki cel podając wprost adres IP (ścieżka `needs_approval`).
fn check_resolved(host: &str, addrs: Vec<std::net::SocketAddr>) -> Result<Vec<std::net::SocketAddr>, String> {
    match addrs.iter().find(|addr| is_blocked_ip(addr.ip())) {
        Some(bad) => Err(format!("blocked_target: nazwa {host} wskazuje na adres metadanych chmury lub link-local ({}); takie zapytanie wymaga zgody człowieka na adres IP", bad.ip())),
        None => Ok(addrs),
    }
}

struct SafeResolver;
impl reqwest::dns::Resolve for SafeResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let addrs = check_resolved(&host, addrs)?;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Powód, dla którego zapytanie wymaga człowieka (`None` = można wykonać automatycznie). Zakłada, że `validate` przeszło.
pub fn needs_approval(spec: &HttpSpec) -> Option<&'static str> {
    if !matches!(spec.method.as_str(), "GET" | "HEAD") { return Some("zapytanie zmieniające dane (POST, PUT, PATCH, DELETE) wymaga zgody człowieka"); }
    if spec.insecure_tls { return Some("wyłączona weryfikacja certyfikatu TLS wymaga zgody człowieka"); }
    if parse_url(&spec.url).map(|url| is_metadata(&url)).unwrap_or(true) { return Some("adres metadanych chmury lub link-local wymaga zgody człowieka"); }
    // Nagłówek z odwołaniem do sejfu ({{secret:nazwa}}) nie jest „gołym” poświadczeniem: wartość podstawia aplikacja tylko dla domeny przypisanej w sejfie
    // (sprawdzane przy wykonaniu), więc takie zapytanie GET/HEAD może iść bez zgody. Poświadczenia wpisane wprost nadal wymagają człowieka.
    if spec.headers.iter().filter(|line| !line.contains("{{secret:")).filter_map(|line| header_pair(line).ok()).any(|(name, _)| CREDENTIAL_HEADERS.contains(&name.to_ascii_lowercase().as_str())) {
        return Some("zapytanie z poświadczeniami (Authorization, Cookie, klucz API) wymaga zgody człowieka");
    }
    None
}

/// Podstawia odwołania do sejfu w nagłówkach i treści (nie w adresie) wartościami, o ile domena zapytania jest przypisana do poświadczenia.
/// Zwraca zapytanie do wysłania i informację, czy użyto sejfu (wtedy przekierowania poza domenę nie są śledzone, żeby sekret nie wyszedł na obcy host).
pub fn prepare(state: &crate::store::AppState, spec: &HttpSpec) -> Result<(HttpSpec, bool), String> {
    if spec.url.contains("{{secret:") { return Err("Odwołań do sejfu nie wolno wstawiać w adresie (trafiłyby do logów serwera). Użyj nagłówka albo treści.".into()); }
    let origin = parse_url(&spec.url)?.origin().ascii_serialization();
    let mut resolved = spec.clone();
    let mut used = false;
    for line in resolved.headers.iter_mut() {
        if line.contains("{{secret:") { *line = crate::vault::resolve(state, line, &origin)?.text; used = true; }
    }
    if resolved.body.contains("{{secret:") { resolved.body = crate::vault::resolve(state, &resolved.body, &origin)?.text; used = true; }
    Ok((resolved, used))
}

fn failure_kind(error: &reqwest::Error) -> &'static str {
    let text = format!("{error:?}").to_lowercase();
    if text.contains("blocked_target") { "blocked_target" }
    else if error.is_timeout() { "timeout" }
    else if text.contains("dns") || text.contains("resolve") || text.contains("name or service") || text.contains("lookup") { "dns" }
    else if text.contains("certificate") || text.contains("tls") || text.contains("handshake") || text.contains("invalid peer") { "tls" }
    else if error.is_connect() { "connect" }
    else if error.is_redirect() { "redirect" }
    else { "other" }
}

/// `same_origin_only`: przekierowanie na inną domenę nie jest śledzone (zwracana jest odpowiedź 3xx), gdy w zapytaniu użyto sekretów z sejfu.
pub async fn run(spec: HttpSpec, cancel: Arc<AtomicBool>, same_origin_only: bool) -> Result<Value, String> {
    validate(&spec)?;
    let url = parse_url(&spec.url)?;
    let started = Instant::now();
    let initial_origin = url.origin().ascii_serialization();
    let policy = if spec.follow_redirects {
        reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 { attempt.stop() }
            else if same_origin_only && attempt.url().origin().ascii_serialization() != initial_origin { attempt.stop() }
            else if is_metadata(attempt.url()) { attempt.error("przekierowanie na adres metadanych chmury") }
            else { attempt.follow() }
        })
    } else { reqwest::redirect::Policy::none() };
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(u64::from(spec.timeout_seconds))).redirect(policy)
        .danger_accept_invalid_certs(spec.insecure_tls).user_agent(concat!("Quaestor/", env!("CARGO_PKG_VERSION"), " (http_request)"));
    // Cel zatwierdzony przez człowieka jako metadane/link-local (adres IP lub nazwa) jest dozwolony; w pozostałych przypadkach nazwy filtruje SafeResolver.
    if !is_metadata(&url) { builder = builder.dns_resolver(Arc::new(SafeResolver)); }
    let client = builder.build().map_err(|e| e.to_string())?;
    let method = reqwest::Method::from_bytes(spec.method.as_bytes()).map_err(|_| "Niepoprawna metoda.".to_string())?;
    let mut request = client.request(method, url.clone());
    for line in &spec.headers {
        let (name, value) = header_pair(line)?;
        request = request.header(name, value);
    }
    if !spec.body.is_empty() { request = request.body(spec.body.clone()); }
    let work = async {
        let mut response = request.send().await?;
        let status = response.status();
        let final_url = response.url().to_string();
        let mut headers = serde_json::Map::new();
        let mut cookie_names = Vec::new();
        for (name, value) in response.headers() {
            let value = String::from_utf8_lossy(value.as_bytes()).chars().take(200).collect::<String>();
            if name.as_str().eq_ignore_ascii_case("set-cookie") { cookie_names.push(value.split('=').next().unwrap_or_default().to_string()); }
            else if headers.len() < 30 { headers.insert(name.as_str().to_string(), json!(value)); }
        }
        let content_type = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_lowercase();
        let mut body: Vec<u8> = Vec::new();
        let mut read_all = true;
        while let Some(chunk) = response.chunk().await? {
            body.extend_from_slice(&chunk);
            if body.len() >= READ_LIMIT { read_all = false; break; }
        }
        Ok::<_, reqwest::Error>((status, final_url, headers, cookie_names, content_type, body, read_all))
    };
    let outcome = tokio::select! {
        result = work => result,
        _ = crate::core::cancelled(cancel) => return Ok(json!({"outcome":"cancelled"})),
    };
    let elapsed_ms = started.elapsed().as_millis() as u64;
    match outcome {
        Err(error) => Ok(json!({"outcome":"unreachable","error_kind":failure_kind(&error),"message":error.to_string().chars().take(300).collect::<String>(),"url":spec.url,"elapsed_ms":elapsed_ms,"tls_verified":!spec.insecure_tls})),
        Ok((status, final_url, headers, cookie_names, content_type, body, read_all)) => {
            let textual = content_type.is_empty() || ["text/", "json", "xml", "html", "javascript", "yaml", "x-www-form-urlencoded"].iter().any(|kind| content_type.contains(kind))
                || std::str::from_utf8(&body).is_ok();
            let (text, truncated) = if textual && spec.method != "HEAD" {
                let full = String::from_utf8_lossy(&body).to_string();
                let cut = full.chars().count() > TEXT_LIMIT;
                (full.chars().take(TEXT_LIMIT).collect::<String>(), cut || !read_all)
            } else { (String::new(), !read_all) };
            Ok(json!({"outcome":if truncated {"truncated"} else {"complete"},"status":status.as_u16(),"reason":status.canonical_reason().unwrap_or(""),"ok":status.is_success(),
                "url":spec.url,"final_url":if final_url != spec.url { json!(final_url) } else { Value::Null },"elapsed_ms":elapsed_ms,"tls_verified":!spec.insecure_tls,
                "headers":headers,"set_cookie_names":cookie_names,"body_bytes":body.len(),"body_kind":if textual { "text" } else { "binary" },
                "body":if text.is_empty() && !textual { json!(format!("[treść binarna {} B, typ {}]", body.len(), content_type)) } else { json!(text) }}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn spec(method: &str, url: &str) -> HttpSpec { HttpSpec { method: method.into(), url: url.into(), headers: vec![], body: String::new(), timeout_seconds: 5, follow_redirects: true, insecure_tls: false } }

    /// Prosty serwer HTTP na lokalnym porcie: odpowiada według ścieżki; zwraca adres.
    fn serve() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0u8; 4096];
            let count = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..count]).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            let reply = match path.as_str() {
                "/login" => "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nSet-Cookie: session=SEKRET; HttpOnly\r\nContent-Length: 40\r\n\r\n<html><title>Zabbix</title>Zaloguj się</html".to_string() + ">",
                "/go" => "HTTP/1.1 302 Found\r\nLocation: /login\r\nContent-Length: 0\r\n\r\n".to_string(),
                "/to-metadata" => "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\n\r\n".to_string(),
                "/down" => "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\n\r\ndown".to_string(),
                "/echo" => { let body = request.lines().last().unwrap_or("").to_string(); format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body) }
                _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(),
            };
            let _ = stream.write_all(reply.as_bytes());
        });
        format!("http://{address}")
    }

    #[test]
    fn resolved_names_pointing_at_metadata_or_link_local_are_rejected() {
        let addr = |text: &str| std::net::SocketAddr::new(text.parse().unwrap(), 0);
        for bad in ["169.254.169.254", "169.254.0.1", "fe80::1", "febf::1", "fd00:ec2::254", "::ffff:169.254.169.254"] {
            assert!(is_blocked_ip(bad.parse().unwrap()), "{bad}");
            let error = check_resolved("evil.example", vec![addr("93.184.216.34"), addr(bad)]).unwrap_err();
            assert!(error.contains("blocked_target") && error.contains("evil.example"), "{error}");
        }
        for fine in ["10.1.2.3", "192.168.0.5", "172.16.0.9", "127.0.0.1", "93.184.216.34", "2606:2800:220:1::1", "fec0::1", "::1"] {
            assert!(!is_blocked_ip(fine.parse().unwrap()), "{fine}");
        }
        assert_eq!(check_resolved("zabbix.local", vec![addr("10.1.2.3")]).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_resolver_blocks_connections_by_name_but_plain_localhost_still_works() {
        let base = serve();
        let ok = run(spec("GET", &base.replace("127.0.0.1", "localhost")), Arc::new(AtomicBool::new(false)), false).await.unwrap();
        assert_ne!(ok["error_kind"], "blocked_target", "{ok}");
    }

    #[test]
    fn requests_are_validated() {
        assert!(validate(&spec("GET", "https://zabbix.example/index.php")).is_ok());
        for (method, url) in [("get", "https://x.example"), ("TRACE", "https://x.example"), ("GET", "ftp://x.example"), ("GET", "file:///etc/passwd"), ("GET", "javascript:alert(1)"),
            ("GET", "https://user:pass@x.example/"), ("GET", "nie adres"), ("GET", "")] { assert!(validate(&spec(method, url)).is_err(), "{method} {url}"); }
        let mut bad = spec("GET", "https://x.example");
        bad.body = "x".into(); assert!(validate(&bad).is_err(), "GET z treścią");
        let mut bad = spec("POST", "https://x.example"); bad.body = "x".repeat(MAX_BODY_BYTES + 1); assert!(validate(&bad).is_err());
        for header in ["Host: inny.example", "Content-Length: 5", "bez-dwukropka", "Zła Nazwa: x", "X-Test: a\nb"] {
            let mut bad = spec("GET", "https://x.example"); bad.headers = vec![header.into()]; assert!(validate(&bad).is_err(), "{header}");
        }
        let mut bad = spec("GET", "https://x.example"); bad.timeout_seconds = 0; assert!(validate(&bad).is_err());
        bad.timeout_seconds = 61; assert!(validate(&bad).is_err());
        let mut many = spec("GET", "https://x.example"); many.headers = (0..=MAX_HEADERS).map(|i| format!("X-{i}: v")).collect(); assert!(validate(&many).is_err());
    }

    #[test]
    fn only_plain_reads_run_without_a_human() {
        assert_eq!(needs_approval(&spec("GET", "https://zabbix.example/")), None);
        assert_eq!(needs_approval(&spec("HEAD", "http://192.168.1.10:8080/")), None, "sieć lokalna jest dozwolona");
        for method in ["POST", "PUT", "PATCH", "DELETE"] { assert!(needs_approval(&spec(method, "https://x.example/")).is_some(), "{method}"); }
        let mut insecure = spec("GET", "https://x.example/"); insecure.insecure_tls = true; assert!(needs_approval(&insecure).unwrap().contains("certyfikatu"));
        for url in ["http://169.254.169.254/latest/meta-data/", "http://metadata.google.internal/computeMetadata/v1/", "http://[fd00:ec2::254]/", "http://[fe80::1]/"] {
            assert!(needs_approval(&spec("GET", url)).unwrap().contains("metadanych"), "{url}");
        }
        for header in ["Authorization: Bearer abc", "cookie: a=b", "X-API-Key: k", "Private-Token: t"] {
            let mut with = spec("GET", "https://x.example/"); with.headers = vec![header.into()];
            assert!(needs_approval(&with).unwrap().contains("poświadczeniami"), "{header}");
        }
        let mut harmless = spec("GET", "https://x.example/"); harmless.headers = vec!["Accept: application/json".into(), "User-Agent: test".into()];
        assert_eq!(needs_approval(&harmless), None);
    }

    #[tokio::test]
    async fn real_requests_report_status_headers_redirects_and_unreachable_hosts() {
        let base = serve();
        let cancel = Arc::new(AtomicBool::new(false));
        // Strona logowania: status, treść, ciasteczka tylko z nazwy.
        let page = run(spec("GET", &format!("{base}/login")), cancel.clone(), false).await.unwrap();
        assert_eq!((page["outcome"].as_str(), page["status"].as_u64(), page["ok"].as_bool()), (Some("complete"), Some(200), Some(true)), "{page}");
        assert!(page["body"].as_str().unwrap().contains("Zaloguj się") && page["headers"]["content-type"].as_str().unwrap().contains("text/html"));
        assert_eq!(page["set_cookie_names"], json!(["session"]));
        assert!(!page.to_string().contains("SEKRET"), "wartość ciasteczka nie wychodzi: {page}");
        // Przekierowanie jest śledzone, a status 5xx to wynik, nie błąd narzędzia.
        let moved = run(spec("GET", &format!("{base}/go")), cancel.clone(), false).await.unwrap();
        assert_eq!(moved["status"], 200); assert!(moved["final_url"].as_str().unwrap().ends_with("/login"));
        let mut manual = spec("GET", &format!("{base}/go")); manual.follow_redirects = false;
        assert_eq!(run(manual, cancel.clone(), false).await.unwrap()["status"], 302);
        let down = run(spec("GET", &format!("{base}/down")), cancel.clone(), false).await.unwrap();
        assert_eq!((down["status"].as_u64(), down["ok"].as_bool(), down["body"].as_str()), (Some(503), Some(false), Some("down")));
        // POST z treścią.
        let mut post = spec("POST", &format!("{base}/echo")); post.body = r#"{"a":1}"#.into(); post.headers = vec!["Content-Type: application/json".into()];
        assert_eq!(run(post, cancel.clone(), false).await.unwrap()["body"], r#"{"a":1}"#);
        // HEAD bez treści.
        let head = run(spec("HEAD", &format!("{base}/login")), cancel.clone(), false).await.unwrap();
        assert_eq!(head["body"], "");
        // Przekierowanie na adres metadanych jest blokowane (wynik niedostępny, nie wizyta).
        let blocked = run(spec("GET", &format!("{base}/to-metadata")), cancel.clone(), false).await.unwrap();
        assert_eq!(blocked["outcome"], "unreachable", "{blocked}");
        // Brak serwera: wynik unreachable z rodzajem błędu.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let port = closed.local_addr().unwrap().port(); drop(closed);
        let none = run(spec("GET", &format!("http://127.0.0.1:{port}/")), cancel.clone(), false).await.unwrap();
        assert_eq!((none["outcome"].as_str(), none["error_kind"].as_str()), (Some("unreachable"), Some("connect")), "{none}");
        let dns = run(spec("GET", "http://host-ktorego-nie-ma.invalid/"), cancel.clone(), false).await.unwrap();
        assert_eq!(dns["outcome"], "unreachable", "{dns}");
        // Anulowanie.
        let stop = Arc::new(AtomicBool::new(true));
        assert_eq!(run(spec("GET", &format!("{base}/login")), stop, false).await.unwrap()["outcome"], "cancelled");
    }

    /// Serwer zapisujący nagłówek Authorization; `/echo-auth` odbija go w treści (jak API, które potrafi odesłać dane uwierzytelniające).
    fn serve_recording() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = seen.clone();
        std::thread::spawn(move || for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0u8; 4096];
            let count = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..count]).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            let auth = request.lines().find(|l| l.to_lowercase().starts_with("authorization:")).map(|l| l.split_once(':').unwrap().1.trim().to_string()).unwrap_or_default();
            record.lock().unwrap().push(auth.clone());
            let reply = if path == "/leave" { format!("HTTP/1.1 302 Found\r\nLocation: http://localhost:{}/echo-auth\r\nContent-Length: 0\r\n\r\n", address.port()) }
                else { format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\nauth={}", auth.len() + 5, auth) };
            let _ = stream.write_all(reply.as_bytes());
        });
        (format!("http://{address}"), seen)
    }

    #[tokio::test]
    async fn vault_references_are_substituted_only_for_the_assigned_origin_and_scrubbed_from_results() {
        let path = std::env::temp_dir().join(format!("cpt-http-vault-{}.sqlite3", crate::store::id()));
        let state = Arc::new(crate::store::AppState::open(&path).unwrap());
        let (base, seen) = serve_recording();
        crate::vault::save(&state, None, "api", "token", &base, "", "tok-abcdef-XYZ").unwrap();
        crate::vault::save(&state, None, "obca", "token", "https://obca.example", "", "obcy-token-123").unwrap();
        let operation = |headers: Vec<&str>, url: &str, follow: bool| json!({"kind":"http_request","method":"GET","url":url,"headers":headers,"body":"","timeout_seconds":5,"follow_redirects":follow,"insecure_tls":false}).to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        // Odwołanie w nagłówku GET nie wymaga zgody, wartość dociera do serwera, a w wyniku jest ukryta.
        let header = "Authorization: Bearer {{secret:api}}";
        let parsed: crate::diagnostics::Operation = serde_json::from_str(&operation(vec![header], &format!("{base}/echo-auth"), true)).unwrap();
        assert_eq!(needs_approval(&parsed.http_spec().unwrap()), None);
        let out = crate::diagnostics::run(state.clone(), operation(vec![header], &format!("{base}/echo-auth"), true), cancel.clone(), "c".into()).await.unwrap();
        assert!(seen.lock().unwrap().iter().any(|auth| auth == "Bearer tok-abcdef-XYZ"), "serwer dostał prawdziwy token: {:?}", seen.lock().unwrap());
        assert!(!out.stdout.contains("tok-abcdef-XYZ") && out.stdout.contains("[… z sejfu]"), "wynik bez sekretu: {}", out.stdout);
        // Gołe poświadczenie nadal wymaga człowieka; odwołanie do cudzej domeny, nieznane i w adresie są odrzucane.
        let literal: crate::diagnostics::Operation = serde_json::from_str(&operation(vec!["Authorization: Bearer cos-wprost"], &format!("{base}/x"), true)).unwrap();
        assert!(needs_approval(&literal.http_spec().unwrap()).is_some());
        for (headers, url, expected) in [(vec!["Authorization: Bearer {{secret:obca}}"], format!("{base}/x"), "przypisane do https://obca.example"), (vec!["Authorization: Bearer {{secret:nie-ma}}"], format!("{base}/x"), "Nie ma poświadczenia"),
            (vec![], format!("{base}/x?t={{{{secret:api}}}}"), "w adresie")] {
            let error = crate::diagnostics::run(state.clone(), operation(headers, &url, true), cancel.clone(), "c".into()).await.unwrap_err();
            assert!(error.contains(expected) && !error.contains("obcy-token-123") && !error.contains("tok-abcdef"), "{error}");
        }
        // Z sekretem przekierowanie na inną domenę nie jest śledzone (host localhost to inna domena niż 127.0.0.1): wynik to odpowiedź 3xx, token nie wychodzi.
        seen.lock().unwrap().clear();
        let out = crate::diagnostics::run(state.clone(), operation(vec![header], &format!("{base}/leave"), true), cancel, "c".into()).await.unwrap();
        let value: Value = serde_json::from_str(&out.stdout).unwrap();
        assert_eq!(value["status"], 302, "{value}");
        assert_eq!(seen.lock().unwrap().len(), 1, "drugiego żądania (na obcy host) nie było");
        drop(state); let _ = std::fs::remove_file(path);
    }
}

