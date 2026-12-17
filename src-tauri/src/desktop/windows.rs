use super::TITLE;
use std::{sync::{OnceLock, atomic::{AtomicU64, Ordering}}, time::{Duration, SystemTime, UNIX_EPOCH}};
use tokio::sync::mpsc;
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::{DateTime, IReference, PropertyValue, TypedEventHandler},
    UI::Notifications::{NotificationMirroring, NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotifier},
    Win32::Foundation::ERROR_NOT_FOUND,
    Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED},
    Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID,
    core::{HSTRING, Interface, Result, h},
};

const TTL: Duration = Duration::from_secs(300);
static APP_ID: OnceLock<HSTRING> = OnceLock::new();
static REGISTRATION: OnceLock<Result<()>> = OnceLock::new();

// A task can resume on another worker. Keep each apartment on its own thread.
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { RoUninitialize() } }
}

fn initialize() -> Result<()> {
    thread_local! {
        static APARTMENT: Result<Apartment> = unsafe {
            // Tauri's UI thread already uses STA, unlike runtime workers.
            RoInitialize(RO_INIT_MULTITHREADED).or_else(|_| RoInitialize(RO_INIT_SINGLETHREADED)).map(|_| Apartment)
        };
    }
    APARTMENT.with(|result| result.as_ref().map(|_| ()).map_err(Clone::clone))
}

fn identity_key(id: &HSTRING) -> HSTRING {
    format!(r"Software\Classes\AppUserModelId\{id}").into()
}

fn register(id: &HSTRING) -> Result<()> {
    let name = HSTRING::from(TITLE);
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(id)?;
        // HSTRING is UTF-16 with a trailing NUL excluded from len().
        RegSetKeyValueW(HKEY_CURRENT_USER, &identity_key(id), h!("DisplayName"), REG_SZ.0,
            Some(name.as_ptr().cast()), ((name.len() + 1) * 2) as u32).ok()
    }
}

pub(super) fn setup(identifier: &str) {
    let id = APP_ID.get_or_init(|| identifier.into());
    REGISTRATION.get_or_init(|| register(id));
    clear();
}

pub(super) fn clear() {
    if let Some(id) = APP_ID.get() && initialize().is_ok() && let Ok(history) = ToastNotificationManager::History() {
        let _ = history.ClearWithId(id);
    }
}

fn enabled_notifier() -> Result<Option<ToastNotifier>> {
    REGISTRATION.get().expect("desktop setup").clone()?;
    initialize()?;
    let id = APP_ID.get().expect("desktop setup");
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(id)?;
    let setting = match notifier.Setting() {
        // Like ToastNotifierCompat, prime an unpackaged sender before its first Setting query.
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => {
            let probe = make_toast(TITLE, "Notificações", false, Duration::from_secs(15))?;
            probe.SetSuppressPopup(true)?;
            probe.SetGroup(h!("registration"))?;
            probe.SetTag(h!("initial"))?;
            notifier.Show(&probe)?;
            ToastNotificationManager::History()?.RemoveGroupedTagWithId(h!("initial"), h!("registration"), id)?;
            notifier.Setting()?
        }
        other => other?,
    };
    Ok((setting == NotificationSetting::Enabled).then_some(notifier))
}

pub(super) async fn permission() -> bool {
    matches!(enabled_notifier(), Ok(Some(_)))
}

fn content(title: &str, text: &str, sound: bool) -> Result<XmlDocument> {
    let xml = XmlDocument::new()?;
    xml.LoadXml(h!("<toast><visual><binding template=\"ToastGeneric\"><text/><text/></binding></visual></toast>"))?;
    let nodes = xml.GetElementsByTagName(h!("text"))?;
    nodes.Item(0)?.SetInnerText(&title.into())?;
    nodes.Item(1)?.SetInnerText(&text.into())?;
    if !sound {
        let audio = xml.CreateElement(h!("audio"))?;
        audio.SetAttribute(h!("silent"), h!("true"))?;
        xml.DocumentElement()?.AppendChild(&audio)?;
    }
    Ok(xml)
}

pub(super) async fn notify(title: &str, text: &str, sound: bool, cancel: impl Future<Output = ()>) -> bool {
    deliver(title, text, sound, cancel).await.unwrap_or(false)
}

