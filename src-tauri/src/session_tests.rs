use super::*;
use crate::http::Step;
use std::sync::Mutex as TestMutex;

const NET: &str = "Conexão indisponível.";
const T: &str = "synthetic-token";
const R: &str = "rotated-synthetic-token";

fn credentials() -> Credentials {
    Reply::test(200, Value::Null, Some(T)).rotation.unwrap()
}

fn step(route: Route, token: Option<&str>, body: Option<Value>, reply: Result<Reply>) -> Step {
    Step { route, token: token.map(str::to_owned), body, reply, pending: None }
}

fn sessions(steps: impl IntoIterator<Item = Step>, vault: Result<Option<Credentials>, ()>) -> Sessions {
    Sessions::with(Http::Mock(TestMutex::new(steps.into_iter().collect())), Vault::Mock(TestMutex::new(vault)))
}

fn begin(reply: Reply) -> Step {
    step(Route::Login, None, Some(json!({"email":"agent@example.invalid","password":"synthetic-password"})), Ok(reply))
}

fn accepted() -> Reply { Reply::test(200, json!({"data":{"id":7}}), Some(T)) }

async fn login(sessions: &Sessions, remember: bool) -> Result<AuthResult> {
    sessions.login("agent@example.invalid".into(), "synthetic-password".into(), remember).await
}

fn profile(account: u64, token: &str, rotated: Option<&str>) -> Step {
    step(Route::Profile, Some(token), None, Ok(Reply::test(200, json!({
        "id":7,"name":"Operador","account_id":account,
        "accounts":[{"id":11,"name":"Conta A"},{"id":22,"name":"Conta B"}],
        "pubsub_token":"not-for-ipc"
    }), rotated)))
}

fn switch(account: u64, token: &str, response: Result<Reply>) -> Step {
    step(Route::Switch, Some(token), Some(json!({"profile":{"account_id":account}})), response)
}

fn confirmed(result: Result<AuthResult>, account: u64) -> Session {
    let Ok(AuthResult::SignedIn { session, .. }) = result else { panic!("no confirmed profile"); };
    assert_eq!(session.account_id, account);
    session
}

#[test]
fn session_video_denials_cancel_only_the_named_conversation() {
    use crate::http::Resource;
    tauri::async_runtime::block_on(async {
        for (status, resource) in [
            (403, Resource::Conversation(42)),
            (404, Resource::DeleteMessage(42, 43)),
            (401, Resource::Messages(42)),
        ] {
            let denied = |resource, status| step(Route::Account(11, resource), Some(T), None,
                Ok(Reply::test(status, Value::Null, None)));
            let mut steps = vec![
                profile(11, T, None),
                denied(Resource::Contact(42), 403),
                denied(Resource::RenameContact(42), 404),
                denied(Resource::History(42), 401),
                profile(11, T, None),
                denied(resource, status),
            ];
            if status == 401 { steps.push(profile(11, T, None)); }
            let s = sessions(steps, Ok(Some(credentials())));
            let generation = confirmed(s.restore().await, 11).generation;
            let mut first = s.video_scope(generation, 42).await.unwrap();
            let mut second = s.video_scope(generation, 42).await.unwrap();
            let other = s.video_scope(generation, 43).await.unwrap();

            for resource in [Resource::Contact(42), Resource::RenameContact(42), Resource::History(42)] {
                assert_eq!(s.request_resource(generation, resource, &[], None, None, None).await, Err("forbidden"));
                assert_eq!(first.publish(|| ()), Ok(()));
            }

            assert_eq!(s.request_resource(generation, resource, &[], None, None, None).await, Err("forbidden"));
            assert_eq!(first.publish(|| panic!("revoked video published")), Err::<(), _>("stale"));
            assert_eq!(second.publish(|| panic!("revoked video published")), Err::<(), _>("stale"));
            tokio::time::timeout(std::time::Duration::from_secs(1), async {
                tokio::join!(first.cancelled(), second.cancelled());
            }).await.unwrap();
            assert_eq!(other.publish(|| ()), Ok(()));
            assert_eq!(s.video_scope(generation, 42).await.unwrap().publish(|| ()), Ok(()));
        }
    });
}

