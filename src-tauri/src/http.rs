use reqwest::{Client, StatusCode, header::{HeaderMap, HeaderValue}};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const NAMES: [&str; 3] = ["access-token", "uid", "client"];
const UNAVAILABLE: &str = "Não foi possível consultar o atendimento. Verifique a conexão e tente novamente.";
pub const INVALID: &str = "O servidor retornou uma resposta incompleta ou inválida.";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials([String; 3]);

impl Credentials {
    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        Some(Self([
            headers.get(NAMES[0])?.to_str().ok()?.to_owned(),
            headers.get(NAMES[1])?.to_str().ok()?.to_owned(),
            headers.get(NAMES[2])?.to_str().ok()?.to_owned(),
        ])).filter(|credentials| credentials.headers().is_ok())
    }

    fn headers(&self) -> Result<HeaderMap, &'static str> {
        let mut headers = HeaderMap::new();
        for (name, value) in NAMES.into_iter().zip(&self.0) {
            if value.trim().is_empty() || value.len() > 4096 {
                return Err(INVALID);
            }
            let mut value = HeaderValue::from_str(value).map_err(|_| INVALID)?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        Ok(headers)
    }

    pub fn validate(&self) -> bool {
        self.headers().is_ok()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Login, Profile, Switch, Logout,
    Account(u64, Resource),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resource {
    Conversations, Search, Inboxes, Conversation(u64), Contact(u64), RenameContact(u64), History(u64),
    Notifications, NotificationSettings,
    Messages(u64), Seen(u64), Send(u64), DeleteMessage(u64, u64),
    Agents, Teams, Labels, CannedResponses,
    Assign(u64), SetLabels(u64), ToggleStatus(u64),
}

impl Resource {
    fn path(&self) -> String {
        match self {
            Self::Conversations => "conversations".into(),
            Self::Search => "search/conversations".into(),
            Self::Inboxes => "inboxes".into(),
            Self::Notifications => "notifications".into(),
            Self::NotificationSettings => "notification_settings".into(),
            Self::Conversation(id) => format!("conversations/{id}"),
            Self::Contact(id) | Self::RenameContact(id) => format!("contacts/{id}"),
            Self::History(id) => format!("contacts/{id}/conversations"),
            Self::Messages(id) | Self::Send(id) => format!("conversations/{id}/messages"),
            Self::DeleteMessage(id, message) => format!("conversations/{id}/messages/{message}"),
            Self::Seen(id) => format!("conversations/{id}/update_last_seen"),
            Self::Agents => "assignable_agents".into(),
            Self::Teams => "teams".into(),
            Self::Labels => "labels".into(),
            Self::CannedResponses => "canned_responses".into(),
            Self::Assign(id) => format!("conversations/{id}/assignments"),
            Self::SetLabels(id) => format!("conversations/{id}/labels"),
            Self::ToggleStatus(id) => format!("conversations/{id}/toggle_status"),
        }
    }
}

pub struct Reply {
    pub status: StatusCode,
    pub rotation: Option<Credentials>,
    body: Vec<u8>,
}

impl Reply {
    pub fn decode<T: serde::de::DeserializeOwned>(&self) -> Result<T, &'static str> {
        serde_json::from_slice(&self.body).map_err(|_| INVALID)
    }
}

pub enum Http {
    Live(Client),
    #[cfg(test)]
    Mock(std::sync::Mutex<std::collections::VecDeque<Step>>),
}

impl Http {
    pub fn new() -> Result<Self, reqwest::Error> {
        Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(12))
            .build()
            .map(Self::Live)
    }

    pub async fn send(&self, route: Route, auth: Option<&Credentials>, body: Option<Value>) -> Result<Reply, &'static str> {
        self.request(route, auth, body, &[], None).await
    }

    pub async fn request(&self, route: Route, auth: Option<&Credentials>, body: Option<Value>, query: &[(&str, String)], form: Option<reqwest::multipart::Form>) -> Result<Reply, &'static str> {
        let client = match self {
            Self::Live(client) => client,
            #[cfg(test)]
            Self::Mock(steps) => {
                let step = steps.lock().unwrap().pop_front().expect("unexpected request");
                assert_eq!(step.route, route);
                assert!(step.body == body);
                assert!(step.token.as_deref() == auth.map(|a| a.0[0].as_str()));
                if let Some(started) = step.pending {
                    let _ = started.send(());
                    std::future::pending::<()>().await;
                }
                return step.reply;
            }
        };
        let origin = crate::edition::origin();
        let mut request = match route {
            Route::Login => client.post(format!("{origin}/auth/sign_in")),
            Route::Profile => client.get(format!("{origin}/api/v1/profile")),
            Route::Switch => client.put(format!("{origin}/api/v1/profile/set_active_account")),
            Route::Account(id, ref resource) => {
                let url = format!("{origin}/api/v1/accounts/{id}/{}", resource.path());
                match resource {
                    Resource::RenameContact(_) => client.put(url),
                    Resource::DeleteMessage(..) => client.delete(url),
                    Resource::Seen(_) | Resource::Send(_) | Resource::Assign(_)
                    | Resource::SetLabels(_) | Resource::ToggleStatus(_) => client.post(url),
                    _ => client.get(url),
                }
            }
            Route::Logout => client.delete(format!("{origin}/auth/sign_out")),
        };
        if let Some(auth) = auth {
            request = request.headers(auth.headers()?);
        }
        if let Some(form) = form {
            request = request.timeout(Duration::from_secs(300)).multipart(form);
        } else if let Some(body) = body {
            request = request.json(&body);
        }
        if !query.is_empty() {
            request = request.query(query);
        }
        let mut response = request.send().await.map_err(|_| UNAVAILABLE)?;
        let status = response.status();
        let rotation = status.is_success().then(|| Credentials::from_headers(response.headers())).flatten();
        let mut body = Vec::new();
        if !matches!(route, Route::Switch | Route::Account(_, Resource::DeleteMessage(..))) && status.is_success() {
            while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
                if body.len() + chunk.len() > 1024 * 1024 {
                    return Err(INVALID);
                }
                body.extend_from_slice(&chunk);
            }
        }
        Ok(Reply { status, rotation, body })
    }
}

#[cfg(test)]
pub struct Step {
    pub route: Route,
    pub token: Option<String>,
    pub body: Option<Value>,
    pub reply: Result<Reply, &'static str>,
    pub pending: Option<tokio::sync::oneshot::Sender<()>>,
}

#[cfg(test)]
impl Reply {
    pub fn test(status: u16, body: Value, token: Option<&str>) -> Self {
        Self {
            status: StatusCode::from_u16(status).unwrap(),
            rotation: token.map(|token| Credentials([token.into(), "uid-test".into(), "client-test".into()])),
            body: if status == 204 { Vec::new() } else { serde_json::to_vec(&body).unwrap() },
        }
    }
}
