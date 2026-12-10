//! Local-only deterministic HTTP responses for regression tests.
use serde_json::Value;
use std::{sync::{Arc, Mutex}, time::Duration};
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader}, net::TcpListener};

pub struct Reply {pub status:u16,pub body:String,pub delay:Duration,pub extra_length:usize}
impl Reply {
    pub fn json(value:Value)->Self {Self{status:200,body:value.to_string(),delay:Duration::ZERO,extra_length:0}}
}
pub struct Fixture {
    pub base:String,
    pub requests:Arc<Mutex<Vec<Value>>>,
    task:tokio::task::JoinHandle<()>,
}
impl Fixture {
    pub async fn start(replies:Vec<Reply>)->Self {
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base=format!("http://{}",listener.local_addr().unwrap());
        let requests=Arc::new(Mutex::new(Vec::new()));let seen=requests.clone();
        let task=tokio::spawn(async move {
            for reply in replies {
                let (socket,_)=tokio::time::timeout(Duration::from_secs(3),listener.accept()).await.unwrap().unwrap();
                let mut socket=BufReader::new(socket);let mut line=String::new();
                socket.read_line(&mut line).await.unwrap();let mut size=0;
                loop {
                    line.clear();socket.read_line(&mut line).await.unwrap();
                    if line=="\r\n" || line.is_empty() {break;}
                    if let Some((key,value))=line.split_once(':') {if key.eq_ignore_ascii_case("content-length") {size=value.trim().parse().unwrap();}}
                }
                assert!(size<8*1024*1024);
                let mut body=vec![0;size];socket.read_exact(&mut body).await.unwrap();
                seen.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
                tokio::time::sleep(reply.delay).await;
                let header=format!("HTTP/1.1 {} Fixture\r\nContent-Type: application/json\r\nX-Request-ID: upstream-fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",reply.status,reply.body.len()+reply.extra_length);
                let _=socket.get_mut().write_all(header.as_bytes()).await;
                let _=socket.get_mut().write_all(reply.body.as_bytes()).await;
            }
        });
        Self{base,requests,task}
    }
    pub async fn finish(self) {tokio::time::timeout(Duration::from_secs(4),self.task).await.unwrap().unwrap();}
}

/// Atrapa odpowiadająca według treści żądania (np. modelu) — dla zapytań wysyłanych równolegle.
/// Przyjmuje połączenia aż do `finish`/drop; `handler` dostaje treść żądania i zwraca odpowiedź.
pub struct Router { pub base:String, pub requests:Arc<Mutex<Vec<Value>>>, task:tokio::task::JoinHandle<()> }
impl Router {
    pub async fn start(handler:impl FnMut(&Value)->Reply+Send+'static)->Self {
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base=format!("http://{}",listener.local_addr().unwrap());
        let requests=Arc::new(Mutex::new(Vec::new()));let seen=requests.clone();
        let handler=Arc::new(Mutex::new(handler));
        let task=tokio::spawn(async move {
            loop {
                let Ok((socket,_))=listener.accept().await else {break};
                let (seen,handler)=(seen.clone(),handler.clone());
                tokio::spawn(async move {
                    let mut socket=BufReader::new(socket);let mut line=String::new();
                    if socket.read_line(&mut line).await.is_err() {return;}
                    let mut size=0;
                    loop {
                        line.clear();if socket.read_line(&mut line).await.is_err() {return;}
                        if line=="\r\n" || line.is_empty() {break;}
                        if let Some((key,value))=line.split_once(':') {if key.eq_ignore_ascii_case("content-length") {size=value.trim().parse().unwrap();}}
                    }
                    let mut body=vec![0;size];if socket.read_exact(&mut body).await.is_err() {return;}
                    let request:Value=serde_json::from_slice(&body).unwrap_or(Value::Null);
                    seen.lock().unwrap().push(request.clone());
                    let reply=(handler.lock().unwrap())(&request);
                    tokio::time::sleep(reply.delay).await;
                    let header=format!("HTTP/1.1 {} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",reply.status,reply.body.len());
                    let _=socket.get_mut().write_all(header.as_bytes()).await;
                    let _=socket.get_mut().write_all(reply.body.as_bytes()).await;
                });
            }
        });
        Self{base,requests,task}
    }
}
impl Drop for Router { fn drop(&mut self) { self.task.abort(); } }