#[test]
fn session_video_switch_and_logout_cancel_all_previous_streams() {
    tauri::async_runtime::block_on(async {
        let s = sessions([
            profile(11, T, None),
            switch(22, T, Ok(Reply::test(200, Value::Null, None))),
            profile(22, T, None),
            step(Route::Logout, Some(T), None, Ok(Reply::test(200, json!({"success":true}), None))),
        ], Ok(Some(credentials())));
        let generation = confirmed(s.restore().await, 11).generation;
        let first = s.video_scope(generation, 42).await.unwrap();
        let second = s.video_scope(generation, 43).await.unwrap();
        let next = confirmed(s.switch(22, generation).await, 22).generation;
        assert_eq!(first.publish(|| panic!("stale video published")), Err::<(), _>("stale"));
        assert_eq!(second.publish(|| panic!("stale video published")), Err::<(), _>("stale"));
        assert!(s.video_scope(generation, 42).await.is_err());

        let first = s.video_scope(next, 42).await.unwrap();
        let second = s.video_scope(next, 43).await.unwrap();
        assert_eq!(first.publish(|| ()), Ok(()));
        assert_eq!(second.publish(|| ()), Ok(()));
        s.logout().await.unwrap();
        assert_eq!(first.publish(|| panic!("stale video published")), Err::<(), _>("stale"));
        assert_eq!(second.publish(|| panic!("stale video published")), Err::<(), _>("stale"));
    });
}

#[test]
fn session_server_change_requires_completed_restore_and_reserves_sign_out() {
    tauri::async_runtime::block_on(async {
        let s = sessions([], Ok(None));
        assert!(!s.can_change_server().await);
        assert!(matches!(s.restore().await, Ok(AuthResult::SignedOut { .. })));
        assert!(s.can_change_server().await);
        assert!(!s.can_change_server().await);
        assert!(matches!(login(&s, true).await, Err(CANCELED)));
        assert!(matches!(s.restore().await, Err(CANCELED)));
        assert!(matches!(s.logout().await, Err(CANCELED)));

        let s = sessions([step(Route::Profile, Some(T), None, Err(NET))], Ok(Some(credentials())));
        assert!(matches!(s.restore().await, Err(NET)));
        assert!(!s.can_change_server().await);
    });
}

#[test]
fn desktop_click_requires_same_confirmed_account_and_live_generation() {
    tauri::async_runtime::block_on(async {
        let s = sessions([profile(11,T,None), profile(11,T,None), profile(22,T,None),
            step(Route::Logout, Some(T), None, Err(NET))], Ok(Some(credentials())));
        let generation = confirmed(s.restore().await, 11).generation;
        let scope = s.cable(generation).await.unwrap().cancel;
        assert!(s.validate_alert(generation).await.is_ok());
        assert!(s.validate_alert(generation).await.is_err());
        assert!(scope.has_changed().unwrap());
        assert!(s.cable(generation).await.is_err());
        s.logout().await.unwrap();
        assert!(s.validate_alert(generation).await.is_err());
    });
}

#[test]
fn session_mfa_app_wrong_then_correct_and_headers_rotated() {
    tauri::async_runtime::block_on(async {
        let verify = |reply| step(Route::Login, None, Some(json!({"mfa_token":"challenge","otp_code":"123456"})), Ok(reply));
        let s = sessions([
            begin(Reply::test(206, json!({"mfa_required":true,"mfa_token":"challenge"}), None)),
            verify(Reply::test(400, Value::Null, None)), verify(accepted()), profile(11,T,Some(R)),
            step(Route::Logout, Some(R), None, Ok(Reply::test(200, json!({"success":true}), None))),
        ], Ok(None));
        assert!(matches!(login(&s,true).await, Ok(AuthResult::Mfa { channel: "app" })));
        assert!(s.vault.read().await.unwrap().is_none());
        assert!(s.verify("123456".into(), false).await.is_err());
        let session = confirmed(s.verify("123456".into(), false).await,11);
        assert!(session.persistent);
        assert!(s.vault.read().await.unwrap().is_some());
        assert!(matches!(s.logout().await, Ok(AuthResult::SignedOut { warning:None })));
        assert!(s.vault.read().await.unwrap().is_none());
    });
}

