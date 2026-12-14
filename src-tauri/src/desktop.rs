#[cfg(target_os = "linux")]
#[path = "desktop/linux.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "desktop/macos.rs"]
mod native;
#[cfg(target_os = "windows")]
#[path = "desktop/windows.rs"]
mod native;

use crate::{cable::Cable, conversations::detail_body, messages::Msg, session::{Sessions, valid_id}};
use serde::Serialize;
use std::{collections::{HashMap, VecDeque}, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent,
    menu::{Menu, MenuItem}, tray::TrayIconBuilder};
use tauri_plugin_autostart::ManagerExt;
use tokio::sync::watch;

const TITLE: &str = crate::edition::name();
const TRAY: &str = "atendimento";
const GENERIC: &str = "Nova mensagem recebida";
const DENIED: &str = "Alertas com ação indisponíveis. Confira as permissões do sistema.";

pub(crate) fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        #[cfg(target_os = "macos")]
        let _ = app.show();
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let Some(icon) = app.default_window_icon() else { return Ok(()) };
    let open = MenuItem::with_id(app, "mostrar", "Mostrar", true, None::<&str>)?;
    let count = MenuItem::with_id(app, "total", "Total de mensagens não lidas indisponível", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "sair", "Sair", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &count, &quit])?;
    TrayIconBuilder::with_id(TRAY).icon(icon.clone()).tooltip(TITLE).menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "mostrar" => show(app),
            "sair" => app.exit(0),
            _ => {}
        }).build(app)?;
    Ok(())
}

pub(crate) fn setup(app: &AppHandle, window: &WebviewWindow) {
    app.manage(Mutex::new(Alerts::default()));
    let _ = tray(app);
    #[cfg(target_os = "macos")]
    native::setup();
    #[cfg(target_os = "windows")]
    native::setup(&app.config().identifier);
    let app = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            if let Some(window) = app.get_webview_window("main") {
                // AppIndicator creation does not prove the Linux shell displays it.
                if cfg!(target_os = "macos") && app.tray_by_id(TRAY).is_some() && window.hide().is_ok() {
                    return;
                }
                let _ = window.minimize();
            }
        }
    });
}

pub(crate) fn shutdown(app: &AppHandle) {
    if let Some(alerts) = app.try_state::<Mutex<Alerts>>() {
        alerts.lock().unwrap().enabled = None;
    }
    if let Some(cable) = app.try_state::<Cable>() {
        tauri::async_runtime::block_on(cable.shutdown());
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    native::clear();
}

#[tauri::command]
pub fn quit_app(app: AppHandle) { app.exit(0); }

#[derive(Serialize)]
pub struct Settings { autostart: Option<bool>, tray: bool }

#[tauri::command]
pub async fn desktop_settings(app: AppHandle) -> Settings {
    Settings { autostart: app.autolaunch().is_enabled().ok(), tray: cfg!(target_os = "macos") && app.tray_by_id(TRAY).is_some() }
}

#[tauri::command]
pub async fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), &'static str> {
    let manager = app.autolaunch();
    let result = if enabled { manager.enable() } else { manager.disable() };
    if result.is_ok() && manager.is_enabled().ok() == Some(enabled) { Ok(()) }
    else { Err("Não foi possível alterar o início automático.") }
}

#[tauri::command]
pub async fn enable_alerts() -> Result<(), &'static str> {
    if native::permission().await { Ok(()) } else { Err(DENIED) }
}

#[derive(Default)]
pub struct Alerts {
    generation: u64,
    enabled: Option<HashMap<u64, watch::Sender<()>>>,
    selected: Option<u64>,
    sound: bool,
    preview: bool,
    seen: VecDeque<(u64, u64)>,
}

#[tauri::command]
pub async fn configure_alerts(state: State<'_, Sessions>, alerts: State<'_, Mutex<Alerts>>,
    generation: u64, enabled: bool, sound: bool, preview: bool, conversation_id: Option<u64>) -> Result<(), &'static str> {
    if conversation_id.is_some_and(|id| !valid_id(id)) { return Err("failed"); }
    let scope = state.alert_scope(generation).await?;
    let mut alerts = alerts.lock().unwrap();
    if scope.has_changed().unwrap_or(true) { return Err("stale"); }
    if alerts.generation != generation { *alerts = Alerts { generation, ..Default::default() }; }
    if enabled {
        if alerts.preview && !preview { alerts.enabled = None; }
        alerts.enabled.get_or_insert_with(HashMap::new);
    } else { alerts.enabled = None; }
    alerts.sound = sound;
    alerts.preview = preview;
    alerts.selected = conversation_id;
    Ok(())
}

impl Alerts {
    fn eligible(&mut self, generation: u64, msg: &Msg) -> Option<watch::Receiver<()>> {
        let key = (msg.conversation_id, msg.id);
        if self.generation != generation || msg.kind != "incoming" || self.seen.contains(&key) { return None; }
        if self.seen.len() == 2048 { self.seen.pop_front(); }
        self.seen.push_back(key);
        let active = self.enabled.as_mut()?;
        active.retain(|_, tx| tx.receiver_count() != 0);
        Some(active.entry(msg.conversation_id).or_insert_with(|| watch::channel(()).0).subscribe())
    }

