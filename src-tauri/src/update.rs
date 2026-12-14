use base64::{Engine, engine::general_purpose::STANDARD};
use semver::Version;
use serde::Serialize;
use std::{sync::Mutex, time::Duration};
use tauri::{
    AppHandle, Emitter, Manager, Url,
    utils::{config::BundleType, platform::bundle_type},
};
use tauri_plugin_updater::{Config, Update, UpdaterExt};

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Disabled,
    Managed,
    Checking,
    Current,
    Available,
    Installing,
    Installed,
    Error,
}

#[derive(Clone, Serialize)]
pub(crate) struct Status {
    state: Phase,
    version: Option<String>,
}

pub(crate) struct Updates {
    status: Status,
    pending: Option<Update>,
}

pub(crate) fn installing(app: &AppHandle) -> bool {
    app.try_state::<Mutex<Updates>>()
        .is_some_and(|updates| updates.lock().unwrap().status.state == Phase::Installing)
}

fn eligible(bundle: Option<BundleType>, packaged: bool) -> Phase {
    match bundle {
        Some(BundleType::Deb | BundleType::Rpm) => Phase::Managed,
        Some(BundleType::AppImage | BundleType::App) if packaged => Phase::Checking,
        _ => Phase::Disabled,
    }
}
#[cfg(target_os = "linux")]
fn packaged(app: &tauri::App) -> bool {
    app.env().appimage.is_some_and(|file| {
        let path = std::path::Path::new(&file);
        path.is_absolute() && path.is_file()
    })
}

// Windows builds have no signed update channel.
#[cfg(windows)]
fn packaged(_: &tauri::App) -> bool { false }

#[cfg(target_os = "macos")]
fn packaged(_: &tauri::App) -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        exe.parent().is_some_and(|p| p.ends_with("Contents/MacOS"))
            && exe.ancestors().nth(3).and_then(|p| p.extension()).is_some_and(|ext| ext == "app")
    })
}

fn secure(url: &Url) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
}

fn channel(config: &Config) -> Option<&Url> {
    let [endpoint] = config.endpoints.as_slice() else { return None };
    if !secure(endpoint)
        || !config.require_signed_version
        || config.allow_downgrades
        || config.dangerous_insecure_transport_protocol
        || config.dangerous_accept_invalid_certs
        || config.dangerous_accept_invalid_hostnames
    {
        return None;
    }
    let key = STANDARD.decode(&config.pubkey).ok()?;
    minisign_verify::PublicKey::decode(std::str::from_utf8(&key).ok()?).ok()?;
    Some(endpoint)
}

fn newer(current: &Version, release: &Version) -> bool {
    release.cmp_precedence(current).is_gt()
}

pub(crate) fn setup(app: &tauri::App) -> tauri::Result<()> {
    let mut state = eligible(bundle_type(), packaged(app));
    let mut endpoint = None;
    if state == Phase::Checking {
        if let Some(raw) = app.config().plugins.0.get("updater") {
            endpoint = serde_json::from_value::<Config>(raw.clone())
                .ok()
                .and_then(|config| channel(&config).cloned());
            if endpoint.is_some() {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            } else {
                state = Phase::Error;
            }
        } else {
            state = Phase::Disabled;
        }
    }
    app.manage(Mutex::new(Updates {
        status: Status { state, version: None },
        pending: None,
    }));
    if let Some(endpoint) = endpoint {
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let result = check(&handle, &endpoint).await;
                let state = match &result {
                    Ok(Some(_)) => Phase::Available,
                    Ok(None) => Phase::Current,
                    Err(_) => Phase::Error,
                };
                publish(&handle, state, result.ok().flatten());
                if state == Phase::Available {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
            }
        });
    }
    Ok(())
}

async fn check(app: &AppHandle, endpoint: &Url) -> Result<Option<Update>, ()> {
    let updater = app.updater_builder()
        .version_comparator(|current, release| newer(&current, &release.version))
        .configure_client(|client| client.https_only(true).timeout(Duration::from_secs(300)))
        .build()
        .map_err(|_| ())?;
    let update = tokio::time::timeout(Duration::from_secs(20), updater.check())
        .await.map_err(|_| ())?.map_err(|_| ())?;
    if let Some(candidate) = &update
        && (!secure(&candidate.download_url)
            || candidate.download_url.origin() != endpoint.origin()
            || candidate.signature.trim().is_empty())
    {
        return Err(());
    }
    Ok(update)
}

fn publish(app: &AppHandle, state: Phase, pending: Option<Update>) {
    let status = Status { state, version: pending.as_ref().map(|u| u.version.clone()) };
    *app.state::<Mutex<Updates>>().lock().unwrap() = Updates { status: status.clone(), pending };
    let _ = app.emit("update-status", status);
}

#[tauri::command]
pub(crate) fn update_status(updates: tauri::State<'_, Mutex<Updates>>) -> Status {
    updates.lock().unwrap().status.clone()
}

