use crate::{conversations::id, http::Http, messages::history_item, session::{Sessions, valid_id}};
use reqwest::{Url, header::{CONTENT_TYPE, LOCATION}, multipart::Part};
use serde::Serialize;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{State, ipc::{InvokeBody, Request, Response}};

#[path = "video.rs"]
pub(crate) mod video;

type Result<T, E = &'static str> = std::result::Result<T, E>;
const TRANSFER_LIMIT: usize = 40 * 1024 * 1024;
const BUFFER_LIMIT: usize = 5 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

#[cfg(target_os = "linux")]
pub(crate) fn microphone(view: &webkit2gtk::WebView) {
    use gtk::{ButtonsType, DialogFlags, MessageDialog, MessageType, ResponseType, prelude::*};
    use webkit2gtk::{PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};
    if let Some(settings) = WebViewExt::settings(view) { settings.set_enable_media_stream(true); }
    view.connect_permission_request(|view, request| {
        let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() else { return false };
        if !media.is_for_audio_device() || media.is_for_video_device()
            || !view.uri().and_then(|uri| Url::parse(&uri).ok()).is_some_and(|url| crate::navigation_allowed(&url, tauri::is_dev())) {
            request.deny();
            return true;
        }
        let parent = view.toplevel().and_then(|widget| widget.downcast::<gtk::Window>().ok());
        let dialog = MessageDialog::new(parent.as_ref(), DialogFlags::MODAL | DialogFlags::DESTROY_WITH_PARENT,
            MessageType::Question, ButtonsType::YesNo, &format!("Permitir que o {} use o microfone nesta gravação?", crate::edition::name()));
        dialog.set_default_response(ResponseType::No);
        let request = request.clone();
        dialog.connect_response(move |dialog, answer| {
            if answer == ResponseType::Yes { request.allow(); } else { request.deny(); }
            dialog.close();
        });
        dialog.show_all();
        true
    });
}

#[derive(Clone, Serialize)]
pub(crate) struct Attachment {
    id: u64,
    name: String,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
}

pub(crate) fn metadata(item: &Value) -> Option<Attachment> {
    let id = id(&item["id"]).ok()?;
    let kind = match item["file_type"].as_str()? {
        "image" => "image", "audio" => "audio", "video" => "video", _ => "file",
    };
    let ext = item["content_type"].as_str().and_then(download_format).map_or("", |(_, ext)| ext);
    Some(Attachment { id, name: format!("anexo-{id}{ext}"), kind, size: item["file_size"].as_u64() })
}

fn format_for(mime: &str) -> Option<(&'static str, &'static str)> {
    Some(match mime {
        "image/jpeg" => ("image/jpeg", ".jpg"),
        "image/png" => ("image/png", ".png"),
        "application/pdf" => ("application/pdf", ".pdf"),
        "audio/webm" | "audio/webm;codecs=opus" | "audio/webm; codecs=opus" => ("audio/webm", ".webm"),
        "audio/ogg" | "audio/ogg;codecs=opus" | "audio/ogg; codecs=opus" => ("audio/ogg", ".ogg"),
        "audio/mp4" | "audio/mp4;codecs=mp4a.40.2" | "audio/mp4; codecs=mp4a.40.2" => ("audio/mp4", ".m4a"),
        _ => return None,
    })
}

fn download_format(mime: &str) -> Option<(&'static str, &'static str)> {
    match mime {
        "image/webp" => Some(("image/webp", ".webp")),
        "video/mp4" => Some(("video/mp4", ".mp4")),
        "video/webm" => Some(("video/webm", ".webm")),
        _ => format_for(mime),
    }
}

#[derive(Default)]
struct Signature {
    size: usize,
    head: Vec<u8>,
    tail: Vec<u8>,
    found: Vec<&'static [u8]>,
    trailing_space: bool,
}

