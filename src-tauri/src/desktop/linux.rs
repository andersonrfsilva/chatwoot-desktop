use super::TITLE;
use futures_util::StreamExt;
use std::{collections::HashMap, time::Duration};
use zbus::{Connection, Proxy, zvariant::Value};

const SERVICE: &str = "org.freedesktop.Notifications";

async fn service(connection: &Connection) -> zbus::Result<Proxy<'_>> {
    Proxy::new(connection, SERVICE, "/org/freedesktop/Notifications", SERVICE).await
}

// Freedesktop has no permission prompt; require an action-capable notification daemon.
pub(super) async fn permission() -> bool {
    let Ok(connection) = Connection::session().await else { return false };
    let Ok(proxy) = service(&connection).await else { return false };
    let caps: zbus::Result<Vec<String>> = proxy.call("GetCapabilities", &()).await;
    caps.is_ok_and(|caps| caps.iter().any(|cap| cap == "actions"))
}

pub(super) async fn notify(title: &str, text: &str, sound: bool, cancel: impl Future<Output = ()>) -> bool {
    deliver(title, text, sound, cancel).await.unwrap_or(false)
}

async fn deliver(title: &str, text: &str, sound: bool, cancel: impl Future<Output = ()>) -> zbus::Result<bool> {
    let connection = Connection::session().await?;
    let proxy = service(&connection).await?;
    let mut signals = proxy.receive_all_signals().await?;
    let mut hints = HashMap::from([("suppress-sound", Value::from(!sound))]);
    if sound { hints.insert("sound-name", Value::from("message-new-instant")); }
    let text = gtk::glib::markup_escape_text(text);
    let actions = vec!["default", "Mostrar"];
    tokio::pin!(cancel);
    tokio::select! { biased; _ = &mut cancel => return Ok(false), _ = std::future::ready(()) => {} }
    let id: u32 = proxy.call("Notify", &(TITLE, 0u32, "", title, text.as_str(), actions, hints, -1i32)).await?;
    let timeout = tokio::time::sleep(Duration::from_secs(300));
    tokio::pin!(timeout);
    let clicked = loop {
        tokio::select! {
            biased;
            _ = &mut cancel => break false,
            _ = &mut timeout => break false,
            signal = signals.next() => {
                let Some(signal) = signal else { break false };
                match signal.header().member().map(|m| m.as_str()) {
                    Some("ActionInvoked") => {
                        let (target, action): (u32, String) = signal.body().deserialize()?;
                        if target == id { break action == "default"; }
                    }
                    Some("NotificationClosed") => {
                        let (target, _): (u32, u32) = signal.body().deserialize()?;
                        if target == id { return Ok(false); }
                    }
                    _ => {}
                }
            }
        }
    };
    let _ = proxy.call::<_, _, ()>("CloseNotification", &(id,)).await;
    Ok(clicked)
}
