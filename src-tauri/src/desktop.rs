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
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::{HashMap, HashSet, VecDeque}, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager, State, UserAttentionType, WebviewWindow, WindowEvent,
    menu::{Menu, MenuItem}, tray::TrayIconBuilder};
use tauri_plugin_autostart::ManagerExt;
use tokio::sync::watch;

const TITLE: &str = crate::edition::name();
const TRAY: &str = "atendimento";
const GENERIC: &str = "Nova mensagem recebida";
const CHECK: &str = "Abra o aplicativo para conferir.";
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
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if let Some(window) = app.get_webview_window("main") {
                // AppIndicator creation does not prove the Linux shell displays it.
                if cfg!(target_os = "macos") && app.tray_by_id(TRAY).is_some() && window.hide().is_ok() {
                    return;
                }
                let _ = window.minimize();
            }
        }
        // macOS stops a critical request once the app is active; ask again on leaving while alerts remain unread.
        WindowEvent::Focused(false) => {
            let waiting = app.state::<Mutex<Alerts>>().lock().unwrap().waiting.len();
            if waiting > 0 { attention(&app); }
        }
        _ => {}
    });
}

// Window calls may wait for the main thread: never make them while holding the Alerts lock.
fn badge(app: &AppHandle, waiting: usize) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_badge_count((waiting > 0).then_some(waiting as i64));
    }
}

fn attention(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.request_user_attention(Some(UserAttentionType::Critical));
    }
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

#[derive(Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Source { #[default] Messages, Personal, Both }

#[derive(PartialEq)]
enum Key { Message(u64, u64), Notice(u64) }

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind { Creation, Assignment, AssignedMessage, Mention, ParticipatingMessage, SlaFirstResponse, SlaNextResponse, SlaResolution }

const KINDS: [Kind; 8] = [Kind::Creation, Kind::Assignment, Kind::AssignedMessage, Kind::Mention, Kind::ParticipatingMessage,
    Kind::SlaFirstResponse, Kind::SlaNextResponse, Kind::SlaResolution];

impl Kind {
    fn flag(&self) -> &'static str {
        match self {
            Self::Creation => "push_conversation_creation",
            Self::Assignment => "push_conversation_assignment",
            Self::AssignedMessage => "push_assigned_conversation_new_message",
            Self::Mention => "push_conversation_mention",
            Self::ParticipatingMessage => "push_participating_conversation_new_message",
            Self::SlaFirstResponse => "push_sla_missed_first_response",
            Self::SlaNextResponse => "push_sla_missed_next_response",
            Self::SlaResolution => "push_sla_missed_resolution",
        }
    }

    // Only these types carry the message as secondary_actor.
    fn message(&self) -> bool { matches!(self, Self::AssignedMessage | Self::Mention | Self::ParticipatingMessage) }

    fn title(&self, id: u64) -> String {
        match self {
            Self::AssignedMessage | Self::ParticipatingMessage => message_title(id),
            Self::Creation => format!("Nova conversa #{id}"),
            Self::Assignment => format!("Conversa #{id} atribuída a você"),
            Self::Mention => format!("Você foi mencionado na conversa #{id}"),
            Self::SlaFirstResponse | Self::SlaNextResponse | Self::SlaResolution => format!("SLA vencido na conversa #{id}"),
        }
    }

    fn fallback(&self) -> &'static str { if self.message() { GENERIC } else { CHECK } }
}

fn message_title(id: u64) -> String { format!("Nova mensagem · conversa #{id}") }

#[derive(Debug, PartialEq)]
pub(crate) struct Notice {
    pub(crate) id: u64,
    pub(crate) kind: Kind,
    pub(crate) conversation_id: u64,
    pub(crate) message_id: Option<u64>,
    pub(crate) created_at: u64,
    pub(crate) incoming: bool,
    body: String,
}