impl Signature {
    fn push(&mut self, mime: &str, chunk: &[u8]) {
        self.size += chunk.len();
        self.head.extend_from_slice(&chunk[..chunk.len().min(16 - self.head.len())]);
        let markers: &[&'static [u8]] = match mime {
            "audio/webm" => &[b"webm", b"A_OPUS", b"OpusHead", b"\x1f\x43\xb6\x75", b"V_VP", b"V_AV1"],
            "video/webm" => &[b"webm", b"\x1f\x43\xb6\x75", b"V_VP8", b"V_VP9", b"V_AV1"],
            "audio/mp4" => &[b"mp4a", b"mdat", b"vide"],
            "video/mp4" => &[b"moov", b"vide", b"mdat"],
            "audio/ogg" => &[b"OpusHead", b"theora"],
            _ => &[],
        };
        // The longest marker is eight bytes; check across chunk boundaries too.
        let overlap = self.tail.len();
        self.tail.extend_from_slice(&chunk[..chunk.len().min(8)]);
        for &marker in markers {
            if !self.found.contains(&marker) && (memchr::memmem::find(&self.tail, marker).is_some()
                || memchr::memmem::find(chunk, marker).is_some()) {
                self.found.push(marker);
            }
        }
        self.tail.truncate(overlap);
        let end = if mime == "application/pdf" { chunk.trim_ascii_end() } else { chunk };
        if end.is_empty() {
            self.trailing_space |= !chunk.is_empty();
            return;
        }
        // Whitespace inside a split PDF terminator must not turn "%%E OF" into "%%EOF".
        if self.trailing_space { self.tail.clear(); }
        self.trailing_space = end.len() != chunk.len();
        let keep = 8usize.saturating_sub(end.len()).min(self.tail.len());
        let start = self.tail.len() - keep;
        self.tail.copy_within(start.., 0);
        self.tail.truncate(keep);
        self.tail.extend_from_slice(&end[end.len().saturating_sub(8)..]);
    }

