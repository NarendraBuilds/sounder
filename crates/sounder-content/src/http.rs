//! HTTP client construction and bounded request/download helpers.

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use url::Url;

use crate::files::{PartGuard, audio_extension, extension_for_mime, looks_like_text_document, sniff_audio, unique_path};
use crate::{ContentError, ProgressFn, Result};

/// Overall limit for one file download.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// HEAD probe timeout for unknown links.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Most redirects a [`build_restricted_client`] client follows.
const RESTRICTED_MAX_REDIRECTS: usize = 5;

/// Build the shared client: rustls with the ring provider, 10 s connect / 30 s read timeouts,
/// at most 10 redirects. An empty `user_agent` becomes `Sounder/<version>`.
pub(crate) fn build_client(user_agent: &str) -> Result<Client> {
    build(user_agent, reqwest::redirect::Policy::limited(10))
}

/// Like [`build_client`], but redirects are only followed to URLs starting with `prefix` (at most
/// [`RESTRICTED_MAX_REDIRECTS`]): for files whose URL was checked against an allowlist. Any other
/// redirect ends the request with the 3xx response.
pub(crate) fn build_restricted_client(user_agent: &str, prefix: &str) -> Result<Client> {
    let prefix = prefix.to_string();
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        let allowed = !prefix.is_empty() && attempt.url().as_str().starts_with(&prefix);
        if allowed && attempt.previous().len() <= RESTRICTED_MAX_REDIRECTS { attempt.follow() } else { attempt.stop() }
    });
    build(user_agent, policy)
}

fn build(user_agent: &str, redirects: reqwest::redirect::Policy) -> Result<Client> {
    // reqwest is built with `rustls-no-provider`: install ring as the process default first
    // (a no-op error if another crate already installed one). rustls 0.23.48 deprecated the ring
    // provider only because it lacks post-quantum key exchange; classic X25519/P-256 is fine here,
    // and the aws-lc provider needs cmake/NASM on Windows.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let ua = match user_agent.trim() {
        "" => default_user_agent(),
        ua => ua.to_string(),
    };
    Client::builder()
        .user_agent(ua)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .redirect(redirects)
        .build()
        .map_err(|e| ContentError::Network(format!("couldn't create HTTP client: {e}")))
}

/// Error for a redirect the client refused to follow (see [`build_restricted_client`]).
pub(crate) fn refused_redirect() -> ContentError {
    ContentError::Unsupported("the server redirected to a location Sounder doesn't download from".into())
}

/// `Sounder/<crate version> (+<project URL>)`: names the app and how to reach its maintainers.
pub(crate) fn default_user_agent() -> String {
    format!("Sounder/{} (+https://github.com/NarendraBuilds/sounder)", env!("CARGO_PKG_VERSION"))
}

/// Map a transport error.
pub(crate) fn net_error(e: reqwest::Error) -> ContentError {
    let what = if e.is_timeout() {
        "request timed out"
    } else if e.is_connect() {
        "couldn't connect"
    } else {
        "request failed"
    };
    ContentError::Network(format!("{what}: {}", e.without_url()))
}

/// Error for a non-success HTTP status.
pub(crate) fn status_error(resp: &Response) -> ContentError {
    let host = resp.url().host_str().unwrap_or("server").to_string();
    let status = resp.status();
    if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
        ContentError::Unsupported(format!("{host} says the file doesn't exist (HTTP {})", status.as_u16()))
    } else {
        ContentError::Network(format!("HTTP {} from {host}", status.as_u16()))
    }
}

/// Send a request with an overall timeout (connect → body).
pub(crate) async fn send(req: RequestBuilder, timeout: Duration) -> Result<Response> {
    req.timeout(timeout).send().await.map_err(net_error)
}

