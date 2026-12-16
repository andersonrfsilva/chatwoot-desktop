use super::{Result, storage_get};
use crate::session::VideoScope;
use reqwest::{Client, StatusCode, Url, header::{CONTENT_RANGE, CONTENT_TYPE}};

use std::{future::Future, sync::Arc, time::Duration};
use tauri::{Manager, State, Webview};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener, TcpStream}, task::JoinSet, time::timeout};

const BLOCK: u64 = 1024 * 1024;
const ADMISSION_LIMIT: usize = 4;
const STREAM_LIMIT: usize = 4;
const HEADER_TIMEOUT: Duration = Duration::from_millis(500);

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
    let mut scope = state.video_scope(generation, conversation_id).await?;
    let url = tokio::select! {
        biased;
        _ = scope.cancelled() => return Err("stale"),
        result = super::attachment_url(&state, generation, conversation_id, message_id, attachment_id, None) => result?,
    };
    let (source, listener) = tokio::select! {
        biased;
        _ = scope.cancelled() => return Err("stale"),
        result = async {
            let source = Source::open(state.storage_client()?, url).await?;
            let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| "failed")?;
            Ok::<_, &'static str>((source, listener))
        } => result?,
    };
    serve(webview, source, listener, scope)
}

#[tauri::command]
pub(crate) fn close_video(webview: Webview, rid: u32) {
    let _ = webview.resources_table().take::<Stream>(rid);
}

fn serve(webview: Webview, source: Source, listener: TcpListener, scope: VideoScope) -> Result<(u32, String)> {
    let host = listener.local_addr().map_err(|_| "failed")?.to_string();
    let path = format!("/{}", uuid::Uuid::new_v4());
    let url = format!("http://{host}{path}");
    let size = source.size;
    let source = Arc::new(source);
    let mut resources = webview.resources_table();
    let mut worker_scope = scope.clone();
    scope.publish(|| {
        let task = tokio::spawn(async move {
            listen(listener, host.into(), path.into(), size, worker_scope.cancelled(), move |socket, request| {
                let source = source.clone();
                async move { let _ = respond(socket, &source, request).await; }
            }).await;
        });
        (resources.add(Stream(task)), url)
    })
}

async fn listen<F: Future<Output = ()> + Send + 'static>(
    listener: TcpListener, host: Arc<str>, path: Arc<str>, size: u64,
    cancelled: impl Future<Output = ()>, respond: impl Fn(TcpStream, VideoRequest) -> F,
) {
    tokio::pin!(cancelled);
    let mut admission = JoinSet::new();
    let mut streams = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut cancelled => break,
            Some(_) = streams.join_next(), if !streams.is_empty() => (),
            Some(request) = admission.join_next(), if !admission.is_empty() => {
                if let Ok(Some((socket, request))) = request && streams.len() < STREAM_LIMIT {
                    streams.spawn(respond(socket, request));
                }
            }
            incoming = listener.accept(), if admission.len() < ADMISSION_LIMIT => {
                let Ok((socket, _)) = incoming else { break };
                admission.spawn(admit(socket, host.clone(), path.clone(), size));
            }
        }
    }
}

struct VideoRequest {
    head: bool,
    preview: bool,
    range: Option<(u64, u64)>,
}

enum HeaderResult {
    Valid(VideoRequest),
    InvalidRange,
}

fn parse_headers(buf: &[u8], host: &str, path: &str, size: u64) -> Option<HeaderResult> {
    let mut headers = [httparse::EMPTY_HEADER; 48];
    let mut request = httparse::Request::new(&mut headers);
    if !matches!(request.parse(buf), Ok(httparse::Status::Complete(_)))
        || !matches!(request.method, Some("GET" | "HEAD")) { return None; }
    let preview = request.path.and_then(|p| p.strip_suffix("?preview")) == Some(path);
    if !preview && request.path != Some(path) { return None; }
    let header = |name: &str| request.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value);
    if header("Host") != Some(host.as_bytes()) { return None; }
    let range = if let Some(range) = header("Range") {
        let Some(bounds) = std::str::from_utf8(range).ok().and_then(|s| bounds(s, size)) else {
            return Some(HeaderResult::InvalidRange);
        };
        Some(bounds)
    } else { None };
    Some(HeaderResult::Valid(VideoRequest { head: request.method == Some("HEAD"), preview, range }))
}

async fn admit(mut socket: TcpStream, host: Arc<str>, path: Arc<str>, size: u64) -> Option<(TcpStream, VideoRequest)> {
    timeout(HEADER_TIMEOUT, async {
        let mut buf = [0; 8192];
        let mut used: usize = 0;
        loop {
            let n = socket.read(&mut buf[used..]).await.ok()?;
            if n == 0 { return None; }
            let search_from = used.saturating_sub(3);
            used += n;
            if buf[search_from..used].windows(4).any(|w| w == b"\r\n\r\n") { break; }
        }
        match parse_headers(&buf[..used], &host, &path, size)? {
            HeaderResult::Valid(request) => Some((socket, request)),
            HeaderResult::InvalidRange => {
                let _ = socket.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
                None
            }
        }
    }).await.ok().flatten()
}