    fn valid(&self, mime: &str) -> bool {
        let bytes = &self.head;
        let has = |needle: &[u8]| self.found.contains(&needle);
        match mime {
        "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff") && self.tail.ends_with(b"\xff\xd9"),
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") && self.tail.ends_with(b"IEND\xaeB`\x82"),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
            && matches!(bytes.get(12..16), Some(b"VP8 " | b"VP8L" | b"VP8X"))
            && self.size > 20 && bytes[4..8] == ((self.size - 8) as u32).to_le_bytes(),
        "application/pdf" => bytes.starts_with(b"%PDF-") && self.tail.ends_with(b"%%EOF"),
        "audio/webm" => bytes.starts_with(b"\x1aE\xdf\xa3") && has(b"webm") && has(b"A_OPUS")
            && has(b"OpusHead") && has(b"\x1f\x43\xb6\x75") && !has(b"V_VP") && !has(b"V_AV1"),
        "audio/ogg" => bytes.starts_with(b"OggS\0") && has(b"OpusHead") && !has(b"theora"),
        "audio/mp4" => bytes.get(4..8) == Some(b"ftyp") && has(b"mp4a") && has(b"mdat") && !has(b"vide"),
        "video/mp4" => bytes.get(4..8) == Some(b"ftyp") && has(b"moov") && has(b"vide") && has(b"mdat"),
        "video/webm" => bytes.starts_with(b"\x1aE\xdf\xa3") && has(b"webm") && has(b"\x1f\x43\xb6\x75")
            && (has(b"V_VP8") || has(b"V_VP9") || has(b"V_AV1")),
        _ => false,
        }
    }
}

pub(crate) struct Upload {
    key: String,
    conversation: u64,
    private: bool,
    mime: &'static str,
    extension: &'static str,
    size: usize,
    written: usize,
    file: std::fs::File,
    signature: Signature,
}

impl Upload {
    fn new(conversation: u64, private: bool, mime: &str, size: usize) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if !valid_id(conversation) || size == 0 || size > TRANSFER_LIMIT { return Err("failed"); }
        let (mime, extension) = format_for(mime).ok_or("failed")?;
        Ok(Self { key: NEXT.fetch_add(1, Ordering::Relaxed).to_string(), conversation, private,
            mime, extension, size, written: 0, file: tempfile::tempfile().map_err(|_| "failed")?,
            signature: Signature::default() })
    }

    fn append(&mut self, offset: usize, bytes: &[u8]) -> Result<()> {
        use std::io::Write;
        if offset != self.written || bytes.is_empty() || bytes.len() > CHUNK || offset + bytes.len() > self.size {
            return Err("failed");
        }
        self.file.write_all(bytes).map_err(|_| "failed")?;
        self.signature.push(self.mime, bytes);
        self.written += bytes.len();
        Ok(())
    }
}

#[tauri::command]
pub async fn begin_upload(state: State<'_, Sessions>, generation: u64, conversation_id: u64, private: bool, mime: String, size: usize) -> Result<String> {
    state.with_upload(Some(generation), |slot| {
        let upload = Upload::new(conversation_id, private, &mime, size)?;
        let key = upload.key.clone();
        *slot = Some(upload);
        Ok(key)
    }).await
}

#[tauri::command]
pub async fn upload_chunk(state: State<'_, Sessions>, request: Request<'_>) -> Result<()> {
    let header = |key: &str| request.headers().get(key).and_then(|v| v.to_str().ok()).ok_or("failed");
    let key = header("x-upload-id")?;
    state.with_upload(None, |slot| {
        let upload = slot.as_mut().filter(|u| u.key == key).ok_or("failed")?;
        let result = match request.body() {
            InvokeBody::Raw(bytes) => header("x-offset").and_then(|s| s.parse().map_err(|_| "failed"))
                .and_then(|offset| upload.append(offset, bytes)),
            _ => Err("failed"),
        };
        if result.is_err() { *slot = None; }
        result
    }).await
}

#[tauri::command]
pub async fn cancel_upload(state: State<'_, Sessions>, upload_id: String) -> Result<()> {
    state.with_upload(None, |slot| {
        slot.take_if(|u| u.key == upload_id);
        Ok(())
    }).await
}

pub(crate) fn consume(slot: &mut Option<Upload>, key: &str, conversation: u64, private: bool) -> Result<Part> {
    use std::io::Seek;
    let mut upload = slot.take_if(|u| u.key == key).ok_or("failed")?;
    if upload.conversation != conversation || upload.private != private || upload.written != upload.size
        || !upload.signature.valid(upload.mime) { return Err("failed"); }
    upload.file.rewind().map_err(|_| "failed")?;
    Part::stream_with_length(tokio::fs::File::from_std(upload.file), upload.size as u64)
        .file_name(format!("anexo{}", upload.extension))
        .mime_str(upload.mime).map_err(|_| "failed")
}

fn storage_url(value: &str, disk: bool) -> Result<Url> {
    let origin = Url::parse(crate::edition::origin()).map_err(|_| "failed")?;
    let url = origin.join(value).map_err(|_| "failed")?;
    let prefix = if disk { "/rails/active_storage/disk/" } else { "/rails/active_storage/blobs/redirect/" };
    if url.origin() != origin.origin() || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some()
        || !url.path().strip_prefix(prefix).is_some_and(|tail| tail.split_once('/').is_some_and(|(token, name)|
            !token.is_empty() && !name.is_empty() && !name.contains('/') && token.bytes().all(|b|
                b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'+' | b'%')))) {
        return Err("failed");
    }
    Ok(url)
}

pub(crate) struct Download {
    path: tempfile::TempPath,
    extension: &'static str,
}

impl Download {
    pub(crate) fn save(self, directory: &std::path::Path, id: u64, canceled: impl Fn() -> bool) -> Result<String> {
        let mut temp = self.path;
        for n in 0..1000 {
            if canceled() { return Err("stale"); }
            let name = if n == 0 { format!("anexo-{id}{}", self.extension) }
                else { format!("anexo-{id}-{n}{}", self.extension) };
            let path = directory.join(&name);
            match temp.persist_noclobber(&path) {
                Ok(()) => {
                    if canceled() {
                        std::fs::remove_file(path).map_err(|_| "failed")?;
                        return Err("stale");
                    }
                    return Ok(name);
                }
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => temp = e.path,
                Err(_) => return Err("failed"),
            }
        }
        Err("failed")
    }
}

// Signed Active Storage URLs never receive the session headers. The client does not follow redirects.
pub(crate) async fn fetch(http: &Http, url: Url, target: &mut (impl tokio::io::AsyncWrite + Unpin), limit: usize) -> Result<&'static str> {
    use tokio::io::AsyncWriteExt;
    #[cfg(not(test))]
    let Http::Live(client) = http;
    #[cfg(test)]
    let Http::Live(client) = http else { return Err("failed"); };
    let mut response = storage_get(client, url, None).await?;
    if response.status() != reqwest::StatusCode::OK || response.content_length().is_some_and(|n| n > limit as u64) { return Err("failed"); }
    let (mime, extension) = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next()).and_then(download_format).ok_or("failed")?;
    let mut signature = Signature::default();
    let mut remaining = limit;
    while let Some(chunk) = response.chunk().await.map_err(|_| "failed")? {
        remaining = remaining.checked_sub(chunk.len()).ok_or("failed")?;
        signature.push(mime, &chunk);
        target.write_all(&chunk).await.map_err(|_| "failed")?;
    }
    if !signature.valid(mime) { return Err("failed"); }
    target.flush().await.map_err(|_| "failed")?;
    Ok(extension)
}

async fn storage_get(client: &reqwest::Client, url: Url, range: Option<&str>) -> Result<reqwest::Response> {
    let get = |url| {
        let request = client.get(url);
        match range {
            Some(value) => request.header(reqwest::header::RANGE, value),
            None => request.timeout(std::time::Duration::from_secs(300)),
        }
    };
    let response = get(url).send().await.map_err(|_| "failed")?;
    if response.status() != reqwest::StatusCode::FOUND { return Ok(response); }
    let location = response.headers().get(LOCATION).and_then(|v| v.to_str().ok()).ok_or("failed")?;
    get(storage_url(location, true)?).send().await.map_err(|_| "failed")
}

async fn attachment_url(state: &Sessions, generation: u64, conversation_id: u64, message_id: u64, attachment_id: u64, limit: Option<usize>) -> Result<Url> {
    if !valid_id(attachment_id) { return Err("failed"); }
    let message = history_item(state, generation, conversation_id, message_id).await?;
    let item = message["attachments"].as_array().and_then(|items| items.iter().find(|item|
        item["id"].as_u64() == Some(attachment_id) && item["message_id"].as_u64() == Some(message_id))).ok_or("failed")?;
    if let Some(limit) = limit {
        if item["file_size"].as_u64().is_some_and(|n| n > limit as u64) { return Err("failed"); }
    } else if item["file_type"] != "video" { return Err("failed"); }
    storage_url(item["data_url"].as_str().ok_or("failed")?, false)
}

#[tauri::command]
pub async fn download_attachment(state: State<'_, Sessions>, generation: u64, conversation_id: u64, message_id: u64, attachment_id: u64) -> Result<Response> {
    let url = attachment_url(&state, generation, conversation_id, message_id, attachment_id, Some(BUFFER_LIMIT)).await?;
    let mut bytes = Vec::new();
    state.download(generation, url, &mut bytes, BUFFER_LIMIT).await?;
    Ok(Response::new(bytes))
}

#[tauri::command]
pub async fn save_attachment(app: tauri::AppHandle, state: State<'_, Sessions>, generation: u64, conversation_id: u64, message_id: u64, attachment_id: u64) -> Result<String> {
    use tauri::Manager;
    let directory = app.path().download_dir().map_err(|_| "failed")?;
    let url = attachment_url(&state, generation, conversation_id, message_id, attachment_id, Some(TRANSFER_LIMIT)).await?;
    let (file, path) = tempfile::NamedTempFile::new_in(&directory).map_err(|_| "failed")?.into_parts();
    let mut target = tokio::fs::File::from_std(file);
    let extension = state.download(generation, url, &mut target, TRANSFER_LIMIT).await?;
    target.sync_all().await.map_err(|_| "failed")?;
    drop(target);
    state.save_download(generation, directory, attachment_id, Download { path, extension }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_save_preserves_existing_file_and_removes_canceled_write() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("anexo-7.pdf");
        std::fs::write(&existing, b"original").unwrap();
        let pdf = b"%PDF-1.7\n%%EOF";
        let file = || {
            let path = tempfile::NamedTempFile::new_in(dir.path()).unwrap().into_temp_path();
            std::fs::write(&path, pdf).unwrap();
            Download { path, extension: ".pdf" }
        };
        let saved = file().save(dir.path(), 7, || false).unwrap();
        assert_eq!(std::fs::read(existing).unwrap(), b"original");
        let path = dir.path().join(saved);
        assert_eq!(std::fs::read(&path).unwrap(), pdf);
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        let canceled = dir.path().join("anexo-8.pdf");
        assert_eq!(file().save(dir.path(), 8, || canceled.exists()), Err("stale"));
        assert!(!canceled.exists());
    }

    #[test]
    fn media_limits_and_partial_failure() {
        let mut upload = Upload::new(1, true, "application/pdf", TRANSFER_LIMIT).unwrap();
        assert!(Upload::new(1, true, "application/pdf", TRANSFER_LIMIT + 1).is_err());
        assert!(upload.append(0, &[0; CHUNK + 1]).is_err());
        upload.append(0, b"%PDF-").unwrap();
        assert!(upload.append(0, b"repeat").is_err());
        let key = upload.key.clone();
        let mut slot = Some(upload);
        assert!(consume(&mut slot, &key, 1, true).is_err());
        assert!(slot.is_none());
    }

    #[tokio::test]
    async fn media_multipart_reads_large_file_from_start_in_blocks() {
        use futures_util::StreamExt;
        let size = BUFFER_LIMIT + CHUNK;
        let mut upload = Upload::new(1, false, "application/pdf", size).unwrap();
        let mut block = vec![0xff; CHUNK];
        for offset in (0..size).step_by(CHUNK) {
            if offset == 0 { block[..5].copy_from_slice(b"%PDF-"); }
            if offset + CHUNK == size { block[CHUNK - 5..].copy_from_slice(b"%%EOF"); }
            upload.append(offset, &block).unwrap();
            block[..5].fill(0xff);
        }
        let key = upload.key.clone();
        let part = consume(&mut Some(upload), &key, 1, false).unwrap();
        let stream = reqwest::multipart::Form::new().part("attachments[]", part).into_stream();
        tokio::pin!(stream);
        let mut count = 0;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.unwrap();
            assert!(chunk.len() < size);
            count += chunk.iter().filter(|&&b| b == 0xff).count();
        }
        assert_eq!(count, size - 10);
    }

    #[tokio::test]
    async fn media_download_limits_chunked_body_without_content_length() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let http = Http::Live(reqwest::Client::builder().no_proxy().build().unwrap());
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 1024];
                let _ = socket.read(&mut request).await.unwrap();
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n7\r\n%PDF-%%\r\n3\r\nEOF\r\n0\r\n\r\n").await.unwrap();
            }
        });
        let mut file = tokio::fs::File::from_std(tempfile::tempfile().unwrap());
        assert_eq!(fetch(&http, url.clone(), &mut file, 10).await, Ok(".pdf"));
        assert_eq!(file.metadata().await.unwrap().len(), 10);
        let mut buffer = Vec::new();
        assert_eq!(fetch(&http, url, &mut buffer, 9).await, Err("failed"));
        assert!(buffer.len() <= 9);
        server.await.unwrap();
    }

    fn matches_bytes(mime: &str, bytes: &[u8]) -> bool {
        let mut signature = Signature::default();
        for chunk in bytes.chunks(3) { signature.push(mime, chunk); }
        signature.valid(mime)
    }

    #[test]
    fn media_split_signatures_preserve_format_checks() {
        assert!(matches_bytes("application/pdf", b"%PDF-1.7\n%%EOF   \n"));
        assert!(!matches_bytes("application/pdf", b"%PDF-1.7\n%%E OF"));
        assert!(!matches_bytes("audio/mp4", b"0000ftypmdatmp4avide"));
        assert!(matches_bytes("image/png", b"\x89PNG\r\n\x1a\n0000IHDRIEND\xaeB`\x82"));
    }

