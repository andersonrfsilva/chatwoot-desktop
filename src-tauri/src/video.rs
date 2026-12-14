use super::{Result, storage_get};
use reqwest::{Client, StatusCode, Url, header::{CONTENT_RANGE, CONTENT_TYPE}};

use std::{sync::Arc, time::Duration};
use tauri::{Manager, State, Webview};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener, TcpStream}, task::JoinSet, time::timeout};

const BLOCK: u64 = 1024 * 1024;

fn bounds(header: &str, size: u64) -> Option<(u64, u64)> {
    let (start, end) = header.strip_prefix("bytes=")?.split_once('-')?;
    let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse::<u64>().ok()).flatten();
    let last = size.checked_sub(1)?;
    if start.is_empty() {
        let suffix = number(end)?;
        return (suffix > 0).then_some((size.saturating_sub(suffix), last));
    }
    let start = number(start)?;
    let end = if end.is_empty() { last } else { number(end)?.min(last) };
    (start <= end).then_some((start, end))
}

struct Source {
    client: Client,
    url: Url,
    mime: &'static str,
    size: u64,
}

impl Source {
    async fn open(client: Client, url: Url) -> Result<Self> {
        let (mime, size, bytes) = part(&client, &url, 0, 31).await?;
        let valid = match mime {
            "video/mp4" => bytes.get(4..8) == Some(b"ftyp"),
            "video/webm" => bytes.starts_with(b"\x1aE\xdf\xa3") && bytes.windows(4).any(|w| w == b"webm"),
            _ => false,
        };
        if !valid { return Err("failed"); }
        Ok(Self { client, url, mime, size })
    }

    async fn read(&self, start: u64, end: u64) -> Result<Vec<u8>> {
        let (mime, size, bytes) = part(&self.client, &self.url, start, end).await?;
        if mime != self.mime || size != self.size { return Err("failed"); }
        Ok(bytes)
    }
}

// Resolve the blob redirect for every block: the signed disk URL expires during long pauses.
async fn part(client: &Client, url: &Url, start: u64, end: u64) -> Result<(&'static str, u64, Vec<u8>)> {
    let end = end.min(start.saturating_add(BLOCK - 1));
    let mut response = storage_get(client, url.clone(), Some(&format!("bytes={start}-{end}"))).await?;
    if response.status() != StatusCode::PARTIAL_CONTENT { return Err("range"); }
    let headers = response.headers();
    let mime = match headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).and_then(|v| v.split(';').next()) {
        Some("video/mp4") => "video/mp4",
        Some("video/webm") => "video/webm",
        _ => return Err("failed"),
    };
    let range = headers.get(CONTENT_RANGE).and_then(|v| v.to_str().ok()).ok_or("range")?;
    let size = range.rsplit_once('/').and_then(|(_, n)| n.parse::<u64>().ok()).ok_or("range")?;
    if size <= end || range != format!("bytes {start}-{end}/{size}") { return Err("range"); }
    let length = (end - start + 1) as usize;
    let mut bytes = Vec::with_capacity(length);
    while let Some(chunk) = response.chunk().await.map_err(|_| "failed")? {
        if bytes.len() + chunk.len() > length { return Err("range"); }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.len() != length { return Err("range"); }
    Ok((mime, size, bytes))
}

struct Stream(tokio::task::JoinHandle<()>);
impl tauri::Resource for Stream {}
impl Drop for Stream {
    fn drop(&mut self) { self.0.abort(); }
}

#[tauri::command]
pub(crate) async fn open_video(webview: Webview, state: State<'_, crate::session::Sessions>, generation: u64,
    conversation_id: u64, message_id: u64, attachment_id: u64) -> Result<(u32, String)> {
    let mut scope = state.alert_scope(generation).await.map_err(|_| "stale")?;
    let url = super::attachment_url(&state, generation, conversation_id, message_id, attachment_id, None).await?;
    let source = tokio::select! {
        _ = scope.changed() => return Err("stale"),
        source = Source::open(state.storage_client()?, url) => source?,
    };
    serve(webview, source, scope).await
}

