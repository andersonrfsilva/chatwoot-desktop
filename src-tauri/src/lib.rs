mod assignment;
mod avatar;
mod edition;
#[cfg(feature = "fixed")]
mod fixed;
mod media;
mod cable;
mod conversations;
mod http;
mod messages;
mod session;
mod vault;
mod desktop;
mod update;

use tauri::{
    Url, WebviewUrl, WebviewWindowBuilder,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    webview::NewWindowResponse,
};

fn navigation_allowed(url: &Url, dev: bool) -> bool {
    let expected = if dev {
        ("http", "localhost", Some(1420))
    } else if cfg!(windows) {
        ("http", "tauri.localhost", None)
    } else {
        ("tauri", "localhost", None)
    };
    (url.scheme(), url.host_str().unwrap_or_default(), url.port()) == expected
        && url.username().is_empty()
        && url.password().is_none()
}

#[tauri::command]
fn diagnosticar_bandeja(app: tauri::AppHandle, mostrar: bool) -> Result<(), String> {
    const ID: &str = "diagnostico";
    if !mostrar {
        app.remove_tray_by_id(ID);
        return Ok(());
    }
    if app.tray_by_id(ID).is_some() {
        return Ok(());
    }
    let item = MenuItem::with_id(
        &app,
        "diagnostico-ativo",
        "Ícone de diagnóstico ativo",
        false,
        None::<&str>,
    )
    .map_err(|_| "Não foi possível preparar o menu da bandeja.")?;
    let menu = Menu::with_items(&app, &[&item])
        .map_err(|_| "Não foi possível preparar o menu da bandeja.")?;
    let icon = app
        .default_window_icon()
        .ok_or("Ícone local indisponível.")?;
    TrayIconBuilder::with_id(ID)
        .icon(icon.clone())
        .menu(&menu)
        .tooltip(format!("{} · Diagnóstico", edition::name()))
        .build(&app)
        .map_err(|_| "O sistema não criou o ícone de teste da bandeja.")?;
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| desktop::show(app)))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            edition::edition,
            edition::select_server,
            desktop::desktop_settings,
            desktop::set_autostart,
            desktop::enable_alerts,
            desktop::configure_alerts,
            desktop::quit_app,
            update::update_status,
            update::install_update,
            diagnosticar_bandeja,
            session::restore_session,
            session::login,
            session::verify_mfa,
            session::switch_account,
            session::logout,
            session::cache::checkpoint,
            session::cache::unread_notifications,
            conversations::list_conversations,
            conversations::list_inboxes,
            conversations::conversation_detail,
            conversations::contact_history,
            conversations::rename_contact,
            conversations::mark_seen,
            messages::conversation_messages,
            messages::send_message,
            messages::react_message,
            messages::delete_message,
            media::begin_upload,
            media::upload_chunk,
            media::cancel_upload,
            media::download_attachment,
            avatar::download_avatar,
            media::video::open_video,
            media::video::close_video,
            media::save_attachment,
            assignment::assignment_options,
            assignment::change_conversation,
            assignment::canned_responses,
            cable::start_cable,
            cable::stop_cable,
        ])
        .setup(|app| {
            use tauri::Manager;
            if edition::initialize(app.path().app_data_dir()?)? {
                app.manage(session::Sessions::new(app.path().app_cache_dir().ok())
                    .map_err(|_| "Não foi possível iniciar a conexão segura.")?);
            }
            app.manage(cable::Cable::default());
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title(edition::name())
                .disable_drag_drop_handler()
                .inner_size(900.0, 760.0)
                .on_navigation(|url| navigation_allowed(url, tauri::is_dev()))
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            #[cfg(target_os = "linux")]
            window.with_webview(|view| media::microphone(&view.inner()))?;
            desktop::setup(app.handle(), &window);
            update::setup(app)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("não foi possível iniciar o aplicativo")
        .run(|app, event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => desktop::show(app),
            tauri::RunEvent::ExitRequested { api, .. } if update::installing(app) => api.prevent_exit(),
            tauri::RunEvent::Exit => desktop::shutdown(app),
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn command_block(source: &str, anchor: &str) -> String {
        let (_, mut rest) = source.split_once(anchor).unwrap_or_else(|| panic!("missing {anchor}"));
        let mut block = String::new();
        loop {
            let end = rest.find([']', '/']).unwrap_or_else(|| panic!("unclosed {anchor}"));
            block.push_str(&rest[..end]);
            rest = &rest[end..];
            if rest.starts_with(']') { return block; }
            rest = if let Some(comment) = rest.strip_prefix("//") {
                comment.split_once('\n').expect("unclosed command block").1
            } else if let Some(comment) = rest.strip_prefix("/*") {
                comment.split_once("*/").expect("unclosed command comment").1
            } else {
                panic!("unknown entry in {anchor}");
            };
            block.push(' ');
        }
    }

    fn valid_command(name: &str) -> bool {
        name.starts_with(|c: char| c.is_ascii_lowercase()) &&
            name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    }

    fn command_names<'a>(label: &str, names: impl IntoIterator<Item = &'a str>) -> Result<BTreeSet<&'a str>, String> {
        let mut result = BTreeSet::new();
        for name in names {
            if !valid_command(name) {
                return Err(format!("{label}: invalid name {name:?}"));
            }
            if !result.insert(name) {
                return Err(format!("{label}: duplicate name {name}"));
            }
        }
        if result.is_empty() { return Err(format!("{label}: no commands")); }
        Ok(result)
    }

    #[test]
    fn ipc_command_parity() {
        let build = command_block(include_str!("../build.rs"), ".commands(&[");
        let handler = command_block(include_str!("lib.rs"), ".invoke_handler(tauri::generate_handler![");
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let manifest = command_names("build.rs", build.trim().split_terminator(',').map(|entry| {
            let entry = entry.trim();
            entry.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or("")
        })).unwrap();
        let entries = handler.trim().split_terminator(',').map(str::trim);
        let mut commands = Vec::new();
        for entry in entries {
            assert!(entry.split("::").all(valid_command), "invalid handler path: {entry:?}");
            commands.push(entry.rsplit("::").next().unwrap());
        }
        let allowed: Vec<_> = capability["permissions"].as_array().expect("missing permissions").iter()
            .map(|entry| entry.as_str().expect("non-string permission"))
            .filter_map(|entry| entry.strip_prefix("allow-"))
            .map(|name| name.replace('-', "_"))
            .collect();
        for (label, commands) in [
            ("generate_handler", command_names("generate_handler", commands).unwrap()),
            ("capability", command_names("capability", allowed.iter().map(String::as_str)).unwrap()),
        ] {
            assert_eq!(manifest, commands, "{label}: missing {:?}, extra {:?}",
                manifest.difference(&commands), commands.difference(&manifest));
        }
    }

    #[test]
    fn ipc_command_parity_rejects_duplicate_fixture() {
        assert_eq!(command_names("fixture", ["open", "open"]).unwrap_err(), "fixture: duplicate name open");
    }

    #[test]
    fn navigation_rejects_external_and_wrong_mode() {
        for (url, dev) in [
            (if cfg!(windows) { "http://tauri.localhost/" } else { "tauri://localhost/" }, false),
            ("http://localhost:1420/", true),
        ] {
            assert!(navigation_allowed(&Url::parse(url).unwrap(), dev), "{url}");
            assert!(
                !navigation_allowed(&Url::parse(url).unwrap(), !dev),
                "{url}"
            );
        }
        for url in [
            "https://example.invalid/",
            "http://tauri.localhost.example.invalid/",
            "http://tauri.localhost:8080/",
            "http://example.invalid@tauri.localhost/",
            "tauri://localhost.example.invalid/",
            "tauri://localhost:90/",
            "tauri://example.invalid@localhost/",
            "http://localhost:1421/",
            "http://127.0.0.1:1420/",
            "file:///tmp/index.html",
            "data:text/html,teste",
        ] {
            let url = Url::parse(url).unwrap();
            assert!(!navigation_allowed(&url, false), "{url}");
            assert!(!navigation_allowed(&url, true), "{url}");
        }
    }
}
