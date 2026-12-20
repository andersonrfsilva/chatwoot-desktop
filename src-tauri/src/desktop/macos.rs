use block2::{DynBlock, RcBlock};
use objc2::{ClassType, define_class, msg_send, rc::Retained, runtime::{Bool, ProtocolObject}};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions, UNNotificationRequest,
    UNNotificationResponse, UNNotificationSetting, UNNotificationSettings, UNNotificationSound,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate};
use std::{cell::OnceCell, collections::HashMap, ptr::NonNull, sync::{LazyLock, Mutex}, time::{Duration, SystemTime, UNIX_EPOCH}};
use tokio::sync::oneshot;

static CLICKS: LazyLock<Mutex<HashMap<String, oneshot::Sender<bool>>>> = LazyLock::new(Default::default);
// The Dock shows the badge count only when the app was authorized to badge.
const OPTIONS: UNAuthorizationOptions = UNAuthorizationOptions::Alert.union(UNAuthorizationOptions::Sound).union(UNAuthorizationOptions::Badge);

// The center holds a weak reference. Keep the stateless delegate on the app thread.
thread_local! { static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() }; }

define_class!(
    #[unsafe(super = NSObject)]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    // Signatures match UNUserNotificationCenterDelegate. Both callbacks may run off main.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present(&self, _center: &UNUserNotificationCenter, notification: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            let mut options = UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List;
            if notification.request().content().sound().is_some() {
                options |= UNNotificationPresentationOptions::Sound;
            }
            done.call((options,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn response(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>) {
            let key = response.notification().request().identifier().to_string();
            if let Some(sender) = CLICKS.lock().unwrap().remove(&key) {
                // Immutable framework constant available since macOS 10.14.
                let clicked = response.actionIdentifier().isEqualToString(unsafe { UNNotificationDefaultActionIdentifier });
                let _ = sender.send(clicked);
            }
            done.call(());
        }
    }
);

fn bundled() -> bool { NSBundle::mainBundle().bundleIdentifier().is_some() }

pub(super) fn setup() {
    // Calling currentNotificationCenter in a bare development binary raises an exception.
    if !bundled() { return; }
    DELEGATE.with(|slot| {
        // NSObject's +new initializes this subclass without any additional ivars.
        let delegate = slot.get_or_init(|| unsafe { msg_send![Delegate::class(), new] });
        UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
    });
    clear();
    // Installs authorized before 0.3.0 never asked to badge; an authorized app is not prompted again.
    let upgrade = RcBlock::new(|settings: NonNull<UNNotificationSettings>| {
        // The framework passes a valid settings object for the duration of the callback.
        let settings = unsafe { settings.as_ref() };
        if settings.authorizationStatus() == UNAuthorizationStatus::Authorized && settings.badgeSetting() == UNNotificationSetting::NotSupported {
            let ignore = RcBlock::new(|_: Bool, _: *mut NSError| {});
            UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(OPTIONS, &ignore);
        }
    });
    UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&upgrade);
}

pub(super) fn clear() {
    if bundled() {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.removeAllPendingNotificationRequests();
        center.removeAllDeliveredNotifications();
    }
}

pub(super) async fn permission() -> bool {
    if !bundled() { return false; }
    let (tx, rx) = oneshot::channel();
    {
        let sender = Mutex::new(Some(tx));
        let done = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            if let Some(sender) = sender.lock().unwrap().take() {
                let _ = sender.send(granted.as_bool() && error.is_null());
            }
        });
        UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(OPTIONS, &done);
    }
    rx.await.unwrap_or(false)
}

pub(super) async fn notify(title: &str, text: &str, sound: bool, cancel: impl Future<Output = ()>) -> bool {
    if !bundled() { return false; }
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else { return false };
    let key = format!("{}-{}", std::process::id(), now.as_nanos());
    let (tx, rx) = oneshot::channel();
    CLICKS.lock().unwrap().insert(key.clone(), tx);
    {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(text));
        if sound { content.setSound(Some(&UNNotificationSound::defaultSound())); }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&key), &content, None);
        UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
    }
    let clicked = tokio::select! {
        biased;
        _ = cancel => false,
        _ = tokio::time::sleep(Duration::from_secs(300)) => false,
        clicked = rx => clicked.unwrap_or(false),
    };
    CLICKS.lock().unwrap().remove(&key);
    let ids = NSArray::from_slice(&[&*NSString::from_str(&key)]);
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
    clicked
}
