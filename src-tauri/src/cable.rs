#[path = "recovery.rs"]
mod recovery;

use crate::{messages::{Msg, decode_message}, session::{CableSession, Sessions, valid_id}};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tauri::ipc::Channel;
use tokio::{io::{AsyncRead, AsyncWrite}, sync::Mutex, time::{Instant, sleep_until, timeout}};
use tokio_tungstenite::{Connector, WebSocketStream, connect_async_tls_with_config, tungstenite::{Error, Message, client::IntoClientRequest, protocol::{WebSocketConfig, frame::coding::CloseCode}}};

const PROTOCOL: &str = "actioncable-v1-json";
const HANDSHAKE: Duration = Duration::from_secs(10);
const HEARTBEAT: Duration = Duration::from_secs(12);
const PRESENCE: Duration = Duration::from_secs(20);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CableEvent {
    generation: u64,
    #[serde(flatten)]
    event: Event,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Event {
    Online,
    Offline,
    Rejected,
    Refresh {
        #[serde(skip_serializing_if = "Option::is_none")]
        conversation_id: Option<u64>,
        #[serde(skip)]
        read: bool,
    },
    Message { conversation_id: u64, message: Box<Msg> },
    // The Vue side only receives the personal count, never notification content.
    Notice {
        #[serde(skip_serializing_if = "Option::is_none")]
        unread_count: Option<u64>,
        #[serde(skip)]
        notice: Option<Box<crate::desktop::Notice>>,
    },
}

type Task = (u64, tauri::async_runtime::JoinHandle<()>);

#[derive(Default)]
pub struct Cable(Mutex<Option<Task>>);

async fn cancel_task(task: &mut Option<Task>) {
    if let Some((_, worker)) = task.take() {
        worker.abort();
        let _ = worker.await;
    }
}

impl Cable {
    pub(crate) async fn shutdown(&self) {
        cancel_task(&mut *self.0.lock().await).await;
    }
}

#[tauri::command]
pub async fn start_cable(
    app: tauri::AppHandle,
    state: tauri::State<'_, Sessions>, cable: tauri::State<'_, Cable>, generation: u64,
    on_event: Channel<CableEvent>,
) -> Result<(), &'static str> {
    let mut task = cable.0.lock().await;
    let session = state.cable(generation).await?;
    cancel_task(&mut task).await;
    let worker = tauri::async_runtime::spawn(async move {
        let CableSession { account_id, user_id, pubsub_token, mut cancel } = session;
        let identifier = json!({
            "channel": "RoomChannel", "pubsub_token": pubsub_token,
            "account_id": account_id, "user_id": user_id,
        }).to_string();
        let session_cancel = cancel.clone();
        tokio::select! {
            biased;
            _ = cancel.changed() => {},
            _ = consume(account_id, &identifier, |event| {
                if session_cancel.has_changed().unwrap_or(true) { return false; }
                match &event {
                    Event::Message { message, .. } => crate::desktop::incoming(&app, generation, message, &session_cancel),
                    Event::Notice { notice: Some(notice), .. } => crate::desktop::notice(&app, generation, notice, &session_cancel),
                    Event::Refresh { conversation_id: Some(id), read: true } => crate::desktop::dismiss(&app, generation, *id),
                    _ => {}
                }
                on_event.send(CableEvent { generation, event }).is_ok()
            }) => {},
        }
    });
    *task = Some((generation, worker));
    Ok(())
}

#[tauri::command]
pub async fn stop_cable(cable: tauri::State<'_, Cable>, generation: u64) -> Result<(), &'static str> {
    let mut task = cable.0.lock().await;
    if task.as_ref().is_some_and(|(owner, _)| *owner == generation) {
        cancel_task(&mut task).await;
    }
    Ok(())
}

async fn consume(account_id: u64, identifier: &str, emit: impl FnMut(Event) -> bool) {
    #[allow(deprecated, reason = "match reqwest's Ring provider without changing the process default")]
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions().expect("ring supports TLS 1.2/1.3")
        .with_root_certificates(rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()))
        .with_no_client_auth();
    let connector = Arc::new(config);
    let authority = crate::edition::origin().strip_prefix("https://").expect("validated HTTPS origin");
    let endpoint = format!("wss://{authority}/cable");
    recovery::run(account_id, identifier, emit, || async {
        let mut request = endpoint.as_str().into_client_request().expect("validated Cable URL");
        request.headers_mut().insert("sec-websocket-protocol", PROTOCOL.parse().expect("fixed protocol"));
        let limit = Some(256 * 1024);
        let config = WebSocketConfig::default().max_message_size(limit).max_frame_size(limit);
        let connected = timeout(HANDSHAKE, connect_async_tls_with_config(
            request, Some(config), true, Some(Connector::Rustls(connector.clone())),
        )).await;
        match connected {
            Ok(Ok((socket, response))) if response.headers().get("sec-websocket-protocol").is_some_and(|p| p == PROTOCOL) => {
                Ok(socket)
            }
            Ok(Err(Error::Http(response))) if matches!(response.status().as_u16(), 401 | 403) => Err(End::Rejected),
            Ok(Ok(_)) => Err(End::Stop),
            _ => Err(End::Retry),
        }
    }).await;
}