#[test]
fn session_mfa_email_rejects_backup_and_app_setup_secrets_never_reach_ipc() {
    tauri::async_runtime::block_on(async {
        let setup = Reply::test(206, json!({"mfa_setup_required":true,"mfa_required":true,"mfa_token":"not-for-ipc","secret":"not-for-ipc","provisioning_url":"not-for-ipc"}), Some(T));
        let s = sessions([
            begin(Reply::test(206, json!({"mfa_required":true,"verification_channel":"email","mfa_token":"challenge"}), None)),
            step(Route::Login,None,Some(json!({"mfa_token":"challenge","otp_code":"012345"})),Ok(Reply::test(401,Value::Null,None))),
            begin(Reply::test(206, json!({"mfa_required":true,"mfa_token":"challenge"}), None)),
            step(Route::Login,None,Some(json!({"mfa_token":"challenge","backup_code":"recovery"})),Ok(setup)),
        ], Ok(None));
        s.restore().await.unwrap();
        let result = login(&s,true).await.unwrap();
        assert_eq!(serde_json::to_value(result).unwrap(),json!({"kind":"mfa","channel":"email"}));
        assert!(!s.can_change_server().await);
        assert!(s.verify("recovery".into(),true).await.is_err());
        assert!(s.verify("012345".into(),false).await.is_err());
        assert!(matches!(login(&s,true).await, Ok(AuthResult::Mfa { channel:"app" })));
        let result = s.verify("recovery".into(),true).await.unwrap();
        assert_eq!(serde_json::to_value(result).unwrap(),json!({"kind":"setup"}));
        assert!(s.verify("recovery".into(),true).await.is_err());
        assert!(s.vault.read().await.unwrap().is_none());
    });
}

#[test]
fn session_expired_challenge_is_discarded() {
    tauri::async_runtime::block_on(async {
        let s = sessions([
            begin(Reply::test(206,json!({"mfa_required":true,"mfa_token":"challenge"}),None)),
            step(Route::Login,None,Some(json!({"mfa_token":"challenge","otp_code":"123456"})),Ok(Reply::test(401,Value::Null,None))),
        ], Ok(None));
        assert!(matches!(login(&s,false).await, Ok(AuthResult::Mfa { .. })));
        assert!(s.verify("123456".into(),false).await.is_err());
        assert!(s.verify("123456".into(),false).await.is_err());
        assert!(matches!(s.restore().await, Ok(AuthResult::SignedOut { warning:None })));
    });
}

#[test]
fn session_restore_requires_profile_and_never_serializes_credentials() {
    tauri::async_runtime::block_on(async {
        let s = sessions([step(Route::Profile,Some(T),None,Err(NET)), profile(22,T,None)], Ok(Some(credentials())));
        assert!(s.restore().await.is_err());
        let encoded = serde_json::to_value(s.restore().await.unwrap()).unwrap();
        assert_eq!(encoded, json!({"kind":"signedIn","session":{
            "accountId":22,"userId":7,"name":"Operador","generation":1,"persistent":true,
            "accounts":[{"id":11,"name":"Conta A"},{"id":22,"name":"Conta B"}]
        }}));
    });
}

#[test]
fn session_locked_vault_falls_back_and_offline_logout_warns() {
    tauri::async_runtime::block_on(async {
        let s = sessions([begin(accepted()),profile(11,T,None),step(Route::Logout,Some(T),None,Err(NET))],Err(()));
        assert!(matches!(s.restore().await, Ok(AuthResult::SignedOut { warning: Some(_) })));
        assert!(matches!(login(&s,false).await, Ok(AuthResult::SignedIn { session, warning:Some(ERASE_WARNING) }) if !session.persistent));
        let Ok(AuthResult::SignedOut { warning:Some(warning) }) = s.logout().await else { panic!("no warning"); };
        assert!(warning.contains(REVOKE_WARNING) && warning.contains(ERASE_WARNING));
        assert!(!s.can_change_server().await);
        assert!(matches!(s.restore().await, Ok(AuthResult::SignedOut { warning: None })));
    });
}

#[test]
fn session_offline_logout_erases_the_saved_credential() {
    tauri::async_runtime::block_on(async {
        let s = sessions([profile(11,T,None),step(Route::Logout,Some(T),None,Err(NET))],Ok(Some(credentials())));
        confirmed(s.restore().await,11);
        assert!(matches!(s.logout().await, Ok(AuthResult::SignedOut { warning:Some(warning) }) if warning == REVOKE_WARNING));
        assert!(s.can_change_server().await);
        assert!(s.vault.read().await.unwrap().is_none());
    });
}