impl Notice {
    pub(crate) fn decode(v: &Value) -> Option<Self> {
        if v["primary_actor_type"].as_str() != Some("Conversation") || !v["read_at"].is_null() { return None; }
        let id = v["id"].as_u64().filter(|id| valid_id(*id))?;
        // primary_actor_id is the database ID; the API uses the display ID in primary_actor.id.
        let conversation_id = v["primary_actor"]["id"].as_u64().filter(|id| valid_id(*id))?;
        let kind = KINDS.into_iter().find(|kind| kind.flag().strip_prefix("push_") == v["notification_type"].as_str())?;
        let actor = &v["secondary_actor"];
        let message_id = actor["id"].as_u64().filter(|id| valid_id(*id) && kind.message()
            && actor["conversation_id"].as_u64() == Some(conversation_id));
        let created_at = if message_id.is_some() { actor["created_at"].as_u64() } else { v["created_at"].as_u64() }?;
        // Conversation unread_count only counts incoming messages; notes and outgoing replies also notify.
        let incoming = message_id.is_some() && actor["message_type"].as_u64() == Some(0);
        let body = v["push_message_body"].as_str().unwrap_or("").to_owned();
        Some(Self { id, kind, conversation_id, message_id, created_at, incoming, body })
    }
}

#[derive(Default)]
pub struct Alerts {
    generation: u64,
    enabled: Option<HashMap<u64, watch::Sender<()>>>,
    selected: Option<u64>,
    sound: bool,
    preview: bool,
    source: Source,
    push_flags: Option<HashSet<String>>,
    seen: VecDeque<Key>,
    // Conversations with a delivered alert not yet read (the Dock badge count), each with its latest delivery.
    waiting: HashMap<u64, u64>,
    deliveries: u64,
}

#[tauri::command]
#[allow(clippy::too_many_arguments, reason = "Tauri command arguments mirror the IPC payload")]
pub async fn configure_alerts(app: AppHandle, state: State<'_, Sessions>, alerts: State<'_, Mutex<Alerts>>,
    generation: u64, enabled: bool, sound: bool, preview: bool, source: Source, conversation_id: Option<u64>) -> Result<(), &'static str> {
    if conversation_id.is_some_and(|id| !valid_id(id)) { return Err("failed"); }
    let scope = state.alert_scope(generation).await?;
    // Reread flags when personal alerts are turned on, the source changes or the account changes.
    let loaded = {
        let alerts = alerts.lock().unwrap();
        alerts.generation == generation && alerts.enabled.is_some() && alerts.source == source && alerts.push_flags.is_some()
    };
    let flags = if enabled && source != Source::Messages && !loaded {
        Some(state.push_flags(generation).await.map_err(|_| "Não foi possível ler suas preferências de notificação do Chatwoot.")?)
    } else { None };
    let mut alerts = alerts.lock().unwrap();
    if scope.has_changed().unwrap_or(true) { return Err("stale"); }
    if alerts.generation != generation { *alerts = Alerts { generation, ..Default::default() }; }
    if let Some(flags) = flags { alerts.push_flags = Some(flags); }
    alerts.source = source;
    if enabled {
        if alerts.preview && !preview { alerts.enabled = None; }
        alerts.enabled.get_or_insert_with(HashMap::new);
    } else { alerts.enabled = None; alerts.waiting.clear(); }
    alerts.sound = sound;
    alerts.preview = preview;
    alerts.selected = conversation_id;
    let waiting = alerts.waiting.len();
    drop(alerts);
    badge(&app, waiting);
    Ok(())
}

impl Alerts {
    // Check the source before remembering the key, so a hidden message cannot block its Chatwoot notice.
    fn eligible_message(&mut self, generation: u64, msg: &Msg) -> Option<watch::Receiver<()>> {
        let key = Key::Message(msg.conversation_id, msg.id);
        if self.generation != generation || self.source == Source::Personal || msg.kind != "incoming" || self.seen.contains(&key) { return None; }
        self.subscribe(key, msg.conversation_id)
    }

    // A notice about a message shares its key, so whichever arrives second is dropped.
    fn eligible_notice(&mut self, generation: u64, n: &Notice) -> Option<watch::Receiver<()>> {
        let key = n.message_id.map_or(Key::Notice(n.id), |id| Key::Message(n.conversation_id, id));
        if self.generation != generation || self.source == Source::Messages || self.seen.contains(&key)
            || !self.push_flags.as_ref().is_some_and(|flags| flags.contains(n.kind.flag())) { return None; }
        self.subscribe(key, n.conversation_id)
    }

