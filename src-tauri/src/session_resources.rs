use super::*;
use crate::http::Resource;

pub(crate) struct CableSession {
    pub(crate) account_id: u64,
    pub(crate) user_id: u64,
    pub(crate) pubsub_token: String,
    pub(crate) cancel: watch::Receiver<()>,
}

fn belongs_to_account(body: &Value, resource: Resource, account: u64) -> bool {
    let same_account = |item: &Value| item.get("account_id").is_none_or(|id| id.as_u64() == Some(account));
    let matches = |item: &Value| same_account(item)
        && item["attachments"].as_array().is_none_or(|files| files.iter().all(same_account));
    if !matches(body) { return false; }
    let items = match resource {
        Resource::Search => &body["payload"]["conversations"],
        Resource::Conversations => &body["data"]["payload"],
        Resource::Teams | Resource::CannedResponses => body,
        Resource::Agents | Resource::Labels => &body["payload"],
        Resource::Messages(_) | Resource::Inboxes | Resource::History(_) => &body["payload"],
        Resource::Contact(_) | Resource::RenameContact(_) => return matches(&body["payload"]),
        _ => return true,
    };
    items.as_array().is_none_or(|items| items.iter().all(matches))
}

async fn scoped<T>(
    scope: &mut watch::Receiver<()>, queue: &mut Option<watch::Receiver<()>>,
    work: impl Future<Output = T>,
) -> Result<T> {
    tokio::select! {
        biased;
        _ = scope.changed() => Err("stale"),
        _ = async {
            if let Some(queue) = queue { let _ = queue.changed().await; }
            else { std::future::pending::<()>().await; }
        } => Err("stale"),
        result = work => Ok(result),
    }
}

fn check_resource(state: &State, generation: u64, request_id: Option<u64>) -> Result<()> {
    state.require_generation(generation).map_err(|_| "stale")?;
    if request_id.is_some_and(|id| state.queue.as_ref().is_none_or(|(last, _)| id != *last)) {
        return Err("stale");
    }
    Ok(())
}

fn deny_resource(state: &mut State, generation: u64, resource: Resource) {
    state.upload = None;
    let conversation_id = match resource {
        Resource::Conversation(id) | Resource::Messages(id) | Resource::Seen(id) | Resource::Send(id)
        | Resource::DeleteMessage(id, _) | Resource::Assign(id) | Resource::SetLabels(id)
        | Resource::ToggleStatus(id) => id,
        _ => return,
    };
    if let Some(sender) = state.videos.remove(&(generation, conversation_id)).and_then(|sender| sender.upgrade()) {
        sender.send_replace(());
    }
}

impl Sessions {
    pub(crate) async fn with_upload<T>(&self, generation: Option<u64>,
        work: impl FnOnce(&mut Option<crate::media::Upload>) -> Result<T>) -> Result<T> {
        let (mut state, _) = self.lock().await.map_err(|_| "stale")?;
        if let Some(generation) = generation { check_resource(&state, generation, None)?; }
        work(&mut state.upload)
    }

    pub(crate) fn storage_client(&self) -> Result<reqwest::Client> {
        match &self.http {
            Http::Live(client) => Ok(client.clone()),
            #[cfg(test)]
            Http::Mock(_) => Err("failed"),
        }
    }