#[test]
fn session_switch_confirms_empty_200_and_ambiguous_timeout_and_drops_old_401() {
    tauri::async_runtime::block_on(async {
        let s = sessions([
            profile(11,T,None), switch(22,T,Ok(Reply::test(200,Value::Null,Some(R)))), profile(22,R,None),
            switch(11,R,Err(NET)),profile(11,R,None),
        ], Ok(Some(credentials())));
        let first = confirmed(s.restore().await,11);
        assert!(matches!(s.switch(99,first.generation).await, Err(DENIED)));
        let second = confirmed(s.switch(22,first.generation).await,22);
        let third = confirmed(s.switch(11,second.generation).await,11);
        assert!(first.generation < second.generation && second.generation < third.generation);
        assert!(matches!(s.switch(22, first.generation).await, Err(STALE)));
        let mut state = s.state.lock().await;
        assert!(matches!(s.revalidate_after_401(&mut state,&mut s.cancel.subscribe(),first.generation).await, Err(STALE)));
        confirmed(state.snapshot(),11);
    });
}

#[test]
fn session_401_checks_profile_and_suspends_unconfirmed_switch() {
    tauri::async_runtime::block_on(async {
        let status = || Ok(Reply::test(401, Value::Null,None));
        let s = sessions([
            profile(11,T,None), switch(22,T,status()),profile(11,T,None),
            switch(22,T,status()),step(Route::Profile,Some(T),None,Err(NET)),
            profile(11,T,None), switch(22,T,status()),step(Route::Profile,Some(T),None,status()),
        ], Ok(Some(credentials())));
        let first = confirmed(s.restore().await,11);
        let next = confirmed(s.switch(22,first.generation).await,11);
        assert!(matches!(s.switch(22,next.generation).await, Err(NET)));
        assert!(matches!(s.switch(22,next.generation).await, Err(STALE)));
        let resumed = confirmed(s.restore().await,11);
        assert!(matches!(s.switch(22,resumed.generation).await, Ok(AuthResult::SignedOut { warning:None })));
        assert!(s.vault.read().await.unwrap().is_none());
    });
}

#[test]
fn session_logout_cancels_in_flight_profile_and_mfa_challenge() {
    tauri::async_runtime::block_on(async {
        let (start, pending) = tokio::sync::oneshot::channel();
        let mut request = profile(11,T,None);
        request.pending = Some(start);
        let s = sessions([request,step(Route::Logout,Some(T),None,Ok(Reply::test(200,json!({"success":true}),None)))],Ok(Some(credentials())));
        let check = async { pending.await.unwrap(); s.logout().await };
        let (restore, logout) = tokio::join!(s.restore(), check);
        assert!(matches!(restore, Err(CANCELED)));
        assert!(matches!(logout, Ok(AuthResult::SignedOut { warning:None })));
        assert!(s.vault.read().await.unwrap().is_none());
        let s = sessions([begin(Reply::test(206,json!({"mfa_required":true,"mfa_token":"challenge"}),None))],Ok(None));
        assert!(matches!(login(&s,false).await, Ok(AuthResult::Mfa { .. })));
        assert!(matches!(s.logout().await, Ok(AuthResult::SignedOut { warning:None })));
        assert!(s.verify("123456".into(),false).await.is_err());
    });
}

#[test]
fn session_m01_contract_fixture_and_false_logout_acknowledgement() {
    tauri::async_runtime::block_on(async {
        let fixture: Value = serde_json::from_str(include_str!("../../tests/fixtures/session.json")).unwrap();
        let headers = fixture["loginAccepted"]["headers"].as_object().unwrap().iter().map(|(key, value)| {
            (key.parse::<reqwest::header::HeaderName>().unwrap(), value.as_str().unwrap().parse::<reqwest::header::HeaderValue>().unwrap())
        }).collect();
        let token = fixture["loginAccepted"]["headers"]["access-token"].as_str().unwrap();
        let mut login_reply = Reply::test(200, fixture["loginAccepted"]["body"].clone(), None);
        login_reply.rotation = Credentials::from_headers(&headers);
        let s = sessions([
            begin(login_reply), step(Route::Profile,Some(token),None,Ok(Reply::test(200,fixture["profile"].clone(),None))),
            step(Route::Switch,Some(token),Some(fixture["switchRequest"].clone()),Ok(Reply::test(fixture["switchResponse"]["status"].as_u64().unwrap() as u16,Value::Null,None))),
            step(Route::Profile,Some(token),None,Ok(Reply::test(200,fixture["profileAfterSwitch"].clone(),None))),
            step(Route::Logout,Some(token),None,Ok(Reply::test(200,json!({"success":false}),None))),
        ],Ok(None));
        let session = confirmed(login(&s,true).await,11);
        assert!(session.persistent);
        confirmed(s.switch(22,session.generation).await,22);
        assert!(matches!(s.logout().await, Ok(AuthResult::SignedOut { warning:Some(warning) }) if warning == REVOKE_WARNING));
        assert!(s.vault.read().await.unwrap().is_none());
    });
}

