//! Shared helpers for the integration tests: a tiny local HTTP/1.1 server and fixture loading.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sounder_content::{ContentConfig, ContentService, Endpoints};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Bytes of a minimal MPEG audio file (ID3v2 header followed by an MPEG-1 Layer III frame header).
pub const MP3_BYTES: &[u8] = b"ID3\x03\x00\x00\x00\x00\x00\x00\xff\xfb\x90\x64\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

/// Read a file from `tests/fixtures/`.
pub fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture {}: {e}", path.display()))
}

/// A canned response.
#[derive(Debug, Clone)]
pub struct Route {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    /// Send this `Content-Length` instead of the real body length (the body is still sent as is).
    pub declared_length: Option<u64>,
    /// `Location` header (redirects).
    pub location: Option<String>,
}

impl Route {
    pub fn new(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self { status, content_type: content_type.into(), body: body.into(), declared_length: None, location: None }
    }
    /// `302 Found` to `location` (absolute URL).
    pub fn redirect(location: &str) -> Self {
        Self { location: Some(location.into()), ..Self::new(302, "text/plain", "moved") }
    }
    pub fn ok(content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self::new(200, content_type, body)
    }
    pub fn json(body: impl Into<Vec<u8>>) -> Self {
        Self::ok("application/json", body)
    }
    pub fn status(status: u16) -> Self {
        Self::new(status, "text/plain", format!("status {status}"))
    }
    pub fn declared(mut self, len: u64) -> Self {
        self.declared_length = Some(len);
        self
    }
}

/// One received request.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// Path and query (`/apiv2/search/?query=x`).
    pub target: String,
    /// Header names are lowercase.
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }
    /// Decoded query parameters.
    pub fn query(&self) -> Vec<(String, String)> {
        let url = url::Url::parse(&format!("http://local{}", self.target)).expect("request target");
        url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
    }
}

/// Local HTTP server; routes match on the path (query ignored), or on `path?key=value` when the
/// request has that query parameter (checked first). Unknown paths answer 404.
pub struct Server {
    base: String,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    requests: Arc<Mutex<Vec<Request>>>,
    task: JoinHandle<()>,
}

impl Server {
    pub async fn start(routes: Vec<(&str, Route)>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let routes: Arc<Mutex<HashMap<String, Route>>> =
            Arc::new(Mutex::new(routes.into_iter().map(|(p, r)| (p.to_string(), r)).collect()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (r, q) = (routes.clone(), requests.clone());
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                let (r, q) = (r.clone(), q.clone());
                tokio::spawn(async move {
                    let _ = serve(stream, r, q).await;
                });
            }
        });
        Server { base: format!("http://{addr}"), routes, requests, task }
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Absolute URL of `path`.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// Add or replace a route.
    pub fn set(&self, path: &str, route: Route) {
        self.routes.lock().unwrap().insert(path.to_string(), route);
    }

    /// Requests received so far.
    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    /// Requests for `path`.
    pub fn hits(&self, path: &str) -> Vec<Request> {
        self.requests().into_iter().filter(|r| r.path() == path).collect()
    }

    /// Stop listening (later connections are refused).
    pub async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

async fn serve(mut stream: TcpStream, routes: Arc<Mutex<HashMap<String, Route>>>, requests: Arc<Mutex<Vec<Request>>>) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("/").to_string();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let req = Request { method: method.clone(), target, headers };
    let route = {
        let routes = routes.lock().unwrap();
        let by_query = req.query().into_iter().find_map(|(k, v)| routes.get(&format!("{}?{k}={v}", req.path())).cloned());
        by_query.or_else(|| routes.get(req.path()).cloned()).unwrap_or_else(|| Route::status(404))
    };
    requests.lock().unwrap().push(req);

    let reason = match route.status {
        200 => "OK",
        302 => "Found",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let len = route.declared_length.unwrap_or(route.body.len() as u64);
    let location = route.location.as_deref().map(|l| format!("Location: {l}\r\n")).unwrap_or_default();
    let header = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {len}\r\n{location}Connection: close\r\n\r\n",
        route.status, route.content_type
    );
    stream.write_all(header.as_bytes()).await?;
    if method != "HEAD" {
        stream.write_all(&route.body).await?;
    }
    stream.flush().await?;
    let _ = stream.shutdown().await;
    Ok(())
}

/// A URL on 127.0.0.1 nobody listens on.
pub async fn closed_url(path: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener);
    format!("http://{addr}{path}")
}

/// Endpoints that all point at unreachable local ports (no test ever touches the real services).
pub async fn offline_endpoints() -> Endpoints {
    Endpoints {
        valorant_agents: closed_url("/v1/agents").await,
        freesound_api: closed_url("/apiv2").await,
        ytdlp_latest_release: closed_url("/release").await,
        valorant_wiki_api: closed_url("/api.php").await,
        valorant_wiki_audio: closed_url("/valorant/").await,
    }
}

/// Temporary cache/tools/download directories.
pub struct Dirs {
    pub root: tempfile::TempDir,
}

impl Dirs {
    pub fn new() -> Self {
        Self { root: tempfile::tempdir().expect("tempdir") }
    }
    pub fn cache(&self) -> PathBuf {
        self.root.path().join("cache")
    }
    pub fn tools(&self) -> PathBuf {
        self.root.path().join("tools")
    }
    pub fn downloads(&self) -> PathBuf {
        let d = self.root.path().join("downloads");
        std::fs::create_dir_all(&d).expect("downloads dir");
        d
    }
}

/// A service rooted in `dirs` with the given remote feed and endpoints.
pub fn service(dirs: &Dirs, remote_feed_url: Option<String>, endpoints: Endpoints) -> ContentService {
    ContentService::new(ContentConfig {
        cache_dir: dirs.cache(),
        tools_dir: dirs.tools(),
        remote_feed_url,
        user_agent: "Sounder-tests/1.0".into(),
    })
    .expect("service")
    .with_endpoints(endpoints)
}

/// Files directly inside `dir`, sorted by name.
pub fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
}