    pub(crate) async fn download(&self, generation: u64, url: reqwest::Url,
        target: &mut (impl tokio::io::AsyncWrite + Unpin), limit: usize) -> Result<&'static str> {
        let mut scope = self.scope.subscribe();
        {
            let (state, _) = self.lock().await.map_err(|_| "stale")?;
            check_resource(&state, generation, None)?;
        }
        let extension = scoped(&mut scope, &mut None, crate::media::fetch(&self.http, url, target, limit)).await??;
        check_canceled(&scope).map_err(|_| "stale")?;
        Ok(extension)
    }

    pub(crate) async fn save_download(&self, generation: u64, directory: std::path::PathBuf,
        id: u64, file: crate::media::Download) -> Result<String> {
        let (state, cancel) = self.lock().await.map_err(|_| "stale")?;
        check_resource(&state, generation, None)?;
        // Serialize only publication with account switches; logout can still revoke it.
        let result = tauri::async_runtime::spawn_blocking(move ||
            file.save(&directory, id, || check_canceled(&cancel).is_err())).await.map_err(|_| "failed")?;
        drop(state);
        result
    }

    pub(crate) async fn cable(&self, generation: u64) -> Result<CableSession> {
        let cancel = self.scope.subscribe();
        let (state, _) = self.lock().await.map_err(|_| "stale")?;
        state.require_generation(generation).map_err(|_| "stale")?;
        check_canceled(&cancel).map_err(|_| "stale")?;
        let profile = state.active.as_ref().and_then(|a| a.profile.as_ref()).ok_or("stale")?;
        let pubsub_token = profile.pubsub_token.as_ref()
            .filter(|s| !s.trim().is_empty() && s.len() <= 4096).ok_or("failed")?.clone();
        Ok(CableSession { account_id: profile.account_id, user_id: profile.id, pubsub_token, cancel })
    }

    pub(crate) async fn user_id(&self, generation: u64) -> Result<u64> {
        let (state, _) = self.lock().await.map_err(|_| "stale")?;
        check_resource(&state, generation, None)?;
        state.active.as_ref().and_then(|a| a.profile.as_ref()).map(|p| p.id).ok_or("stale")
    }

    pub(crate) async fn resource(
        &self, generation: u64, resource: Resource, query: &[(&str, String)],
        body: Option<Value>, request_id: Option<u64>,
    ) -> Result<Value> {
        self.request_resource(generation, resource, query, body, request_id, None).await
    }

    pub(crate) async fn request_resource(
        &self, generation: u64, resource: Resource, query: &[(&str, String)],
        body: Option<Value>, request_id: Option<u64>, form: Option<reqwest::multipart::Form>,
    ) -> Result<Value> {
        let mut scope = self.scope.subscribe();
        let (account, credentials, mut queue) = {
            let (mut state, _) = self.lock().await.map_err(|_| "stale")?;
            state.require_generation(generation).map_err(|_| "stale")?;
            check_canceled(&scope).map_err(|_| "stale")?;
            let queue = if let Some(id) = request_id {
                if state.queue.as_ref().is_some_and(|(last, _)| id <= *last) { return Err("stale"); }
                let (sender, receiver) = watch::channel(());
                state.queue = Some((id, sender));
                Some(receiver)
            } else { None };
            let active = state.active.as_ref().ok_or("stale")?;
            (active.profile.as_ref().ok_or("stale")?.account_id, active.credentials.clone(), queue)
        };
        let is_send = matches!(resource, Resource::Send(_) | Resource::DeleteMessage(..) | Resource::Assign(_)
            | Resource::SetLabels(_) | Resource::ToggleStatus(_) | Resource::RenameContact(_));
        let response = scoped(&mut scope, &mut queue,
            self.http.request(Route::Account(account, resource), Some(&credentials), body, query, form)).await?;
        let (mut state, cancel) = scoped(&mut scope, &mut queue, self.lock()).await?.map_err(|_| "stale")?;
        check_resource(&state, generation, request_id)?;
        let mut reply = response.map_err(|_| if is_send { "uncertain" } else { "failed" })?;
        match reply.status {
            StatusCode::UNAUTHORIZED => {
                let credentials = state.active.as_ref().ok_or("stale")?.credentials.clone();
                drop(state);
                let profile = scoped(&mut scope, &mut queue,
                    self.http.send(Route::Profile, Some(&credentials), None)).await?;
                let (mut state, cancel) = scoped(&mut scope, &mut queue, self.lock()).await?.map_err(|_| "stale")?;
                check_resource(&state, generation, request_id)?;
                if state.active.as_ref().is_none_or(|active| active.credentials != credentials) {
                    return Err("failed");
                }
                let result = match profile {
                    Ok(reply) => self.apply_profile(&mut state, &cancel, reply).await,
                    Err(error) => Err(error),
                };
                check_canceled(&cancel).map_err(|_| "stale")?;
                if matches!(&result, Ok(AuthResult::SignedIn { session, .. }) if session.account_id == account) {
                    deny_resource(&mut state, generation, resource);
                    drop(state);
                    let _ = self.cache.purge().await;
                    return Err("forbidden");
                }
                if let Some(active) = &mut state.active {
                    if result.is_err() { active.profile = None; }
                    state.generation += 1;
                    state.queue = None;
                    state.upload = None;
                    self.scope.send_replace(());
                }
                return Err("session");
            }
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
                deny_resource(&mut state, generation, resource);
                drop(state);
                let _ = self.cache.purge().await;
                return Err("forbidden");
            }
            status if !status.is_success() => {
                return Err(if is_send && (status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT || status.is_redirection()) {
                    "uncertain"
                } else { "failed" });
            }
            _ => {}
        }
        let active = state.active.as_mut().ok_or("stale")?;
        if active.credentials == credentials {
            self.rotate(active, reply.rotation.take()).await;
        }
        check_canceled(&cancel).map_err(|_| "stale")?;
        if matches!(resource, Resource::DeleteMessage(..)) {
            return match reply.status {
                StatusCode::OK | StatusCode::NO_CONTENT => Ok(Value::Null),
                _ => Err("uncertain"),
            };
        }
        let failure = if is_send { "uncertain" } else { "failed" };
        let body = reply.decode().map_err(|_| failure)?;
        if !belongs_to_account(&body, resource, account) { return Err(failure); }
        Ok(body)
    }
}