#[derive(Debug, PartialEq, Eq)]
enum End { Retry, Stop, Rejected, Silent }

async fn drive<S: AsyncRead + AsyncWrite + Unpin>(
    mut socket: WebSocketStream<S>, account_id: u64, identifier: &str, mut emit: impl FnMut(Event) -> bool,
) -> End {
    let mut subscribed = false;
    let mut online = false;
    let mut deadline = recovery::Deadline::new(HANDSHAKE);
    let mut presence = Instant::now();
    loop {
        let incoming = tokio::select! {
            biased;
            _ = deadline.wait() => return End::Retry,
            _ = sleep_until(presence), if online => {
                let command = json!({"command": "message", "identifier": identifier, "data": "{\"action\":\"update_presence\"}"});
                if !matches!(timeout(HANDSHAKE, socket.send(Message::Text(command.to_string().into()))).await, Ok(Ok(()))) {
                    return End::Retry;
                }
                presence = Instant::now() + PRESENCE;
                continue;
            },
            incoming = socket.next() => incoming,
        };
        // A buffered ping after suspend cannot renew an expired subscription.
        if deadline.expired() { return End::Retry; }
        let text = match incoming {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Ping(_))) => {
                if !matches!(timeout(HANDSHAKE, socket.flush()).await, Ok(Ok(()))) { return End::Retry; }
                continue;
            }
            Some(Ok(Message::Pong(_))) => continue,
            Some(Ok(Message::Close(Some(frame)))) if frame.code == CloseCode::Policy => return End::Rejected,
            _ => return End::Retry,
        };
        let Ok(frame) = serde_json::from_str::<Value>(text.as_str()) else { continue };
        let ours = frame["identifier"].as_str() == Some(identifier);
        match frame["type"].as_str() {
            Some("welcome") if !subscribed => {
                let command = json!({"command": "subscribe", "identifier": identifier});
                if !matches!(timeout(HANDSHAKE, socket.send(Message::Text(command.to_string().into()))).await, Ok(Ok(()))) {
                    return End::Retry;
                }
                subscribed = true;
                deadline = recovery::Deadline::new(HANDSHAKE);
            }
            Some("confirm_subscription") if subscribed && !online && ours => {
                online = true;
                deadline = recovery::Deadline::new(HEARTBEAT);
                presence = Instant::now() + PRESENCE;
                if !emit(Event::Online) { return End::Silent; }
            }
            Some("reject_subscription") if subscribed && ours => return End::Rejected,
            Some("ping") if online && frame["message"].is_number() => deadline = recovery::Deadline::new(HEARTBEAT),
            Some("disconnect") if frame["reason"].as_str() == Some("unauthorized") => return End::Rejected,
            Some("disconnect") => return if frame["reconnect"].as_bool() == Some(false) { End::Stop } else { End::Retry },
            None if online && ours => {
                if let Some(event) = project(&frame["message"], account_id) && !emit(event) {
                    return End::Silent;
                }
            }
            _ => {},
        }
    }
}

fn positive_id(value: &Value) -> Option<u64> { value.as_u64().filter(|id| valid_id(*id)) }