async fn respond(mut socket: TcpStream, source: &Source, request: VideoRequest) -> std::io::Result<()> {
    let size = source.size;
    let (status, mut start, end) = if let Some((start, end)) = request.range {
        (format!("206 Partial Content\r\nContent-Range: bytes {start}-{end}/{size}"), start, end)
    } else {
        ("200 OK".into(), 0, size - 1)
    };
    socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n", source.mime, end - start + 1).as_bytes()).await?;
    if request.head { return Ok(()); }
    while start <= end {
        let last = if request.preview { end.min(start.saturating_add(256 * 1024 - 1)) } else { end };
        let bytes = source.read(start, last).await.map_err(std::io::Error::other)?;
        timeout(Duration::from_secs(30), socket.write_all(&bytes)).await??;
        start += bytes.len() as u64;
        // Give the thumbnail decoder time to seek to the MP4 index or release its connection.
        if request.preview && start <= end && timeout(Duration::from_millis(250), socket.read_u8()).await.is_ok() { break; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "/synthetic-video";
    const WAIT: Duration = Duration::from_secs(2);

    async fn send(addr: std::net::SocketAddr, request: &str) -> TcpStream {
        let mut socket = TcpStream::connect(addr).await.unwrap();
        socket.write_all(request.as_bytes()).await.unwrap();
        socket
    }

    async fn receive(socket: &mut TcpStream) -> String {
        let mut bytes = Vec::new();
        match timeout(WAIT, socket.read_to_end(&mut bytes)).await.unwrap() {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => (),
            Err(error) => panic!("{error}"),
        }
        String::from_utf8(bytes).unwrap()
    }

    #[tokio::test]
    async fn media_video_http_headers() {
        timeout(WAIT, async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let (cancel, stop) = tokio::sync::oneshot::channel();
            let source = Arc::new(Source {
                client: Client::new(), url: "http://127.0.0.1:0".parse().unwrap(), mime: "video/mp4", size: 10,
            });
            let server = tokio::spawn(listen(listener, addr.to_string().into(), PATH.into(), source.size,
                async { let _ = stop.await; }, move |socket, request| {
                    let source = source.clone();
                    async move { respond(socket, &source, request).await.unwrap(); }
                }));

            let mut socket = send(addr, &format!("HEAD {PATH} HTTP/1.1\r\nHost: {addr}\r\n\r\n")).await;
            let response = receive(&mut socket).await;
            assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
            assert!(response.contains("Content-Length: 10\r\n"));
            assert_eq!(response.split_once("\r\n\r\n").unwrap().1, "");

            for (range, status, content_range) in [
                ("bytes=2-3", "206 Partial Content", "bytes 2-3/10"),
                ("bytes=99-", "416 Range Not Satisfiable", "bytes */10"),
            ] {
                let mut socket = send(addr, &format!("HEAD {PATH}?preview HTTP/1.1\r\nHost: {addr}\r\nRange: {range}\r\n\r\n")).await;
                let response = receive(&mut socket).await;
                assert!(response.starts_with(&format!("HTTP/1.1 {status}\r\n")));
                assert!(response.contains(&format!("Content-Range: {content_range}\r\n")));
                assert_eq!(response.split_once("\r\n\r\n").unwrap().1, "");
            }

            let request = format!("HEAD {PATH} HTTP/1.1\r\nHost: {addr}\r\n");
            for invalid in [
                format!("HEAD /wrong HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
                format!("HEAD {PATH} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
                format!("{request}{}\r\n", "X: y\r\n".repeat(48)),
                format!("{request}X: {}\r\n\r\n", "y".repeat(8192)),
            ] {
                let mut socket = send(addr, &invalid).await;
                assert!(receive(&mut socket).await.is_empty());
            }

            cancel.send(()).unwrap();
            server.await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn media_video_incomplete_headers_expire() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = send(addr, &format!("HEAD {PATH} HTTP/1.1\r\nHost: {addr}\r\n")).await;
        let (socket, _) = listener.accept().await.unwrap();
        socket.readable().await.unwrap();
        let request = admit(socket, addr.to_string().into(), PATH.into(), 10);
        tokio::pin!(request);
        assert!(futures_util::poll!(&mut request).is_pending());
        tokio::time::advance(Duration::from_millis(300)).await;
        client.write_all(b"X-Trickle: unfinished").await.unwrap();
        assert!(futures_util::poll!(&mut request).is_pending());
        tokio::time::advance(Duration::from_millis(200)).await;
        assert!(matches!(futures_util::poll!(&mut request), std::task::Poll::Ready(None)));
        assert!(receive(&mut client).await.is_empty());
    }

    #[tokio::test]
    async fn media_video_admission_does_not_use_stream_slots_and_cancel_closes_both() {
        timeout(WAIT, async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let (cancel, stop) = tokio::sync::oneshot::channel();
            let server = tokio::spawn(listen(listener, addr.to_string().into(), PATH.into(), 10,
                async { let _ = stop.await; }, |mut socket, _| async move {
                    socket.write_all(b"active").await.unwrap();
                    let _ = socket.read_u8().await;
                }));
            let partial = format!("HEAD {PATH} HTTP/1.1\r\nHost: {addr}\r\n");
            let mut pending = Vec::new();
            for _ in 0..3 { pending.push(send(addr, &partial).await); }
            let complete = partial + "\r\n";
            let mut active = Vec::new();
            for _ in 0..4 {
                let mut socket = send(addr, &complete).await;
                let mut ready = [0; 6];
                socket.read_exact(&mut ready).await.unwrap();
                assert_eq!(&ready, b"active");
                active.push(socket);
            }
            let mut overflow = send(addr, &complete).await;
            assert!(receive(&mut overflow).await.is_empty());
            for socket in &pending {
                assert_eq!(socket.try_read(&mut [0]).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
            }
            cancel.send(()).unwrap();
            server.await.unwrap();
            for socket in pending.iter_mut().chain(&mut active) {
                assert!(receive(socket).await.is_empty());
            }
            assert!(TcpStream::connect(addr).await.is_err());
        }).await.unwrap();
    }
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