    #[test]
    fn media_webp_stickers_require_complete_riff_and_are_download_only() {
        assert_eq!(download_format("image/webp"), Some(("image/webp", ".webp")));
        for chunk in [b"VP8 ", b"VP8L", b"VP8X"] {
            let mut file = *b"RIFF\x10\0\0\0WEBPVP8X\x04\0\0\0data";
            file[12..16].copy_from_slice(chunk);
            assert!(matches_bytes("image/webp", &file));
            assert!(!matches_bytes("image/webp", &file[..22]));
            file[8..12].copy_from_slice(b"WAVE");
            assert!(!matches_bytes("image/webp", &file));
        }
        assert!(Upload::new(1, false, "image/webp", 24).is_err());
    }

    #[test]
    fn media_video_preview_requires_video_track_and_does_not_enable_upload() {
        for (mime, ext, bytes, audio) in [
            ("video/mp4", ".mp4", &b"0000ftypmoovvidemdat"[..], &b"0000ftypmoovmp4amdat"[..]),
            ("video/webm", ".webm", &b"\x1aE\xdf\xa3webmV_VP9\x1f\x43\xb6\x75"[..], &b"\x1aE\xdf\xa3webmA_OPUS\x1f\x43\xb6\x75"[..]),
        ] {
            let item = metadata(&serde_json::json!({"id":7,"file_type":"video","content_type":mime})).unwrap();
            assert_eq!(item.kind, "video");
            assert_eq!(item.name, format!("anexo-7{ext}"));
            assert!(matches_bytes(mime, bytes));
            assert!(!matches_bytes(mime, audio));
            assert!(Upload::new(1, false, mime, bytes.len()).is_err());
        }
    }

