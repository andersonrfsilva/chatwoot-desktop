use crate::{http::{Credentials, Http, INVALID, Reply, Route}, vault::Vault};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::{Arc, Weak, atomic::{AtomicBool, Ordering}}};
use tokio::sync::{Mutex, MutexGuard, watch};

const STALE: &str = "A sessão mudou. Repita a ação na sessão atual.";
const VAULT_UNAVAILABLE: &str = "Cofre do sistema indisponível. Você pode entrar sem manter a sessão.";
const REVOKE_WARNING: &str = "A revogação da sessão no servidor não foi confirmada.";
const ERASE_WARNING: &str = "Não foi possível apagar a credencial do cofre do sistema.";
const DENIED: &str = "Acesso à conta negado.";
const CANCELED: &str = "A operação foi cancelada ao sair.";

type Result<T, E = &'static str> = std::result::Result<T, E>;

pub(crate) fn valid_id(id: u64) -> bool { (1..=9_007_199_254_740_991).contains(&id) }

#[derive(Clone, Deserialize, Serialize)]
pub struct Account { id: u64, name: String }

#[derive(Deserialize)]
struct Profile {
    id: u64,
    name: String,
    account_id: u64,
    pubsub_token: Option<String>,
    #[serde(default)]
    avatar_url: Value,
    #[serde(default)]
    thumbnail: Value,
    accounts: Vec<Account>,
}

impl Profile {
    fn avatar(&self) -> Option<reqwest::Url> {
        crate::avatar::url(&self.thumbnail).or_else(|| crate::avatar::url(&self.avatar_url))
    }