fn resource(route: crate::http::Resource, account: u64, status: u16, body: Value) -> Step {
    step(Route::Account(account, route), Some(T), None, Ok(Reply::test(status, body, None)))
}

#[test]
fn conversations_new_request_cancels_in_flight_search_and_stale_request_never_starts() {
    use crate::http::Resource;
    tauri::async_runtime::block_on(async {
        let (started, ready) = tokio::sync::oneshot::channel();
        let mut old = resource(Resource::Search, 11, 401, Value::Null);
        old.pending = Some(started);
        let s = sessions([
            begin(accepted()), profile(11, T, None), old,
            resource(Resource::Conversations, 11, 200, json!({"data":{"payload":[]}})),
        ], Ok(None));
        let generation = confirmed(login(&s, false).await, 11).generation;
        let old = s.resource(generation, Resource::Search, &[], None, Some(1));
        let new = async {
            ready.await.unwrap();
            s.resource(generation, Resource::Conversations, &[], None, Some(3)).await
        };
        let (old, new) = tokio::time::timeout(std::time::Duration::from_secs(2), async { tokio::join!(old, new) }).await.unwrap();
        assert_eq!(old, Err("stale"));
        assert_eq!(new.unwrap()["data"]["payload"], json!([]));
        assert_eq!(s.resource(generation, Resource::Conversations, &[], None, Some(2)).await, Err("stale"));
    });
}

#[test]
fn conversations_401_revalidates_profile_and_403_does_not() {
    use crate::http::Resource;
    tauri::async_runtime::block_on(async {
        let s = sessions([
            begin(accepted()), profile(11, T, None),
            resource(Resource::Conversations, 11, 403, Value::Null),
            resource(Resource::Conversations, 11, 401, Value::Null), profile(11, T, None),
            resource(Resource::Conversations, 11, 200, json!({"data":{"payload":[{"id":41,"account_id":22}]}})),
            resource(Resource::Conversations, 11, 401, Value::Null),
            step(Route::Profile, Some(T), None, Err(NET)), profile(11, T, None),
            resource(Resource::Conversations, 11, 401, Value::Null),
            step(Route::Profile, Some(T), None, Ok(Reply::test(401, Value::Null, None))),
        ], Ok(None));
        let generation = confirmed(login(&s, true).await, 11).generation;
        let socket = s.cable(generation).await.unwrap();
        for (request, error) in [(1, "forbidden"), (2, "forbidden"), (3, "failed"), (4, "session"), (5, "stale")] {
            assert_eq!(s.resource(generation, Resource::Conversations, &[], None, Some(request)).await, Err(error));
        }
        assert!(matches!(socket.cancel.has_changed(), Ok(true)));
        assert!(s.vault.read().await.unwrap().is_some());
        let restored = confirmed(s.restore().await, 11);
        assert_ne!(restored.generation, generation);
        assert_eq!(s.resource(restored.generation, Resource::Conversations, &[], None, Some(1)).await, Err("session"));
        assert!(s.vault.read().await.unwrap().is_none());
    });
}

