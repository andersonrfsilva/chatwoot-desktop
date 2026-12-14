use std::{fs, io, path::{Path, PathBuf}, sync::{OnceLock, atomic::{AtomicBool, Ordering}}};
use tauri::{AppHandle, Manager, Url};
use crate::{session::Sessions, update};

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static SERVER: OnceLock<String> = OnceLock::new();
static SELECTING: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "fixed")]
const POLICY: Option<&str> = Some(crate::fixed::ORIGIN);
#[cfg(not(feature = "fixed"))]
const POLICY: Option<&str> = None;

pub(crate) const fn name() -> &'static str {
    #[cfg(feature = "fixed")]
    { crate::fixed::NAME }
    #[cfg(not(feature = "fixed"))]
    { "Chatwoot Desktop" }
}

pub(crate) const fn fixed() -> bool { POLICY.is_some() }

pub(crate) fn data_dir() -> &'static Path { ROOT.get().expect("diretório inicializado") }

pub(crate) fn origin() -> &'static str {
    #[cfg(test)]
    { POLICY.unwrap_or("https://desk.invalid") }
    #[cfg(not(test))]
    { SERVER.get().expect("sessão sem servidor") }
}

fn normalize(input: &str) -> Option<String> {
    let (scheme, authority) = input.split_once("://")?;
    let host = authority.strip_suffix('/').unwrap_or(authority);
    if !scheme.eq_ignore_ascii_case("https") || host.is_empty() || host.ends_with(':')
        || host.contains(['/', '@', '\\', '?', '#', '%']) || host.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let url = Url::parse(input).ok()?;
    let hostname = url.host_str()?;
    if !hostname.starts_with('[') {
        if hostname.parse::<std::net::Ipv4Addr>().is_ok() && host.split(':').next()? != hostname {
            return None;
        }
        if hostname.len() > 253 || hostname.split('.').any(|label| label.is_empty() || label.len() > 63
            || label.starts_with('-') || label.ends_with('-')
            || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
            return None;
        }
    }
    (url.port() != Some(0)).then(|| url.origin().ascii_serialization())
}

fn configured(root: &Path, policy: Option<&str>) -> io::Result<Option<String>> {
    if let Some(server) = policy {
        return normalize(server).map(Some).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput));
    }
    match fs::read_to_string(root.join("server")) {
        Ok(value) => Ok(normalize(&value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn initialize(root: PathBuf) -> io::Result<bool> {
    let server = configured(&root, POLICY)?;
    ROOT.set(root).expect("inicialização única");
    if let Some(value) = server {
        SERVER.set(value).expect("origem imutável");
        return Ok(true);
    }
    Ok(false)
}

#[derive(serde::Serialize)]
pub(crate) struct Edition {
    name: &'static str,
    origin: Option<&'static str>,
    fixed: bool,
}

#[tauri::command]
pub(crate) fn edition() -> Edition {
    Edition { name: name(), origin: SERVER.get().map(String::as_str), fixed: fixed() }
}

fn save(root: &Path, server: &str) -> io::Result<()> {
    use std::io::Write;
    fs::create_dir_all(root)?;
    let tmp = root.join(format!("server-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    file.write_all(server.as_bytes())?;
    file.sync_all()?;
    fs::rename(tmp, root.join("server"))
}

#[tauri::command]
pub(crate) async fn select_server(app: AppHandle, origin: String) -> Result<(), &'static str> {
    if fixed() || update::installing(&app) { return Err("blocked"); }
    let server = normalize(&origin).ok_or("invalid")?;
    if SELECTING.swap(true, Ordering::SeqCst) { return Err("blocked"); }
    if let Some(session) = app.try_state::<Sessions>()
        && !session.can_change_server().await {
        SELECTING.store(false, Ordering::SeqCst);
        return Err("blocked");
    }
    // Restart before opening a different origin: no old worker can see the new credentials.
    save(data_dir(), &server).map_err(|_| "restart")?;
    app.request_restart();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_explicit_https_authority() {
        assert_eq!(normalize("https://Desk.invalid:443/").as_deref(), Some("https://desk.invalid"));
        assert_eq!(normalize("https://[::1]:8443").as_deref(), Some("https://[::1]:8443"));
        assert_eq!(normalize("https://127.0.0.1:443").as_deref(), Some("https://127.0.0.1"));
        assert!(normalize(&format!("https://{}.test", "a".repeat(64))).is_none());
        for input in ["http://a", "https:///b", "https://a/.", "https://a/?", "https://a#", "https://@a",
            "https://127.1", "https://0x7f000001", "https://a..test", "https://-a.test", "https://a_.test",
            "https://a:0", "https://a/b", "https://name@a", "https://a\\b", "https://a\nb", "//a"] {
            assert!(normalize(input).is_none(), "{input:?}");
        }
    }

    #[test]
    fn selection_survives_restart_but_cannot_override_fixed_policy() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(configured(root, None).unwrap().is_none());
        for server in ["https://a.invalid", "https://b.invalid", "https://a.invalid"] {
            save(root, server).unwrap();
            assert_eq!(configured(root, None).unwrap().as_deref(), Some(server));
            assert_eq!(configured(root, Some("https://fixed.invalid")).unwrap().as_deref(), Some("https://fixed.invalid"));
        }
        assert!(configured(root, Some("http://invalid")).is_err());
        save(root, "https://a.invalid/path").unwrap();
        assert!(configured(root, None).unwrap().is_none());
    }
}