    fn subscribe(&mut self, key: Key, conversation_id: u64) -> Option<watch::Receiver<()>> {
        if self.seen.len() == 2048 { self.seen.pop_front(); }
        self.seen.push_back(key);
        let active = self.enabled.as_mut()?;
        active.retain(|_, tx| tx.receiver_count() != 0);
        Some(active.entry(conversation_id).or_insert_with(|| watch::channel(()).0).subscribe())
    }

    fn visible(&self, id: u64, focused: bool) -> bool { focused && self.selected == Some(id) }

    /// Returns the delivery token and the new badge count.
    fn wait(&mut self, generation: u64, id: u64) -> Option<(u64, usize)> {
        if self.generation != generation { return None; }
        self.deliveries += 1;
        self.waiting.insert(id, self.deliveries);
        Some((self.deliveries, self.waiting.len()))
    }

    /// Returns the new badge count when the conversation stopped waiting. With a token, only that
    /// delivery is cleared, so an ended delivery cannot clear a newer alert for the same conversation.
    fn forget(&mut self, generation: u64, id: u64, delivery: Option<u64>) -> Option<usize> {
        if self.generation != generation || delivery.is_some_and(|token| self.waiting.get(&id) != Some(&token)) { return None; }
        self.waiting.remove(&id).map(|_| self.waiting.len())
    }
}

pub(crate) fn dismiss(app: &AppHandle, generation: u64, id: u64) {
    let alerts = app.state::<Mutex<Alerts>>();
    let waiting = {
        let mut alerts = alerts.lock().unwrap();
        if alerts.generation == generation && let Some(active) = &mut alerts.enabled {
            active.remove(&id);
        }
        alerts.forget(generation, id, None)
    };
    if let Some(waiting) = waiting { badge(app, waiting); }
}

fn focused(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false)
        && !w.is_minimized().unwrap_or(true) && w.is_focused().unwrap_or(false))
}

fn body(preview: bool, text: &str, fallback: &str) -> String {
    if !preview || text.trim().is_empty() || text.contains("://") { return fallback.into(); }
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
    let (enabled, text) = {
        let mut alerts = alerts.lock().unwrap();
        let Some(enabled) = alerts.eligible_message(generation, msg) else { return };
        (enabled, body(alerts.preview, &msg.text, GENERIC))
    };
    let target = Open { generation, conversation_id: msg.conversation_id };
    deliver_alert(app, target, Some(msg.created_at), message_title(msg.conversation_id), text, enabled, scope);
}

pub(crate) fn notice(app: &AppHandle, generation: u64, n: &Notice, scope: &watch::Receiver<()>) {
    let alerts = app.state::<Mutex<Alerts>>();
    let (enabled, text) = {
        let mut alerts = alerts.lock().unwrap();
        let Some(enabled) = alerts.eligible_notice(generation, n) else { return };
        (enabled, body(alerts.preview, &n.body, n.kind.fallback()))
    };
    let target = Open { generation, conversation_id: n.conversation_id };
    // Only incoming messages raise unread_count; assignment, creation, SLA, private-note mentions and outgoing replies skip the check.
    deliver_alert(app, target, n.incoming.then_some(n.created_at), n.kind.title(n.conversation_id), text, enabled, scope);
}