#[test]
fn conversations_account_switch_interrupts_active_work_before_confirmation() {
    use crate::http::Resource;
    tauri::async_runtime::block_on(async {
        let (started, ready) = tokio::sync::oneshot::channel();
        let (switch_started, switch_ready) = tokio::sync::oneshot::channel();
        let mut revalidation = step(Route::Profile, Some(T), None, Err(NET));
        revalidation.pending = Some(started);
        let mut change = switch(22, T, Err(NET));
        change.pending = Some(switch_started);
        let s = sessions([
            begin(accepted()), profile(11, T, None),
            resource(Resource::Search, 11, 401, Value::Null), revalidation, change,
            step(Route::Logout, Some(T), None, Ok(Reply::test(200, json!({"success":true}), None))),
        ], Ok(None));
        let generation = confirmed(login(&s, false).await, 11).generation;
        let socket = s.cable(generation).await.unwrap();
        let old = s.resource(generation, Resource::Search, &[], None, Some(1));
        let change = async { ready.await.unwrap(); s.switch(22, generation).await };
        let verify = async {
            switch_ready.await.unwrap();
            assert!(matches!(socket.cancel.has_changed(), Ok(true)));
            s.logout().await
        };
        let (old, change, logout) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(old, change, verify)
        }).await.unwrap();
        assert_eq!(old, Err("stale"));
        assert!(matches!(change, Err(CANCELED)));
        assert!(matches!(logout, Ok(AuthResult::SignedOut { warning: None })));
    });
}

#[test]
fn messages_block_public_reply_without_losing_access_and_never_replay_ambiguous_note() {
    use crate::{http::Resource, messages::send_text};
    tauri::async_runtime::block_on(async {
        let s = sessions([
            begin(accepted()), profile(11, T, None),
            resource(Resource::Conversation(41), 11, 200, json!({"id":41,"inbox_id":3,"can_reply":false})),
            step(Route::Account(11, Resource::Send(41)), Some(T), Some(json!({
                "content":"Nota sintética","private":true,"echo_id":"nota-41"
            })), Err(NET)),
        ], Ok(None));
        let generation = confirmed(login(&s, false).await, 11).generation;
        assert!(matches!(send_text(&s, generation, 41, "Resposta sintética", false, "resposta-41").await, Err("failed")));
        assert!(matches!(send_text(&s, generation, 41, "Nota sintética", true, "nota-41").await, Err("uncertain")));
        assert!(s.cable(generation).await.is_ok());
    });
}

#[test]
fn recovery_cache_confirmed_generation_personal_count_and_purge() {
    use crate::http::Resource::Notifications;
    tauri::async_runtime::block_on(async {
        let root = tempfile::tempdir().unwrap();
        let mut s = sessions([
            begin(accepted()), profile(11,T,None),
            resource(Notifications, 11, 200, json!({"data":{"meta":{"unread_count":3},"payload":[{"content":"private"}]}})),
            resource(Notifications, 11, 200, json!({"data":{"meta":{"unread_count":-1}}})),
            resource(crate::http::Resource::Conversation(41), 11, 403, Value::Null),
            resource(crate::http::Resource::Messages(41), 11, 404, Value::Null),
            switch(22, T, Ok(Reply::test(200, Value::Null, None))), profile(22,T,None),
            resource(Notifications, 22, 401, Value::Null),
            step(Route::Profile, Some(T), None, Ok(Reply::test(401, Value::Null, None))),
            begin(accepted()), profile(11,T,None),
            step(Route::Logout, Some(T), None, Ok(Reply::test(200, json!({"success":true}), None))),
        ], Ok(None));
        s.cache = cache::Cache::new(Some(root.path().into()));
        assert_eq!(s.checkpoint(0,41,5).await, Err("stale"));
        let first = confirmed(login(&s,true).await,11).generation;
        assert_eq!(s.unread(first).await, Ok(3));
        assert_eq!(s.unread(first).await, Err("failed"));
        assert_eq!(s.checkpoint(first,41,5).await, Ok(None));
        assert_eq!(s.checkpoint(first,41,4).await, Ok(Some(5)));
        for route in [crate::http::Resource::Conversation(41), crate::http::Resource::Messages(41)] {
            assert_eq!(s.resource(first, route, &[], None, None).await, Err("forbidden"));
            assert_eq!(s.checkpoint(first,41,5).await, Ok(None));
        }
        let second = confirmed(s.switch(22,first).await,22).generation;
        assert_eq!(s.checkpoint(first,41,900).await, Err("stale"));
        assert_eq!(s.checkpoint(second,41,6).await, Ok(None));
        assert_eq!(s.unread(second).await, Err("session"));
        assert!(root.path().read_dir().unwrap().next().is_none());
        let third = confirmed(login(&s,false).await,11).generation;
        assert_eq!(s.checkpoint(third,41,7).await, Ok(None));
        assert!(root.path().read_dir().unwrap().next().is_some());
        s.logout().await.unwrap();
        assert!(root.path().read_dir().unwrap().next().is_none());
    });
}