/// Read the whole body, failing when it exceeds `max` bytes.
pub(crate) async fn read_capped(resp: &mut Response, max: u64) -> Result<Vec<u8>> {
    if resp.content_length().is_some_and(|len| len > max) {
        return Err(ContentError::Parse(format!("response larger than {} KB", max / 1024)));
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(net_error)? {
        if body.len() as u64 + chunk.len() as u64 > max {
            return Err(ContentError::Parse(format!("response larger than {} KB", max / 1024)));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// GET `url` as text (lossy UTF-8). Non-2xx statuses are errors.
pub(crate) async fn get_text(
    client: &Client,
    url: &str,
    max: u64,
    timeout: Duration,
    headers: &[(&'static str, &str)],
) -> Result<String> {
    let mut req = client.get(url);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = send(req, timeout).await?;
    if !resp.status().is_success() {
        return Err(status_error(&resp));
    }
    let body = read_capped(&mut resp, max).await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// `Content-Type` essence, lower-cased (`audio/mpeg`).
pub(crate) fn content_type(resp: &Response) -> Option<String> {
    let raw = resp.headers().get(CONTENT_TYPE)?.to_str().ok()?;
    let essence = raw.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    (!essence.is_empty()).then_some(essence)
}

pub(crate) fn is_document_mime(mime: &str) -> bool {
    mime.starts_with("text/") || mime.contains("html") || mime.contains("json") || mime.contains("xml") || mime.contains("javascript")
}

pub(crate) fn is_audio_mime(mime: &str) -> bool {
    mime.starts_with("audio/") || mime == "application/ogg"
}

/// HEAD the URL: does the server say it's audio?
pub(crate) async fn probe_is_audio(client: &Client, url: &Url) -> bool {
    match send(client.head(url.clone()), PROBE_TIMEOUT).await {
        Ok(resp) if resp.status().is_success() => content_type(&resp).is_some_and(|m| is_audio_mime(&m)),
        _ => false,
    }
}

fn too_large(max: u64) -> ContentError {
    ContentError::Unsupported(format!("the file is larger than {} MB", max / (1024 * 1024)))
}

/// Stream an audio file to `dest_dir/<stem>.<ext>` (unique name) and return its path. The extension
/// comes from the sniffed container, else the content type, else the URL.
///
/// Rejects non-2xx responses, web pages/JSON, unrecognised binary data and anything over
/// `max_bytes` (checked against `Content-Length` and while streaming). Partial files are removed.
pub(crate) async fn download_audio(
    client: &Client,
    url: &Url,
    dest_dir: &Path,
    stem: &str,
    max_bytes: u64,
    progress: Option<&ProgressFn>,
) -> Result<PathBuf> {
    download_audio_within(client, url, dest_dir, stem, max_bytes, progress, DOWNLOAD_TIMEOUT).await
}

/// [`download_audio`] with its own overall time limit (small files: a stalled server shouldn't
/// hold a download slot for long).
pub(crate) async fn download_audio_within(
    client: &Client,
    url: &Url,
    dest_dir: &Path,
    stem: &str,
    max_bytes: u64,
    progress: Option<&ProgressFn>,
    timeout: Duration,
) -> Result<PathBuf> {
    let fut = download_audio_inner(client, url, dest_dir, stem, max_bytes, progress);
    match tokio::time::timeout(timeout, fut).await {
        Ok(res) => res,
        Err(_) => Err(ContentError::Network("download timed out".into())),
    }
}

async fn download_audio_inner(
    client: &Client,
    url: &Url,
    dest_dir: &Path,
    stem: &str,
    max_bytes: u64,
    progress: Option<&ProgressFn>,
) -> Result<PathBuf> {
    use tokio::io::AsyncWriteExt;

    let report = |f: Option<f32>, msg: &str| {
        if let Some(p) = progress {
            p(f, msg);
        }
    };
    report(None, "Connecting…");
    let mut resp = client.get(url.clone()).send().await.map_err(net_error)?;
    if resp.status().is_redirection() {
        return Err(refused_redirect());
    }
    if !resp.status().is_success() {
        return Err(status_error(&resp));
    }
    let mime = content_type(&resp);
    if let Some(m) = mime.as_deref().filter(|m| is_document_mime(m)) {
        return Err(ContentError::Unsupported(format!("this link is a web page, not an audio file ({m})")));
    }
    let total = resp.content_length().filter(|&n| n > 0);
    if total.is_some_and(|n| n > max_bytes) {
        return Err(too_large(max_bytes));
    }

    // Sniff the first bytes before creating any file.
    let mut head: Vec<u8> = Vec::new();
    while head.len() < 64 {
        match resp.chunk().await.map_err(net_error)? {
            Some(c) => head.extend_from_slice(&c),
            None => break,
        }
    }
    if head.is_empty() {
        return Err(ContentError::Unsupported("the server sent an empty file".into()));
    }
    if looks_like_text_document(&head) {
        return Err(ContentError::Unsupported("this link is a web page, not an audio file".into()));
    }
    let sniffed = sniff_audio(&head);
    let audio_mime = mime.as_deref().is_some_and(is_audio_mime);
    if !audio_mime && sniffed.is_none() {
        return Err(ContentError::Unsupported(format!(
            "not a recognised audio file ({})",
            mime.as_deref().unwrap_or("no content type")
        )));
    }
    let url_ext = |u: &Url| u.path_segments().and_then(|mut s| s.next_back().map(str::to_string)).and_then(|s| audio_extension(&s));
    let ext = sniffed
        .map(str::to_string)
        .or_else(|| mime.as_deref().and_then(extension_for_mime).map(str::to_string))
        .or_else(|| url_ext(resp.url()))
        .or_else(|| url_ext(url))
        .ok_or_else(|| ContentError::Unsupported("unrecognised audio format".into()))?;

    tokio::fs::create_dir_all(dest_dir).await?;
    let final_path = unique_path(dest_dir, stem, &ext);
    let part = final_path.with_extension(format!("{ext}.part"));
    let mut guard = PartGuard::new(part.clone());
    let mut file = tokio::fs::File::create(&part).await?;

    let mut written = head.len() as u64;
    if written > max_bytes {
        return Err(too_large(max_bytes));
    }
    file.write_all(&head).await?;
    let mut last_fraction = -1.0f32;
    let mut last_reported = 0u64;
    while let Some(chunk) = resp.chunk().await.map_err(net_error)? {
        written += chunk.len() as u64;
        if written > max_bytes {
            return Err(too_large(max_bytes));
        }
        file.write_all(&chunk).await?;
        match total {
            Some(t) => {
                let f = (written as f32 / t as f32).min(1.0);
                if f - last_fraction >= 0.01 {
                    last_fraction = f;
                    report(Some(f), &format!("Downloading… {}%", (f * 100.0).round() as u32));
                }
            }
            None if written - last_reported >= 256 * 1024 => {
                last_reported = written;
                report(None, &format!("Downloading… {:.1} MB", written as f64 / 1_048_576.0));
            }
            None => {}
        }
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&part, &final_path).await?;
    guard.disarm();
    report(Some(1.0), "Downloaded");
    Ok(final_path)
}