#[tauri::command]
pub(crate) fn close_video(webview: Webview, rid: u32) {
    let _ = webview.resources_table().take::<Stream>(rid);
}

async fn serve(webview: Webview, source: Source, mut scope: tokio::sync::watch::Receiver<()>) -> Result<(u32, String)> {
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| "failed")?;
    let host = listener.local_addr().map_err(|_| "failed")?.to_string();
    let path = format!("/{}", uuid::Uuid::new_v4());
    let url = format!("http://{host}{path}");
    let source = Arc::new(source);
    let task = tokio::spawn(async move {
        let mut requests = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = scope.changed() => break,
                Some(_) = requests.join_next(), if !requests.is_empty() => (),
                incoming = listener.accept(), if requests.len() < 4 => {
                    let Ok((socket, _)) = incoming else { break };
                    let (source, host, path) = (source.clone(), host.clone(), path.clone());
                    requests.spawn(async move { let _ = respond(socket, &source, &host, &path).await; });
                }
            }
        }
    });
    Ok((webview.resources_table().add(Stream(task)), url))
}

async fn respond(mut socket: TcpStream, source: &Source, host: &str, path: &str) -> std::io::Result<()> {
    let mut buf = [0; 8192];
    let mut used = 0;
    let mut headers = [httparse::EMPTY_HEADER; 48];
    let mut request = httparse::Request::new(&mut headers);
    timeout(Duration::from_secs(5), async {
        loop {
            let n = socket.read(&mut buf[used..]).await?;
            if n == 0 { return Err(std::io::ErrorKind::UnexpectedEof.into()); }
            used += n;
            if buf[..used].windows(4).any(|w| w == b"\r\n\r\n") { return Ok::<_, std::io::Error>(()); }
        }
    }).await??;
    if !matches!(request.parse(&buf[..used]), Ok(httparse::Status::Complete(_)))
        || !matches!(request.method, Some("GET" | "HEAD")) { return Ok(()); }
    let preview = request.path.and_then(|p| p.strip_suffix("?preview")) == Some(path);
    if !preview && request.path != Some(path) { return Ok(()); }
    let header = |name: &str| request.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value);
    if header("Host") != Some(host.as_bytes()) { return Ok(()); }
    let size = source.size;
    let (status, mut start, end) = if let Some(range) = header("Range") {
        let Some((start, end)) = std::str::from_utf8(range).ok().and_then(|s| bounds(s, size)) else {
            return socket.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
        };
        (format!("206 Partial Content\r\nContent-Range: bytes {start}-{end}/{size}"), start, end)
    } else {
        ("200 OK".into(), 0, size - 1)
    };
    socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n", source.mime, end - start + 1).as_bytes()).await?;
    if request.method == Some("HEAD") { return Ok(()); }
    while start <= end {
        let last = if preview { end.min(start.saturating_add(256 * 1024 - 1)) } else { end };
        let bytes = source.read(start, last).await.map_err(std::io::Error::other)?;
        timeout(Duration::from_secs(30), socket.write_all(&bytes)).await??;
        start += bytes.len() as u64;
        // Give the thumbnail decoder time to seek to the MP4 index or release its connection.
        if preview && start <= end && timeout(Duration::from_millis(250), socket.read_u8()).await.is_ok() { break; }
    }
    Ok(())
}

#[test]
fn media_video_ranges() {
    assert_eq!(bounds("bytes=0-1", 10), Some((0, 1)));
    assert_eq!(bounds("bytes=6-", 10), Some((6, 9)));
    assert_eq!(bounds("bytes=3-100", 10), Some((3, 9)));
    assert_eq!(bounds("bytes=-3", 10), Some((7, 9)));
    for bad in ["bytes=10-", "bytes=-0", "bytes=3-1", "bytes=0-2,4-6", "bytes=+2-", "bytes=-", "x=0-"] {
        assert_eq!(bounds(bad, 10), None);
    }
}