#[test]
fn session_push_flags_require_string_list_and_current_account() {
    use crate::http::Resource::NotificationSettings;
    tauri::async_runtime::block_on(async {
        let s = sessions([
            begin(accepted()), profile(11,T,None),
            resource(NotificationSettings, 11, 200, json!({"id":3,"user_id":7,"account_id":11,
                "all_push_flags":["push_conversation_assignment","push_conversation_mention"],
                "selected_push_flags":["push_conversation_assignment"],"selected_email_flags":["email_conversation_mention"]})),
            resource(NotificationSettings, 11, 200, json!({"selected_push_flags":["push_conversation_assignment", 5]})),
            switch(22, T, Ok(Reply::test(200, Value::Null, None))), profile(22,T,None),
            resource(NotificationSettings, 22, 401, Value::Null),
            step(Route::Profile, Some(T), None, Ok(Reply::test(401, Value::Null, None))),
        ], Ok(None));
        let first = confirmed(login(&s,false).await,11).generation;
        assert_eq!(s.push_flags(first).await, Ok(["push_conversation_assignment".to_owned()].into()));
        assert_eq!(s.push_flags(first).await, Err("failed"));
        let second = confirmed(s.switch(22,first).await,22).generation;
        assert_eq!(s.push_flags(second).await, Err("session"));
        assert!(matches!(&s.http, Http::Mock(steps) if steps.lock().unwrap().is_empty()));
    });
}

#[test]
fn cache_unavailable_does_not_block_or_replay_send() {
    use crate::{http::Resource, messages::send_text};
    tauri::async_runtime::block_on(async {
        let unavailable = tempfile::NamedTempFile::new().unwrap();
        let mut s = sessions([
            begin(accepted()), profile(11,T,None),
            step(Route::Account(11, Resource::Send(41)), Some(T), Some(json!({
                "content":"Nota sintética","private":true,"echo_id":"nota-41"
            })), Err(NET)),
        ], Ok(None));
        s.cache = cache::Cache::new(Some(unavailable.path().into()));
        let generation = confirmed(login(&s,false).await,11).generation;
        assert_eq!(s.checkpoint(generation,41,5).await, Ok(None));
        assert!(matches!(send_text(&s, generation, 41, "Nota sintética", true, "nota-41").await, Err("uncertain")));
        assert_eq!(s.checkpoint(generation,41,6).await, Ok(None));
    });
}

#[test]
fn delete_message_checks_history_and_never_replays_an_uncertain_delete() {
    use crate::{http::Resource::{Messages, DeleteMessage}, messages::delete};
    tauri::async_runtime::block_on(async {
        let history = |sender: &str, user: u64, kind: u64, private: bool, deleted: bool| {
            resource(Messages(41), 11, 200, json!({"payload":[{
                "id":9,"conversation_id":41,"message_type":kind,"private":private,
                "sender":{"type":sender,"id":user},"content_attributes":{"deleted":deleted}
            }]}))
        };
        for invalid in [
            history("user", 8, 1, false, false),
            history("agent_bot", 7, 1, true, false),
            history("contact", 7, 1, false, false),
            history("user", 7, 3, false, false),
            history("user", 7, 1, true, true),
        ] {
            let s = sessions([begin(accepted()), profile(11,T,None), invalid], Ok(None));
            let generation = confirmed(login(&s, false).await, 11).generation;
            assert_eq!(delete(&s, generation, 41, 9).await, Err("failed"));
        }
        for (private, response, expected) in [
            (true, Ok(Reply::test(204, Value::Null, None)), Ok(())),
            (false, Ok(Reply::test(200, Value::Null, None)), Ok(())),
            (false, Err(NET), Err("uncertain")),
        ] {
            let s = sessions([begin(accepted()), profile(11,T,None), history("user", 7, 1, private, false),
                step(Route::Account(11, DeleteMessage(41, 9)), Some(T), None, response)], Ok(None));
            let generation = confirmed(login(&s, false).await, 11).generation;
            assert_eq!(delete(&s, generation, 41, 9).await, expected);
            assert!(matches!(&s.http, Http::Mock(steps) if steps.lock().unwrap().is_empty()));
        }
    });
}

#[path = "assignment_tests.rs"]
mod assignment_tests;