    fn visible(&self, id: u64, focused: bool) -> bool { focused && self.selected == Some(id) }
}

pub(crate) fn dismiss(app: &AppHandle, generation: u64, id: u64) {
    let alerts = app.state::<Mutex<Alerts>>();
    let mut alerts = alerts.lock().unwrap();
    if alerts.generation == generation && let Some(active) = &mut alerts.enabled {
        active.remove(&id);
    }
}

fn focused(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false)
        && !w.is_minimized().unwrap_or(true) && w.is_focused().unwrap_or(false))
}

fn body(preview: bool, text: &str) -> String {
    if !preview || text.trim().is_empty() || text.contains("://") { return GENERIC.into(); }
    text.chars().filter(|c| !c.is_control()).take(120).collect()
}

fn unread(detail: &serde_json::Value, created: u64) -> bool {
    detail["unread_count"].as_u64().is_some_and(|n| n > 0)
        && detail["agent_last_seen_at"].as_u64().is_none_or(|seen| seen < created)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Open { generation: u64, conversation_id: u64 }

impl Open {
    async fn authorized(&self, app: &AppHandle, click: bool) -> Option<serde_json::Value> {
        let state = app.state::<Sessions>();
        let result = async {
            if click { state.validate_alert(self.generation).await?; }
            detail_body(&state, self.generation, self.conversation_id).await
        }.await;
        match result {
            Ok(detail) => return Some(detail),
            Err("session") => {
                let _ = app.emit_to("main", "desktop-session", serde_json::json!({"generation": self.generation}));
            }
            Err("forbidden") => {
                dismiss(app, self.generation, self.conversation_id);
                let _ = app.emit_to("main", "desktop-forbidden", self);
            }
            Err(_) => {}
        }
        None
    }
}

pub(crate) fn incoming(app: &AppHandle, generation: u64, msg: &Msg, scope: &watch::Receiver<()>) {
    let alerts = app.state::<Mutex<Alerts>>();
    let (mut enabled, text) = {
        let mut alerts = alerts.lock().unwrap();
        let Some(enabled) = alerts.eligible(generation, msg) else { return };
        (enabled, body(alerts.preview, &msg.text))
    };
    let (conversation_id, created) = (msg.conversation_id, msg.created_at);
    let mut scope = scope.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let target = Open { generation, conversation_id };
        let alerts = app.state::<Mutex<Alerts>>();
        let focused_now = focused(&app);
        if alerts.lock().unwrap().visible(conversation_id, focused_now) { return; }
        let Some(detail) = target.authorized(&app, false).await else { return };
        if !unread(&detail, created) { return; }
        let focused_now = focused(&app);
        let sound = {
            let alerts = alerts.lock().unwrap();
            if alerts.visible(conversation_id, focused_now) { return; }
            alerts.sound
        };
        if scope.has_changed().unwrap_or(true) || enabled.has_changed().unwrap_or(true) { return; }
        let cancel = async { tokio::select! { _ = scope.changed() => (), _ = enabled.changed() => () } };
        if native::notify(&text, sound, cancel).await && target.authorized(&app, true).await.is_some()
            && !scope.has_changed().unwrap_or(true) && !enabled.has_changed().unwrap_or(true) {
            show(&app);
            let _ = app.emit_to("main", "desktop-open", target);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn desktop_filters_scope_own_notes_replays_and_focus() {
        let mut alerts = Alerts { generation: 3, enabled: Some(HashMap::new()), selected: Some(2), ..Default::default() };
        let mut data = json!({"id": 7, "conversation_id": 2, "message_type": 1, "content": "teste", "private": false, "created_at": 4});
        let decode = |v: &serde_json::Value| crate::messages::decode_message(v, 2).unwrap();
        assert!(alerts.eligible(3, &decode(&data)).is_none());
        data["private"] = json!(true);
        assert!(alerts.eligible(3, &decode(&data)).is_none());
        data["message_type"] = json!(0);
        data["private"] = json!(false);
        let msg = decode(&data);
        assert!(alerts.eligible(2, &msg).is_none());
        let active = alerts.eligible(3, &msg).unwrap();
        assert!(alerts.eligible(3, &msg).is_none());
        assert!(alerts.visible(2, true));
        assert!(!alerts.visible(2, false));
        assert!(!alerts.visible(3, true));
        alerts.enabled = None;
        assert!(active.has_changed().is_err());
    }

    #[test]
    fn desktop_privacy_and_remote_read() {
        assert_eq!(body(false, "segredo"), GENERIC);
        assert_eq!(body(true, "olá\n"), "olá");
        assert!(!unread(&json!({"unread_count": 0}), 4));
        assert!(!unread(&json!({"unread_count": 1, "agent_last_seen_at": 4}), 4));
        assert!(unread(&json!({"unread_count": 1, "agent_last_seen_at": 3}), 4));
    }
}