impl Updates {
    fn begin(&mut self, busy: bool) -> Result<Update, &'static str> {
        if busy {
            return Err("Conclua os rascunhos, gravações e envios antes de atualizar.");
        }
        let update = self.pending.take().ok_or("Não há atualização disponível.")?;
        self.status.state = Phase::Installing;
        Ok(update)
    }
}

#[tauri::command]
pub(crate) async fn install_update(app: AppHandle, busy: bool) -> Result<(), &'static str> {
    let updates = app.state::<Mutex<Updates>>();
    let update = updates.lock().unwrap().begin(busy)?;
    let _ = app.emit("update-status", update_status(updates));
    // Não reiniciar: somente o atendente decide quando encerrar a sessão de trabalho.
    if update.download_and_install(|_, _| {}, || {}).await.is_err() {
        publish(&app, Phase::Error, None);
        return Err("Falha ao baixar, validar ou instalar a atualização. Reabra o aplicativo para tentar novamente.");
    }
    publish(&app, Phase::Installed, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Vetor público de teste de tauri-plugin-updater 2.14.1 (payload "test", versão 2.0.0).
    const KEY: &str = "untrusted comment: minisign public key: A49EF4746FA6E6D7\nRWTX5qZvdPSepDGWg2bz8n6ArQnBMwgQK1geVosorcbLzcunD+KJ+cYe";
    const SIGNATURE: &str = "untrusted comment: signature from tauri secret key\nRUTX5qZvdPSepPF2zsjvP/L/TQtBLRnWRvaq+4omK1UEugtQp/USrGiI1v762sDy3id3aor7bRC9ETyeot6lMHHrWoZ5hjUM1Qc=\ntrusted comment: timestamp:1791649051\tfile:payload\tversion:2.0.0\nDDq2CLOEl5cQmC2eJRHlnZPVViOZsu1CjpPKQoei4A/XBfkDqGO0B+QMrcrHgEQ5qV3mne75tdFWhJpqUXh9AA==";

    #[test]
    fn package_manager_and_unbundled_apps_never_check() {
        for package in [BundleType::Deb, BundleType::Rpm] {
            assert!(eligible(Some(package), true) == Phase::Managed);
        }
        assert!(eligible(None, true) == Phase::Disabled);
        for bundle in [BundleType::App, BundleType::AppImage] {
            assert!(eligible(Some(bundle.clone()), false) == Phase::Disabled);
            assert!(eligible(Some(bundle), true) == Phase::Checking);
        }
    }

    #[test]
    fn only_a_secure_channel_with_signed_versions_can_check() {
        let mut config = Config {
            endpoints: vec!["https://example.invalid/releases".parse().unwrap()],
            pubkey: STANDARD.encode(KEY),
            ..Default::default()
        };
        assert!(channel(&config).is_none());
        config.require_signed_version = true;
        assert!(channel(&config).is_some());
        config.dangerous_accept_invalid_certs = true;
        assert!(channel(&config).is_none());
        config.dangerous_accept_invalid_certs = false;
        config.endpoints[0].set_scheme("http").unwrap();
        assert!(channel(&config).is_none());
        config.endpoints[0].set_scheme("https").unwrap();
        config.pubkey = STANDARD.encode("invalid");
        assert!(channel(&config).is_none());
    }

    #[test]
    fn no_downgrade_or_rebuild() {
        let current = Version::new(2, 0, 0);
        for v in ["1.9.9", "2.0.0-rc.1", "2.0.0", "2.0.0+rev2"] {
            assert!(!newer(&current, &v.parse().unwrap()));
        }
        assert!(newer(&current, &Version::new(2, 0, 1)));
    }

    #[test]
    fn busy_defers_once_and_signed_bytes_must_match_the_announced_version() {
        use tauri::test::{mock_builder, mock_context, noop_assets};
        let mut context = mock_context(noop_assets());
        context.config_mut().plugins.0.insert("updater".into(), json!({
            "endpoints": ["https://example.invalid/releases"],
            "requireSignedVersion": true,
            "pubkey": STANDARD.encode(KEY)
        }));
        let app = mock_builder().build(context).unwrap();
        app.handle().plugin(tauri_plugin_updater::Builder::new().build()).unwrap();
        let updater = app.updater_builder()
            .configure_client(|_| panic!("unexpected network"))
            .build().unwrap();
        let release = updater.restore_update(json!({
            "version": "2.0.0", "url": "https://example.invalid/app", "signature": STANDARD.encode(SIGNATURE)
        })).unwrap();
        let mut updates = Updates {
            status: Status { state: Phase::Available, version: Some("2.0.0".into()) },
            pending: release,
        };
        assert!(updates.begin(true).is_err());
        let mut candidate = updates.begin(false).unwrap();
        assert!(updates.begin(false).is_err());
        candidate.verify(b"test").unwrap();
        assert!(candidate.verify(b"tampered").is_err());
        candidate.version = "3.0.0".into();
        assert!(candidate.verify(b"test").is_err());
    }
}