fn project(message: &Value, account_id: u64) -> Option<Event> {
    let data = &message["data"];
    if positive_id(&data["account_id"]) != Some(account_id) { return None; }
    let event = message["event"].as_str()?;
    if let "notification.created" | "notification.updated" | "notification.deleted" = event {
        let unread_count = data["unread_count"].as_u64().filter(|n| *n == 0 || valid_id(*n));
        let notice = if event == "notification.created" { crate::desktop::Notice::decode(&data["notification"]).map(Box::new) } else { None };
        return Some(Event::Notice { unread_count, notice });
    }
    let conversation_id = match event {
        "message.created" | "message.updated" => positive_id(&data["conversation_id"]),
        "conversation.created" | "conversation.updated" | "conversation.status_changed" | "conversation.read" | "assignee.changed" => positive_id(&data["id"]),
        "contact.updated" => None,
        _ => return None,
    };
    // Do not apply a partial update over the existing message or infer another conversation ID.
    if event == "message.created"
        && data["content_type"].as_str() == Some("text")
        && (data["content"].is_string() || data["attachments"].as_array().is_some_and(|items| !items.is_empty()))
        && let Some(conversation_id) = conversation_id
        && let Ok(message) = decode_message(data, conversation_id)
    {
        return Some(Event::Message { conversation_id, message: Box::new(message) });
    }
    let read = event == "conversation.read" && data["unread_count"].as_u64() == Some(0);
    Some(Event::Refresh { conversation_id, read })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::duplex, time::sleep};
    use tokio_tungstenite::tungstenite::protocol::Role;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../tests/fixtures/messages.json")).unwrap()
    }

    #[test]
    fn cable_projects_only_current_account_and_keeps_partial_updates_as_refresh() {
        let fixture = fixture();
        let messages = &fixture["roomMessages"];
        let projected = project(&messages[0], 11).unwrap();
        assert_eq!(serde_json::to_value(CableEvent { generation: 3, event: projected }).unwrap(),
            json!({"kind":"refresh","generation":3,"conversationId":41}));
        assert!(project(&messages[5], 11).is_none());
        assert!(matches!(project(&messages[4], 11), Some(Event::Notice { unread_count: Some(1), notice: None })));
        let event = project(&messages[1], 11).unwrap();
        let payload = serde_json::to_value(event).unwrap();
        assert_eq!(payload["message"]["echoId"], "teste-envio-1");
        assert!(payload["message"].get("account_id").is_none());
    }

    #[test]
    fn cable_projects_personal_notifications() {
        let fixture = fixture();
        let frames = fixture["notifications"].as_array().unwrap();
        let payloads: Vec<Value> = frames.iter()
            .map(|frame| serde_json::to_value(CableEvent { generation: 3, event: project(frame, 11).unwrap() }).unwrap()).collect();
        assert_eq!(payloads, [
            json!({"kind":"notice","generation":3,"unreadCount":2}),
            json!({"kind":"notice","generation":3,"unreadCount":3}),
            json!({"kind":"notice","generation":3,"unreadCount":2}),
        ]);
        let Some(Event::Notice { notice: Some(message), .. }) = project(&frames[0], 11) else { panic!("message notice") };
        assert_ne!(frames[0]["data"]["notification"]["primary_actor_id"], json!(message.conversation_id));
        assert_eq!((message.id, message.conversation_id, message.message_id, message.created_at), (31, 41, Some(905), 30));
        let Some(Event::Notice { notice: Some(assigned), .. }) = project(&frames[1], 11) else { panic!("assignment notice") };
        assert_eq!((assigned.id, assigned.conversation_id, assigned.message_id), (32, 42, None));
        assert!(matches!(project(&frames[2], 11), Some(Event::Notice { notice: None, .. })));
        let mut other = frames[0].clone();
        other["data"]["account_id"] = json!(22);
        assert!(project(&other, 11).is_none());
    }

    #[tokio::test]
    async fn cable_waits_for_matching_confirmation_and_stops_on_rejection() {
        let fixture = fixture();
        let identifier = fixture["subscribe"]["identifier"].as_str().unwrap();
        let (client, server) = duplex(4096);
        let client = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
        let mut server = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let talk = async {
            server.send(Message::Text(fixture["welcome"].to_string().into())).await.unwrap();
            let Message::Text(subscribe) = server.next().await.unwrap().unwrap() else { panic!("subscribe text") };
            assert_eq!(serde_json::from_str::<Value>(subscribe.as_str()).unwrap(), fixture["subscribe"]);
            server.send(Message::Text(json!({"type":"confirm_subscription","identifier":"unrelated"}).to_string().into())).await.unwrap();
            let message = json!({"identifier":identifier,"message":fixture["roomMessages"][1]});
            server.send(Message::Text(message.to_string().into())).await.unwrap();
            server.send(Message::Text(fixture["confirmed"].to_string().into())).await.unwrap();
            assert!(matches!(rx.recv().await, Some(Event::Online)));
            server.send(Message::Text(fixture["rejected"].to_string().into())).await.unwrap();
        };
        let (end, ()) = timeout(Duration::from_secs(1), async {
            tokio::join!(drive(client, 11, identifier, |event| tx.send(event).is_ok()), talk)
        }).await.unwrap();
        assert_eq!(end, End::Rejected);
    }

    #[tokio::test(start_paused = true)]
    async fn cable_heartbeat_keeps_subscription_alive_then_expires() {
        let fixture = fixture();
        let identifier = fixture["subscribe"]["identifier"].as_str().unwrap();
        let (client, server) = duplex(4096);
        let client = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
        let mut server = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
        let talk = async {
            server.send(Message::Text(fixture["welcome"].to_string().into())).await.unwrap();
            server.next().await.unwrap().unwrap();
            server.send(Message::Text(fixture["confirmed"].to_string().into())).await.unwrap();
            for _ in 0..2 {
                sleep(Duration::from_secs(8)).await;
                server.send(Message::Text(fixture["ping"].to_string().into())).await.unwrap();
            }
            let Message::Text(presence) = server.next().await.unwrap().unwrap() else { panic!("presence text") };
            assert_eq!(serde_json::from_str::<Value>(presence.as_str()).unwrap(),
                json!({"command":"message","identifier":identifier,"data":"{\"action\":\"update_presence\"}"}));
            // Keep the server open: retry must come from missing heartbeat, not EOF.
            assert!(matches!(server.next().await, None | Some(Err(_))));
        };
        let start = Instant::now();
        let (end, ()) = tokio::join!(drive(client, 11, identifier, |_| true), talk);
        assert_eq!(end, End::Retry);
        assert!(start.elapsed() >= Duration::from_secs(28));
    }
}