fn deliver_alert(app: &AppHandle, target: Open, check_unread: Option<u64>, title: String, text: String,
    mut enabled: watch::Receiver<()>, scope: &watch::Receiver<()>) {
    let conversation_id = target.conversation_id;
    let mut scope = scope.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let alerts = app.state::<Mutex<Alerts>>();
        let focused_now = focused(&app);
        if alerts.lock().unwrap().visible(conversation_id, focused_now) { return; }
        let Some(detail) = target.authorized(&app, false).await else { return };
        if check_unread.is_some_and(|created| !unread(&detail, created)) { return; }
        let focused_now = focused(&app);
        let sound = {
            let alerts = alerts.lock().unwrap();
            if alerts.visible(conversation_id, focused_now) { return; }
            alerts.sound
        };
        if scope.has_changed().unwrap_or(true) || enabled.has_changed().unwrap_or(true) { return; }
        let Some((delivery, waiting)) = alerts.lock().unwrap().wait(target.generation, conversation_id) else { return };
        badge(&app, waiting);
        attention(&app);
        let cancel = async { tokio::select! { _ = scope.changed() => (), _ = enabled.changed() => () } };
        let clicked = native::notify(&title, &text, sound, cancel).await;
        // Read, signed out or alerts turned off. A timeout or click keeps the badge until the conversation is read.
        if scope.has_changed().unwrap_or(true) || enabled.has_changed().unwrap_or(true) {
            let waiting = alerts.lock().unwrap().forget(target.generation, conversation_id, Some(delivery));
            if let Some(waiting) = waiting { badge(&app, waiting); }
            return;
        }
        if clicked && target.authorized(&app, true).await.is_some()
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
        assert!(alerts.eligible_message(3, &decode(&data)).is_none());
        data["private"] = json!(true);
        assert!(alerts.eligible_message(3, &decode(&data)).is_none());
        data["message_type"] = json!(0);
        data["private"] = json!(false);
        let msg = decode(&data);
        assert!(alerts.eligible_message(2, &msg).is_none());
        let active = alerts.eligible_message(3, &msg).unwrap();
        assert!(alerts.eligible_message(3, &msg).is_none());
        assert!(alerts.visible(2, true));
        assert!(!alerts.visible(2, false));
        assert!(!alerts.visible(3, true));
        alerts.enabled = None;
        assert!(active.has_changed().is_err());
    }

    #[test]
    fn desktop_badge_counts_unread_conversations_of_the_current_session() {
        let mut alerts = Alerts { generation: 3, ..Default::default() };
        assert_eq!(alerts.wait(2, 41), None);
        let (old, _) = alerts.wait(3, 41).unwrap();
        assert_eq!(alerts.wait(3, 42).map(|(_, n)| n), Some(2));
        assert_eq!(alerts.forget(2, 41, None), None);
        assert_eq!(alerts.forget(3, 99, None), None);
        // Dismiss, then a replacement alert arrives before the old delivery task exits.
        assert_eq!(alerts.forget(3, 41, None), Some(1));
        let (new, _) = alerts.wait(3, 41).unwrap();
        assert_eq!(alerts.forget(3, 41, Some(old)), None);
        assert_eq!(alerts.waiting.len(), 2);
        assert_eq!(alerts.forget(3, 41, Some(new)), Some(1));
        assert_eq!(alerts.forget(3, 42, None), Some(0));
    }

    #[test]
    fn desktop_privacy_and_remote_read() {
        assert_eq!(body(false, "segredo", GENERIC), GENERIC);
        assert_eq!(body(false, "Ana: segredo", CHECK), CHECK);
        assert_eq!(body(true, "Ana: veja https://exemplo.invalid", CHECK), CHECK);
        assert_eq!(body(true, "olá\n", GENERIC), "olá");
        assert!(!unread(&json!({"unread_count": 0}), 4));
        assert!(!unread(&json!({"unread_count": 1, "agent_last_seen_at": 4}), 4));
        assert!(unread(&json!({"unread_count": 1, "agent_last_seen_at": 3}), 4));
    }

    fn notification(kind: &str, conversation: u64, message_conversation: u64) -> Value {
        json!({
            "id": 31, "notification_type": kind, "primary_actor_type": "Conversation", "primary_actor_id": 9041,
            "primary_actor": {"id": conversation}, "read_at": null, "created_at": 31, "push_message_body": "Pessoa Teste: olá",
            "secondary_actor": {"id": 905, "conversation_id": message_conversation, "created_at": 30, "message_type": 0, "private": false},
        })
    }

    #[test]
    fn desktop_notice_unread_check_only_for_incoming() {
        let mut mention = notification("conversation_mention", 41, 41);
        mention["secondary_actor"]["message_type"] = json!(1);
        mention["secondary_actor"]["private"] = json!(true);
        let mention = Notice::decode(&mention).unwrap();
        assert_eq!((mention.message_id, mention.incoming), (Some(905), false));
        let assigned = Notice::decode(&notification("assigned_conversation_new_message", 41, 41)).unwrap();
        assert_eq!((assigned.message_id, assigned.incoming), (Some(905), true));
        let mut reply = notification("assigned_conversation_new_message", 41, 41);
        reply["secondary_actor"]["message_type"] = json!(1);
        assert!(!Notice::decode(&reply).unwrap().incoming);
        assert!(!Notice::decode(&notification("conversation_assignment", 41, 41)).unwrap().incoming);
    }

    fn incoming_msg(conversation: u64, id: u64) -> Msg {
        crate::messages::decode_message(&json!({"id": id, "conversation_id": conversation, "message_type": 0,
            "content": "olá", "private": false, "created_at": 30}), conversation).unwrap()
    }

    fn personal(source: Source, flags: &[&str]) -> Alerts {
        Alerts { generation: 3, enabled: Some(HashMap::new()), source,
            push_flags: Some(flags.iter().map(|f| f.to_string()).collect()), ..Default::default() }
    }

    #[test]
    fn desktop_notice_respects_push_flags_and_source() {
        let assigned = Notice::decode(&notification("conversation_assignment", 41, 41)).unwrap();
        assert_eq!((assigned.message_id, assigned.created_at), (None, 31));
        assert_eq!(assigned.kind.title(41), "Conversa #41 atribuída a você");
        assert!(personal(Source::Both, &["push_conversation_mention"]).eligible_notice(3, &assigned).is_none());
        assert!(personal(Source::Messages, &["push_conversation_assignment"]).eligible_notice(3, &assigned).is_none());
        let mut alerts = personal(Source::Personal, &["push_conversation_assignment"]);
        assert!(alerts.eligible_notice(2, &assigned).is_none());
        assert!(alerts.eligible_notice(3, &assigned).is_some());
        assert!(alerts.eligible_notice(3, &assigned).is_none());
        assert!(alerts.eligible_message(3, &incoming_msg(42, 906)).is_none());
        let mut unloaded = Alerts { generation: 3, enabled: Some(HashMap::new()), source: Source::Both, ..Default::default() };
        assert!(unloaded.eligible_notice(3, &assigned).is_none());
    }

    #[test]
    fn desktop_dedups_message_and_notice_both_orders() {
        let flags = ["push_assigned_conversation_new_message"];
        let notice = Notice::decode(&notification("assigned_conversation_new_message", 41, 41)).unwrap();
        assert_eq!((notice.conversation_id, notice.message_id, notice.created_at), (41, Some(905), 30));
        assert_eq!(notice.kind.title(41), "Nova mensagem · conversa #41");
        let mut alerts = personal(Source::Both, &flags);
        assert!(alerts.eligible_message(3, &incoming_msg(41, 905)).is_some());
        assert!(alerts.eligible_notice(3, &notice).is_none());
        let mut alerts = personal(Source::Both, &flags);
        assert!(alerts.eligible_notice(3, &notice).is_some());
        assert!(alerts.eligible_message(3, &incoming_msg(41, 905)).is_none());
        assert!(alerts.eligible_message(3, &incoming_msg(41, 907)).is_some());
    }

    #[test]
    fn desktop_personal_only_does_not_consume_message_key() {
        let notice = Notice::decode(&notification("participating_conversation_new_message", 41, 41)).unwrap();
        let mut alerts = personal(Source::Personal, &["push_participating_conversation_new_message"]);
        assert!(alerts.eligible_message(3, &incoming_msg(41, 905)).is_none());
        assert!(alerts.eligible_notice(3, &notice).is_some());
    }

    #[test]
    fn desktop_notice_decode_rejects_unsafe() {
        assert!(Notice::decode(&notification("conversation_unknown", 41, 41)).is_none());
        assert!(Notice::decode(&notification("voice_call_missed", 41, 41)).is_none());
        let mut read = notification("conversation_mention", 41, 41);
        read["read_at"] = json!(32);
        assert!(Notice::decode(&read).is_none());
        let mut missing = notification("conversation_mention", 41, 41);
        missing["primary_actor"] = json!({});
        assert!(Notice::decode(&missing).is_none());
        let mut contact = notification("conversation_mention", 41, 41);
        contact["primary_actor_type"] = json!("Contact");
        assert!(Notice::decode(&contact).is_none());
        let other = Notice::decode(&notification("conversation_mention", 41, 42)).unwrap();
        assert_eq!((other.conversation_id, other.message_id, other.created_at), (41, None, 31));
        assert_eq!(other.kind.fallback(), GENERIC);
        let sla = Notice::decode(&notification("sla_missed_resolution", 41, 41)).unwrap();
        assert_eq!((sla.message_id, sla.kind.title(41).as_str(), sla.kind.fallback()), (None, "SLA vencido na conversa #41", CHECK));
    }
}
