use crate::session::Sessions;
use reqwest::Url;
use serde_json::Value;
use std::{collections::VecDeque, time::Duration};
use tauri::{State, ipc::Response};
use tokio::{sync::Semaphore, time::timeout};

// Signed storage paths stay native. Only opaque session handles cross IPC.
#[derive(Default)]
pub(crate) struct Registry(VecDeque<(String, Url)>);

impl Registry {
    pub(crate) fn clear(&mut self) { self.0.clear(); }

    pub(crate) fn register(&mut self, url: Url) -> String {
        if let Some(index) = self.0.iter().position(|(_, known)| known == &url) {
            let entry = self.0.remove(index).unwrap();
            self.0.push_front(entry);
        } else {
            if self.0.len() == 512 { self.0.pop_back(); }
            self.0.push_front((uuid::Uuid::new_v4().to_string(), url));
        }
        self.0[0].0.clone()
    }

    pub(crate) fn resolve(&self, key: &str) -> Option<Url> {
        self.0.iter().find(|(handle, _)| handle == key).map(|(_, url)| url.clone())
    }
}

pub(crate) fn url(value: &Value) -> Option<Url> {
    let raw = value.as_str()?;
    if raw.is_empty() || raw.len() > 4096 || raw.contains('\\') || raw.chars().any(char::is_control) { return None; }
    let origin = Url::parse(crate::edition::origin()).ok()?;
    let url = origin.join(raw).ok()?;
    if url.origin() != origin.origin() || !url.username().is_empty() || url.password().is_some()
        || url.fragment().is_some() || url.query().is_some() { return None; }
    let path = url.path().strip_prefix("/rails/active_storage/")?;
    let signed = if let Some(rest) = path.strip_prefix("representations/redirect/") {
        let (blob, variant) = rest.split_once('/')?;
        if !token(blob) { return None; }
        variant
    } else { path.strip_prefix("blobs/redirect/")? };
    let (key, name) = signed.split_once('/')?;
    if !token(key) || name.is_empty() || name.contains('/') || !safe_escapes(name) { return None; }
    Some(url)
}

fn token(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'+' | b'%'))
        && safe_escapes(value)
}

// Allow escaped Base64 padding and filenames, not encoded separators or double encoding.
fn safe_escapes(segment: &str) -> bool {
    segment.split('%').skip(1).all(|s| {
        let byte = s.get(..2).and_then(|hex| u8::from_str_radix(hex, 16).ok());
        !matches!(byte, None | Some(b'/' | b'\\' | b'%' | 0..=31))
    })
}

#[tauri::command]
pub async fn download_avatar(state: State<'_, Sessions>, generation: u64, avatar: String) -> Result<Response, &'static str> {
    static SLOTS: Semaphore = Semaphore::const_new(4);
    let _permit = SLOTS.acquire().await.map_err(|_| "failed")?;
    let url = state.avatar_url(generation, &avatar).await?;
    let mut bytes = Vec::new();
    let extension = timeout(Duration::from_secs(10), state.download(generation, url, &mut bytes, 512 * 1024))
        .await.map_err(|_| "failed")??;
    if !matches!(extension, ".jpg" | ".png") { return Err("failed"); }
    Ok(Response::new(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn avatar_accepts_only_local_storage_images() {
        let path = "/rails/active_storage/representations/redirect/blob--abc/variant%3D--def/avatar%201.jpg";
        assert!(url(&json!(format!("{}{path}", crate::edition::origin()))).is_some());
        assert!(url(&json!("/rails/active_storage/blobs/redirect/key/avatar.png")).is_some());
        for bad in [format!("https://untrusted.invalid{path}"), format!("{path}?token=x"), format!("{path}#fragment"),
            format!("{path}/extra"), format!("{path}%2Fextra"), "/api/v1/profile".into(), "data:image/jpeg,abc".into()] {
            assert!(url(&json!(bad)).is_none());
        }
    }

    #[test]
    fn avatar_never_serializes_signed_url_and_forgets_handles() {
        let path = "/rails/active_storage/representations/redirect/secret/variant/avatar.jpg";
        let mut registry = Registry::default();
        let mut row = crate::conversations::row(&json!({"id":1,"inbox_id":2,"meta":{"sender":{"thumbnail":path}}}), false).unwrap();
        let source = row.avatar_url.clone().unwrap();
        let key = registry.register(source.clone());
        assert_eq!(key, registry.register(source.clone()));
        row.avatar = Some(key.clone());
        let payload = serde_json::to_value(row).unwrap();
        assert_eq!(payload["avatar"], key);
        assert!(!payload.to_string().contains("secret"));
        assert_eq!(registry.resolve(&key), Some(source));
        assert!(registry.resolve(path).is_none());
        registry.clear();
        assert!(registry.resolve(&key).is_none());
    }
}