    fn valid(&self, user: Option<u64>) -> bool {
        valid_id(self.id) && user.is_none_or(|id| id == self.id) && !self.name.trim().is_empty()
            && self.accounts.iter().any(|account| account.id == self.account_id)
            && self.accounts.iter().all(|account| valid_id(account.id) && !account.name.trim().is_empty())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    user_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    avatar: Option<&'static str>,
    name: String,
    account_id: u64,
    accounts: Vec<Account>,
    generation: u64,
    persistent: bool,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AuthResult {
    SignedIn { session: Session, #[serde(skip_serializing_if = "Option::is_none")] warning: Option<&'static str> },
    Mfa { channel: &'static str },
    Setup,
    SignedOut { #[serde(skip_serializing_if = "Option::is_none")] warning: Option<String> },
}

fn signed_out(warning: Option<&str>) -> AuthResult {
    AuthResult::SignedOut { warning: warning.map(str::to_owned) }
}

struct Challenge { token: String, remember: bool, channel: &'static str }
struct Active {
    credentials: Credentials,
    user: Option<u64>,
    profile: Option<Profile>,
    persistent: bool,
    warning: Option<&'static str>,
}

#[derive(Default)]
struct State {
    challenge: Option<Challenge>,
    active: Option<Active>,
    read_vault: bool,
    vault_empty: bool,
    changing_server: bool,
    generation: u64,
    queue: Option<(u64, watch::Sender<()>)>,
    upload: Option<crate::media::Upload>,
    avatars: crate::avatar::Registry,
    videos: HashMap<(u64, u64), Weak<watch::Sender<()>>>,
}

impl State {
    fn invalidate(&mut self) {
        self.generation += 1;
        self.avatars.clear();
        self.challenge = None;
        self.queue = None;
        self.upload = None;
        self.active = None;
        self.read_vault = true;
    }

    fn snapshot(&self) -> Result<AuthResult> {
        let active = self.active.as_ref().ok_or(STALE)?;
        let profile = active.profile.as_ref().ok_or(STALE)?;
        Ok(AuthResult::SignedIn { session: Session {
            user_id: profile.id,
            avatar: profile.avatar().map(|_| "agent"),
            name: profile.name.clone(),
            account_id: profile.account_id,
            accounts: profile.accounts.clone(),
            generation: self.generation,
            persistent: active.persistent,
        }, warning: active.warning })
    }

    fn require_generation(&self, generation: u64) -> Result<()> {
        if self.generation != generation || self.active.as_ref().is_none_or(|active| active.profile.is_none()) {
            return Err(STALE);
        }
        Ok(())
    }
}

fn check_canceled(cancel: &watch::Receiver<()>) -> Result<()> {
    if cancel.has_changed().unwrap_or(true) { Err(CANCELED) } else { Ok(()) }
}

#[derive(Clone)]
pub(crate) struct VideoScope {
    session: watch::Receiver<()>,
    conversation: watch::Receiver<()>,
    _sender: Arc<watch::Sender<()>>,
}

impl VideoScope {
    pub(crate) fn publish<T>(&self, publish: impl FnOnce() -> T) -> Result<T> {
        // Keep both cancellations ordered with RID publication.
        let session = self.session.borrow();
        let conversation = self.conversation.borrow();
        if session.has_changed() || conversation.has_changed() { return Err("stale"); }
        Ok(publish())
    }

    pub(crate) async fn cancelled(&mut self) {
        tokio::select! {
            biased;
            _ = self.session.changed() => (),
            _ = self.conversation.changed() => (),
        }
    }
}

#[path = "cache.rs"]
pub(crate) mod cache;

pub struct Sessions {
    state: Mutex<State>,
    http: Http,
    vault: Vault,
    cache: cache::Cache,
    cancel: watch::Sender<()>,
    scope: watch::Sender<()>,
    logging_out: AtomicBool,
}

impl Sessions {
    pub(crate) async fn register_avatars(&self, generation: u64, rows: &mut [crate::conversations::Row]) -> Result<()> {
        if !rows.iter().any(|row| row.avatar_url.is_some()) { return Ok(()); }
        let (mut state, _) = self.lock().await?;
        state.require_generation(generation).map_err(|_| "stale")?;
        for row in rows {
            row.avatar = row.avatar_url.take().map(|url| state.avatars.register(url));
        }
        Ok(())
    }

    pub(crate) async fn avatar_url(&self, generation: u64, key: &str) -> Result<reqwest::Url> {
        let (state, _) = self.lock().await?;
        state.require_generation(generation).map_err(|_| "stale")?;
        if key == "agent" {
            state.active.as_ref().and_then(|a| a.profile.as_ref()).and_then(Profile::avatar)
        } else {
            state.avatars.resolve(key)
        }.ok_or("failed")
    }

    pub fn new(directory: Option<std::path::PathBuf>) -> std::result::Result<Self, reqwest::Error> {
        let mut sessions = Self::with(Http::new()?, Vault::Native);
        sessions.cache = cache::Cache::new(directory);
        Ok(sessions)
    }

    fn with(http: Http, vault: Vault) -> Self {
        Self { state: Mutex::default(), http, vault, cache: Default::default(), cancel: watch::channel(()).0, scope: watch::channel(()).0, logging_out: AtomicBool::new(false) }
    }

    // Reserve the signed-out state until restart, including while the new origin is written.
    pub(crate) async fn can_change_server(&self) -> bool {
        let Ok(mut state) = self.state.try_lock() else { return false; };
        if self.logging_out.load(Ordering::SeqCst) || state.changing_server || !state.vault_empty
            || state.active.is_some() || state.challenge.is_some() {
            return false;
        }
        state.changing_server = true;
        true
    }

    async fn lock(&self) -> Result<(MutexGuard<'_, State>, watch::Receiver<()>)> {
        let cancel = self.cancel.subscribe();
        if self.logging_out.load(Ordering::SeqCst) { return Err(CANCELED); }
        let state = self.state.lock().await;
        if state.changing_server || cancel.has_changed().unwrap_or(true) || self.logging_out.load(Ordering::SeqCst) { return Err(CANCELED); }
        Ok((state, cancel))
    }

    async fn send(&self, cancel: &mut watch::Receiver<()>, route: Route, auth: Option<&Credentials>, body: Option<Value>) -> Result<Reply> {
        tokio::select! {
            biased;
            _ = cancel.changed() => Err(CANCELED),
            result = self.http.send(route, auth, body) => result,
        }
    }

    async fn rotate(&self, active: &mut Active, rotation: Option<Credentials>) {
        if let Some(credentials) = rotation.filter(|credentials| credentials != &active.credentials) {
            if active.persistent && self.vault.store(credentials.clone()).await.is_err() {
                active.persistent = false;
                active.warning = Some(if self.vault.clear().await.is_err() { ERASE_WARNING } else { VAULT_UNAVAILABLE });
            }
            active.credentials = credentials;
        }
    }

    // Call with state locked and only after checking the response generation.
    async fn confirm_profile(&self, state: &mut State, cancel: &mut watch::Receiver<()>) -> Result<AuthResult> {
        let active = state.active.as_ref().ok_or(STALE)?;
        let reply = self.send(cancel, Route::Profile, Some(&active.credentials), None).await?;
        self.apply_profile(state, cancel, reply).await
    }

    pub(crate) async fn video_scope(&self, generation: u64, conversation_id: u64) -> Result<VideoScope> {
        let session = self.scope.subscribe();
        let (mut state, _) = self.lock().await.map_err(|_| "stale")?;
        state.require_generation(generation).map_err(|_| "stale")?;
        check_canceled(&session).map_err(|_| "stale")?;
        state.videos.retain(|(g, _), sender| *g == generation && sender.strong_count() > 0);
        let entry = state.videos.entry((generation, conversation_id)).or_default();
        let sender = entry.upgrade().unwrap_or_else(|| {
            let sender = Arc::new(watch::Sender::new(()));
            *entry = Arc::downgrade(&sender);
            sender
        });
        Ok(VideoScope { session, conversation: sender.subscribe(), _sender: sender })
    }

    pub(crate) async fn alert_scope(&self, generation: u64) -> Result<watch::Receiver<()>> {
        let scope = self.scope.subscribe();
        let (state, _) = self.lock().await?;
        state.require_generation(generation)?;
        Ok(scope)
    }

    pub(crate) async fn validate_alert(&self, generation: u64) -> Result<()> {
        let (mut state, mut cancel) = self.lock().await?;
        state.require_generation(generation)?;
        let account = state.active.as_ref().and_then(|a| a.profile.as_ref()).ok_or(STALE)?.account_id;
        let result = self.confirm_profile(&mut state, &mut cancel).await
            .map_err(|error| if error == DENIED { "session" } else { error })?;
        if matches!(result, AuthResult::SignedIn { session, .. } if session.account_id == account) {
            return Ok(());
        }
        if let Some(active) = &mut state.active {
            active.profile = None;
            state.generation += 1;
            state.queue = None;
            state.avatars.clear();
            state.upload = None;
            self.scope.send_replace(());
            drop(state);
            let _ = self.cache.purge().await;
        }
        Err("session")
    }

    async fn apply_profile(&self, state: &mut State, cancel: &watch::Receiver<()>, mut reply: Reply) -> Result<AuthResult> {
        match reply.status {
            StatusCode::UNAUTHORIZED => {
                state.invalidate();
                self.scope.send_replace(());
                let (erased, purged) = tokio::join!(self.vault.clear(), self.cache.purge());
                state.vault_empty = erased.is_ok();
                check_canceled(cancel)?;
                return Ok(cache::after_purge(signed_out(erased.err().map(|()| ERASE_WARNING)), purged));
            }
            StatusCode::FORBIDDEN => {
                self.scope.send_replace(());
                state.upload = None;
                self.cache.purge().await.map_err(|_| cache::PURGE_WARNING)?;
                return Err(DENIED);
            }
            StatusCode::OK => {},
            _ => return Err(INVALID),
        }
        let active = state.active.as_mut().ok_or(STALE)?;
        self.rotate(active, reply.rotation.take()).await;
        check_canceled(cancel)?;
        let profile: Profile = reply.decode()?;
        if !profile.valid(active.user) { return Err(INVALID); }
        active.user = Some(profile.id);
        active.profile = Some(profile);
        state.snapshot()
    }

    async fn restore(&self) -> Result<AuthResult> {
        let (mut state, mut cancel) = self.lock().await?;
        if state.challenge.is_some() { return Err("Conclua o desafio de autenticação ou saia para tentar novamente."); }
        if state.active.as_ref().is_some_and(|active| active.profile.is_some()) { return state.snapshot(); }
        if !state.read_vault {
            match self.vault.read().await {
                Ok(Some(credentials)) => {
                    state.generation += 1;
                    state.active = Some(Active { credentials, user: None, profile: None, persistent: true, warning: None });
                }
                Ok(None) => {
                    state.read_vault = true;
                    state.vault_empty = true;
                    return Ok(signed_out(None));
                }
                Err(()) => return Ok(signed_out(Some(VAULT_UNAVAILABLE))),
            }
            state.read_vault = true;
        }
        if state.active.is_none() { return Ok(signed_out(None)); }
        self.confirm_profile(&mut state, &mut cancel).await
    }

    async fn login(&self, email: String, password: String, remember: bool) -> Result<AuthResult> {
        let email = email.trim();
        if email.is_empty() || email.len() > 254 || password.is_empty() || password.len() > 4096 {
            return Err("Informe um e-mail e uma senha válidos.");
        }
        let (mut state, mut cancel) = self.lock().await?;
        if state.active.is_some() { return Err("Já existe uma sessão. Saia antes de entrar novamente."); }
        state.challenge = None;
        let reply = self.send(&mut cancel, Route::Login, None, Some(json!({"email":email,"password":password}))).await?;
        if !reply.status.is_success() {
            return Err(if matches!(reply.status.as_u16(), 400 | 401 | 403 | 422) {
                "Não foi possível entrar. Confira as credenciais."
            } else { "Não foi possível entrar. Tente novamente mais tarde." });
        }
        self.finish_login(&mut state, &mut cancel, reply, remember).await
    }

    async fn verify(&self, code: String, backup: bool) -> Result<AuthResult> {
        let code = code.trim();
        if code.is_empty() || code.len() > 128 || (!backup && (code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()))) {
            return Err("Informe um código válido.");
        }
        let (mut state, mut cancel) = self.lock().await?;
        let challenge = state.challenge.as_ref().ok_or("Desafio ausente ou expirado. Entre novamente.")?;
        if backup && challenge.channel == "email" { return Err("Informe o código enviado por e-mail."); }
        let remember = challenge.remember;
        let field = if backup { "backup_code" } else { "otp_code" };
        let reply = self.send(&mut cancel, Route::Login, None, Some(json!({"mfa_token":challenge.token, field:code}))).await?;
        match reply.status {
            StatusCode::UNAUTHORIZED => {
                state.challenge = None;
                Err("Desafio expirado. Entre novamente.")
            }
            StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => Err("Código inválido ou expirado."),
            status if status.is_success() => self.finish_login(&mut state, &mut cancel, reply, remember).await,
            _ => Err("Não foi possível verificar o código. Tente novamente."),
        }
    }

    async fn finish_login(&self, state: &mut State, cancel: &mut watch::Receiver<()>, mut reply: Reply, remember: bool) -> Result<AuthResult> {
        #[derive(Deserialize)]
        struct Identity { id: u64 }
        #[derive(Deserialize)]
        struct Login {
            #[serde(default)] mfa_setup_required: bool,
            #[serde(default)] mfa_required: bool,
            verification_channel: Option<String>,
            mfa_token: Option<String>,
            data: Option<Identity>,
        }
        let body: Login = reply.decode()?;
        check_canceled(cancel)?;
        if body.mfa_setup_required {
            state.challenge = None;
            return Ok(AuthResult::Setup);
        }
        if body.mfa_required {
            let token = body.mfa_token.filter(|s| !s.trim().is_empty() && s.len() <= 4096).ok_or(INVALID)?;
            let channel = match body.verification_channel.as_deref() { Some("email") => "email", Some("app") | None => "app", _ => return Err(INVALID) };
            state.challenge = Some(Challenge { token, remember, channel });
            return Ok(AuthResult::Mfa { channel });
        }
        let user = body.data.filter(|identity| identity.id != 0).ok_or(INVALID)?.id;
        let credentials = reply.rotation.take().ok_or(INVALID)?;
        state.invalidate();
        state.active = Some(Active { credentials, user: Some(user), profile: None, persistent: false, warning: None });
        let mut result = self.confirm_profile(state, cancel).await;
        if let Ok(AuthResult::SignedIn { session, warning }) = &mut result {
            state.vault_empty = false;
            let active = state.active.as_mut().ok_or(STALE)?;
            active.persistent = remember && self.vault.store(active.credentials.clone()).await.is_ok();
            if !active.persistent {
                active.warning = if self.vault.clear().await.is_err() {
                    Some(ERASE_WARNING)
                } else if remember {
                    Some(VAULT_UNAVAILABLE)
                } else {
                    None
                };
            }
            check_canceled(cancel)?;
            session.persistent = active.persistent;
            *warning = active.warning;
        } else if result.as_ref().is_err_and(|reason| *reason != CANCELED) {
            // No confirmed session reached the UI; allow a fresh login attempt.
            state.invalidate();
        }
        result
    }

    async fn switch(&self, account: u64, generation: u64) -> Result<AuthResult> {
        let (mut state, mut cancel) = self.lock().await?;
        state.require_generation(generation)?;
        let active = state.active.as_mut().ok_or(STALE)?;
        let profile = active.profile.as_ref().ok_or(STALE)?;
        if !profile.accounts.iter().any(|entry| entry.id == account) { return Err(DENIED); }
        active.profile = None;
        state.generation += 1;
        state.queue = None;
        state.avatars.clear();
        state.upload = None;
        self.scope.send_replace(());
        let transition = state.generation;
        let active = state.active.as_mut().ok_or(STALE)?;
        let reply = self.send(&mut cancel, Route::Switch, Some(&active.credentials), Some(json!({"profile":{"account_id":account}}))).await;
        if matches!(reply, Err(CANCELED)) { return Err(CANCELED); }
        if let Ok(reply) = reply {
            self.rotate(active, reply.rotation).await;
            if reply.status == StatusCode::UNAUTHORIZED {
                return self.revalidate_after_401(&mut state, &mut cancel, transition).await;
            }
        }
        // Even a timeout can leave the server on the requested account; trust only GET.
        self.confirm_profile(&mut state, &mut cancel).await
    }

    async fn revalidate_after_401(&self, state: &mut State, cancel: &mut watch::Receiver<()>, generation: u64) -> Result<AuthResult> {
        if state.generation != generation { return Err(STALE); }
        self.confirm_profile(state, cancel).await
    }

    async fn logout(&self) -> Result<AuthResult> {
        if self.logging_out.swap(true, Ordering::SeqCst) { return Err(CANCELED); }
        struct LogoutGuard<'a>(&'a AtomicBool);
        impl Drop for LogoutGuard<'_> { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }
        let _guard = LogoutGuard(&self.logging_out);
        self.cancel.send_replace(());
        self.scope.send_replace(());
        let mut state = self.state.lock().await;
        if state.changing_server { return Err(CANCELED); }
        let mut credentials = state.active.take().map(|active| active.credentials);
        let read_vault = !state.read_vault;
        state.invalidate();
        if credentials.is_none() && read_vault { credentials = self.vault.read().await.unwrap_or_default(); }
        let revoke = async {
            let credentials = credentials?;
            #[derive(Deserialize)]
            struct SignOut { success: bool }
            let confirmed = self.http.send(Route::Logout, Some(&credentials), None).await.is_ok_and(|reply| {
                reply.status == StatusCode::OK && reply.decode::<SignOut>().is_ok_and(|body| body.success)
            });
            Some(confirmed)
        };
        let (erased, revoked, purged) = tokio::join!(self.vault.clear(), revoke, self.cache.purge());
        let erased = erased.is_ok();
        state.vault_empty = erased;
        let revoked = revoked.unwrap_or(erased);
        let warning = match (revoked, erased) {
            (true, true) => None,
            (false, true) => Some(REVOKE_WARNING.to_string()),
            (true, false) => Some(ERASE_WARNING.to_string()),
            (false, false) => Some(format!("{REVOKE_WARNING} {ERASE_WARNING}")),
        };
        Ok(cache::after_purge(AuthResult::SignedOut { warning }, purged))
    }
}

#[tauri::command]
pub async fn restore_session(state: tauri::State<'_, Sessions>) -> std::result::Result<AuthResult, String> {
    state.restore().await.map_err(str::to_owned)
}

#[tauri::command]
pub async fn login(state: tauri::State<'_, Sessions>, email: String, password: String, remember: bool) -> std::result::Result<AuthResult, String> {
    state.login(email, password, remember).await.map_err(str::to_owned)
}

#[tauri::command]
pub async fn verify_mfa(state: tauri::State<'_, Sessions>, code: String, backup: bool) -> std::result::Result<AuthResult, String> {
    state.verify(code, backup).await.map_err(str::to_owned)
}

#[tauri::command]
pub async fn switch_account(state: tauri::State<'_, Sessions>, account_id: u64, generation: u64) -> std::result::Result<AuthResult, String> {
    state.switch(account_id, generation).await.map_err(str::to_owned)
}

#[tauri::command]
pub async fn logout(state: tauri::State<'_, Sessions>) -> std::result::Result<AuthResult, String> {
    state.logout().await.map_err(str::to_owned)
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

#[path = "session_resources.rs"]
mod resources;
pub(crate) use resources::CableSession;