    #[test]
    fn media_requires_opus_track_and_cluster() {
        let (mime, _) = format_for("audio/webm; codecs=opus").unwrap();
        assert!(!matches_bytes(mime, b"\x1aE\xdf\xa3webm"));
        assert!(!matches_bytes(mime, b"\x1aE\xdf\xa3webmA_OPUSOpusHead"));
        assert!(matches_bytes(mime, b"\x1aE\xdf\xa3webmA_OPUSOpusHead\x1f\x43\xb6\x75"));
        assert!(format_for("audio/webm; codecs=vp9").is_none());
    }

    #[test]
    fn media_frozen_private_conversation_and_mime() {
        let pdf = b"%PDF-1.7\n%%EOF";
        for (conversation, private, mime, ok) in [(1, false, "application/pdf", false), (2, true, "application/pdf", false),
            (1, true, "image/png", false), (1, true, "application/pdf", true)] {
            let mut upload = Upload::new(1, true, mime, pdf.len()).unwrap();
            upload.append(0, pdf).unwrap();
            let key = upload.key.clone();
            let mut slot = Some(upload);
            assert_eq!(consume(&mut slot, &key, conversation, private).is_ok(), ok);
            assert!(slot.is_none());
        }
    }

    #[test]
    fn media_only_local_signed_storage() {
        let disk = "/rails/active_storage/disk/token--signed/a.pdf";
        assert!(storage_url(disk, true).is_ok());
        assert!(storage_url(disk, false).is_err());
        assert!(storage_url("/rails/active_storage/blobs/redirect/token/a.pdf", false).is_ok());
        let origin = crate::edition::origin();
        assert!(storage_url(&format!("{origin}{disk}"), true).is_ok());
        let mut other_port = Url::parse(origin).unwrap();
        other_port.set_port(Some(if other_port.port() == Some(8443) { 8444 } else { 8443 })).unwrap();
        for origin in ["https://other.invalid".into(), origin.replace("https:", "http:"),
            "//desk.invalid.evil.invalid".into(), origin.replace("://", "://name@"), other_port.origin().ascii_serialization()] {
            assert!(storage_url(&format!("{origin}{disk}"), true).is_err());
        }
        assert!(storage_url("/api/v1/profile", true).is_err());
    }
}
