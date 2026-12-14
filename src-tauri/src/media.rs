use crate::{conversations::id, http::Http, messages::history_item, session::{Sessions, valid_id}};
use reqwest::{Url, header::{CONTENT_TYPE, LOCATION}, multipart::Part};
use serde::Serialize;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{State, ipc::{InvokeBody, Request, Response}};

type Result<T, E = &'static str> = std::result::Result<T, E>;
const LIMIT: usize = 5 * 1024 * 1024;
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
        "image" => "image", "audio" => "audio", _ => "file",
    };
    let ext = item["content_type"].as_str().and_then(format_for).map_or("", |(_, ext)| ext);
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

fn matches_bytes(mime: &str, bytes: &[u8]) -> bool {
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    match mime {
        "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff") && bytes.ends_with(b"\xff\xd9"),
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") && bytes.ends_with(b"IEND\xaeB`\x82"),
        "application/pdf" => bytes.starts_with(b"%PDF-") && bytes.trim_ascii_end().ends_with(b"%%EOF"),
        "audio/webm" => bytes.starts_with(b"\x1aE\xdf\xa3") && has(b"webm") && has(b"A_OPUS")
            && has(b"OpusHead") && has(b"\x1f\x43\xb6\x75") && !has(b"V_VP") && !has(b"V_AV1"),
        "audio/ogg" => bytes.starts_with(b"OggS\0") && has(b"OpusHead") && !has(b"theora"),
        "audio/mp4" => bytes.get(4..8) == Some(b"ftyp") && has(b"mp4a") && has(b"mdat") && !has(b"vide"),
        _ => false,
    }
}

pub(crate) struct Upload {
    key: String,
    conversation: u64,
    private: bool,
    mime: &'static str,
    extension: &'static str,
    size: usize,
    bytes: Vec<u8>,
}

impl Upload {
    fn new(conversation: u64, private: bool, mime: &str, size: usize) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if !valid_id(conversation) || size == 0 || size > LIMIT { return Err("failed"); }
        let (mime, extension) = format_for(mime).ok_or("failed")?;
        Ok(Self { key: NEXT.fetch_add(1, Ordering::Relaxed).to_string(), conversation, private,
            mime, extension, size, bytes: Vec::with_capacity(size) })
    }

    fn append(&mut self, offset: usize, bytes: &[u8]) -> Result<()> {
        if offset != self.bytes.len() || bytes.is_empty() || bytes.len() > CHUNK || offset + bytes.len() > self.size {
            return Err("failed");
        }
        self.bytes.extend_from_slice(bytes);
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
    let upload = slot.take_if(|u| u.key == key).ok_or("failed")?;
    if upload.conversation != conversation || upload.private != private || upload.bytes.len() != upload.size
        || !matches_bytes(upload.mime, &upload.bytes) { return Err("failed"); }
    Part::bytes(upload.bytes).file_name(format!("anexo{}", upload.extension))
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
    bytes: Vec<u8>,
    extension: &'static str,
}

impl Download {
    pub(crate) fn save(self, directory: &std::path::Path, id: u64, canceled: impl Fn() -> bool) -> Result<String> {
        use std::{fs, io::{ErrorKind, Write}};
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        for n in 0..1000 {
            if canceled() { return Err("stale"); }
            let name = if n == 0 { format!("anexo-{id}{}", self.extension) }
                else { format!("anexo-{id}-{n}{}", self.extension) };
            let path = directory.join(&name);
            let mut file = match options.open(&path) {
                Ok(file) => file,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) => return Err("failed"),
            };
            let written = file.write_all(&self.bytes).and_then(|_| file.sync_all());
            drop(file);
            if written.is_err() || canceled() {
                fs::remove_file(path).map_err(|_| "failed")?;
                return Err(if written.is_err() { "failed" } else { "stale" });
            }
            return Ok(name);
        }
        Err("failed")
    }
}

// Signed Active Storage URLs never receive the session headers. The client does not follow redirects.
pub(crate) async fn fetch(http: &Http, url: Url) -> Result<Download> {
    #[cfg(not(test))]
    let Http::Live(client) = http;
    #[cfg(test)]
    let Http::Live(client) = http else { return Err("failed"); };
    let mut response = client.get(url).send().await.map_err(|_| "failed")?;
    if response.status() == reqwest::StatusCode::FOUND {
        let location = response.headers().get(LOCATION).and_then(|v| v.to_str().ok()).ok_or("failed")?;
        response = client.get(storage_url(location, true)?).send().await.map_err(|_| "failed")?;
    }
    if response.status() != reqwest::StatusCode::OK || response.content_length().is_some_and(|n| n > LIMIT as u64) { return Err("failed"); }
    let (mime, extension) = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next()).and_then(format_for).ok_or("failed")?;
    let mut bytes = Vec::with_capacity(response.content_length().unwrap_or(0) as usize);
    while let Some(chunk) = response.chunk().await.map_err(|_| "failed")? {
        if bytes.len() + chunk.len() > LIMIT { return Err("failed"); }
        bytes.extend_from_slice(&chunk);
    }
    if !matches_bytes(mime, &bytes) { return Err("failed"); }
    Ok(Download { bytes, extension })
}

async fn attachment(state: &Sessions, generation: u64, conversation_id: u64, message_id: u64, attachment_id: u64) -> Result<Download> {
    if !valid_id(attachment_id) { return Err("failed"); }
    let message = history_item(state, generation, conversation_id, message_id).await?;
    let item = message["attachments"].as_array().and_then(|items| items.iter().find(|item|
        item["id"].as_u64() == Some(attachment_id) && item["message_id"].as_u64() == Some(message_id))).ok_or("failed")?;
    if item["file_size"].as_u64().is_some_and(|n| n > LIMIT as u64) { return Err("failed"); }
    let url = storage_url(item["data_url"].as_str().ok_or("failed")?, false)?;
    state.download(generation, url).await
}

#[tauri::command]
pub async fn download_attachment(state: State<'_, Sessions>, generation: u64, conversation_id: u64, message_id: u64, attachment_id: u64) -> Result<Response> {
    let file = attachment(&state, generation, conversation_id, message_id, attachment_id).await?;
    Ok(Response::new(file.bytes))
}

#[tauri::command]
pub async fn save_attachment(app: tauri::AppHandle, state: State<'_, Sessions>, generation: u64, conversation_id: u64, message_id: u64, attachment_id: u64) -> Result<String> {
    use tauri::Manager;
    let directory = app.path().download_dir().map_err(|_| "failed")?;
    let file = attachment(&state, generation, conversation_id, message_id, attachment_id).await?;
    state.save_download(generation, directory, attachment_id, file).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_save_preserves_existing_file_and_removes_canceled_write() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("anexo-7.pdf");
        std::fs::write(&existing, b"original").unwrap();
        let file = || Download { bytes: b"%PDF-1.7\n%%EOF".to_vec(), extension: ".pdf" };
        let saved = file().save(dir.path(), 7, || false).unwrap();
        assert_eq!(std::fs::read(existing).unwrap(), b"original");
        let path = dir.path().join(saved);
        assert_eq!(std::fs::read(&path).unwrap(), file().bytes);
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
        let mut upload = Upload::new(1, true, "application/pdf", LIMIT).unwrap();
        assert!(Upload::new(1, true, "application/pdf", LIMIT + 1).is_err());
        assert!(upload.append(0, &[0; CHUNK + 1]).is_err());
        upload.append(0, b"%PDF-").unwrap();
        assert!(upload.append(0, b"repeat").is_err());
        let key = upload.key.clone();
        let mut slot = Some(upload);
        assert!(consume(&mut slot, &key, 1, true).is_err());
        assert!(slot.is_none());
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