fn make_toast(title: &str, text: &str, sound: bool, ttl: Duration) -> Result<ToastNotification> {
    let toast = ToastNotification::CreateToastNotification(&content(title, text, sound)?)?;
    toast.SetNotificationMirroring(NotificationMirroring::Disabled)?;
    // WinRT ticks are 100 ns since 1601. Expire even if the process terminates.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let ticks = 116_444_736_000_000_000 + ((now + ttl).as_nanos() / 100) as i64;
    let expiry = DateTime { UniversalTime: ticks };
    toast.SetExpirationTime(&PropertyValue::CreateDateTime(expiry)?.cast::<IReference<DateTime>>()?)?;
    Ok(toast)
}

async fn deliver(title: &str, text: &str, sound: bool, cancel: impl Future<Output = ()>) -> Result<bool> {
    let Some(notifier) = enabled_notifier()? else { return Ok(false); };
    let toast = make_toast(title, text, sound, TTL)?;
    // Opaque tags let cancellation also remove a banner already in Action Center.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tag = HSTRING::from(format!("{:x}", NEXT.fetch_add(1, Ordering::Relaxed)));
    let group = h!("messages");
    toast.SetGroup(group)?;
    toast.SetTag(&tag)?;

    let (tx, mut rx) = mpsc::channel(1);
    let click = tx.clone();
    let close = tx.clone();
    let activated = toast.Activated(&TypedEventHandler::new(move |_, _| { let _ = click.try_send(true); Ok(()) }))?;
    let dismissed = toast.Dismissed(&TypedEventHandler::new(move |_, _| { let _ = close.try_send(false); Ok(()) }))?;
    let failed = toast.Failed(&TypedEventHandler::new(move |_, _| { let _ = tx.try_send(false); Ok(()) }))?;
    tokio::pin!(cancel);
    tokio::select! { biased; _ = &mut cancel => return Ok(false), _ = std::future::ready(()) => {} }
    notifier.Show(&toast)?;
    let clicked = tokio::select! {
        biased;
        _ = &mut cancel => false,
        _ = tokio::time::sleep(TTL) => false,
        event = rx.recv() => event == Some(true),
    };
    initialize()?;
    let _ = toast.RemoveActivated(activated);
    let _ = toast.RemoveDismissed(dismissed);
    let _ = toast.RemoveFailed(failed);
    let _ = notifier.Hide(&toast);
    if let Ok(history) = ToastNotificationManager::History() {
        let _ = history.RemoveGroupedTagWithId(&tag, group, APP_ID.get().expect("desktop setup"));
    }
    Ok(clicked)
}

#[cfg(test)]
#[tokio::test]
#[ignore = "requires an interactive Windows desktop with notifications enabled"]
async fn unpackaged_toast_history() -> Result<()> {
    use windows::Win32::System::Registry::RegDeleteKeyW;

    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            clear();
            if let Some(id) = APP_ID.get() {
                let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &identity_key(id)) };
            }
        }
    }

    async fn wait_for_message(present: bool) -> Result<()> {
        let history = ToastNotificationManager::History()?;
        let id = APP_ID.get().unwrap();
        loop {
            let items = history.GetHistoryWithId(id)?;
            let mut found = false;
            for index in 0..items.Size()? {
                if items.GetAt(index)?.Group()? == "messages" {
                    found = true;
                    break;
                }
            }
            if found == present { return Ok(()); }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    assert!(APP_ID.get().is_none());
    let _cleanup = Cleanup;
    setup(&format!("org.chatwootdesktop.test.{stamp}"));
    assert!(enabled_notifier()?.is_some(), "notifications disabled");
    let mut observed = false;
    let cancel = async {
        wait_for_message(true).await.unwrap();
        observed = true;
    };
    let clicked = tokio::time::timeout(Duration::from_secs(10),
        deliver(TITLE, "Teste de notificação", false, cancel)).await.expect("toast absent from history")?;
    assert!(observed && !clicked, "toast ended before cancellation");
    tokio::time::timeout(Duration::from_secs(5), wait_for_message(false)).await
        .expect("toast still in history after cancellation")?;
    Ok(())
}

#[cfg(test)]
#[test]
fn preview_stays_literal_and_cannot_enable_audio() -> Result<()> {
    initialize()?;
    let text = "Olá & </text><audio silent=\"false\"/>";
    let xml = content(TITLE, text, false)?;
    assert_eq!(xml.GetElementsByTagName(h!("text"))?.Item(1)?.InnerText()?.to_string(), text);
    let audio = xml.GetElementsByTagName(h!("audio"))?;
    assert_eq!(audio.Length()?, 1);
    assert_eq!(audio.Item(0)?.Attributes()?.GetNamedItem(h!("silent"))?.InnerText()?.to_string(), "true");
    assert_eq!(content(TITLE, text, true)?.GetElementsByTagName(h!("audio"))?.Length()?, 0);
    Ok(())
}
