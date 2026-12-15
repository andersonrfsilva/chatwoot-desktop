use crate::{
    conversations::{Choice, Row, choices, detail_body, detail_row, id},
    http::Resource,
    session::Sessions,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::State;

type Result<T, E = &'static str> = std::result::Result<T, E>;

#[derive(Serialize)]
pub struct Options {
    agents: Vec<Choice>,
    teams: Vec<Choice>,
    labels: Vec<String>,
}

fn text(value: &Value) -> Result<&str> {
    value.as_str().filter(|s| !s.trim().is_empty()).ok_or("failed")
}

async fn agents(state: &Sessions, generation: u64, inbox: u64) -> Result<Vec<Choice>> {
    let query = [("inbox_ids[]", inbox.to_string())];
    let body = state.resource(generation, Resource::Agents, &query, None, None).await?;
    choices(&body["payload"])
}

async fn teams(state: &Sessions, generation: u64) -> Result<Vec<Choice>> {
    choices(&state.resource(generation, Resource::Teams, &[], None, None).await?)
}

async fn labels(state: &Sessions, generation: u64) -> Result<Vec<String>> {
    let body = state.resource(generation, Resource::Labels, &[], None, None).await?;
    body["payload"].as_array().ok_or("failed")?.iter()
        .map(|item| text(&item["title"]).map(str::to_owned)).collect()
}

#[tauri::command]
pub async fn assignment_options(state: State<'_, Sessions>, generation: u64, conversation_id: u64) -> Result<Options> {
    let detail = detail_body(&state, generation, conversation_id).await?;
    Ok(Options {
        agents: agents(&state, generation, id(&detail["inbox_id"])?).await?,
        teams: teams(&state, generation).await?,
        labels: labels(&state, generation).await?,
    })
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Change {
    Agent { id: u64 },
    Team { id: u64 },
    Label { label: String, add: bool },
    Status { status: Status },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status { Open, Resolved }

#[tauri::command]
pub async fn change_conversation(state: State<'_, Sessions>, generation: u64, conversation_id: u64, change: Change) -> Result<Row> {
    apply(&state, generation, conversation_id, change).await
}

pub(crate) async fn apply(state: &Sessions, generation: u64, conversation_id: u64, change: Change) -> Result<Row> {
    // O servidor substitui o conjunto inteiro, sem precondição. Serializar edições locais.
    static LABEL_WRITE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = if let Change::Label { label, .. } = &change {
        if !labels(state, generation).await?.contains(label) { return Err("conflict"); }
        Some(LABEL_WRITE.lock().await)
    } else { None };
    let before = detail_body(state, generation, conversation_id).await?;
    let inbox = id(&before["inbox_id"])?;
    let mut expected_labels = Vec::new();
    let (route, body) = match &change {
        Change::Agent { id } => {
            if !agents(state, generation, inbox).await?.iter().any(|a| a.id == *id) { return Err("conflict"); }
            (Resource::Assign(conversation_id), json!({"assignee_id": id}))
        }
        Change::Team { id } => {
            if !teams(state, generation).await?.iter().any(|t| t.id == *id) { return Err("conflict"); }
            (Resource::Assign(conversation_id), json!({"team_id": id}))
        }
        Change::Status { status } => (Resource::ToggleStatus(conversation_id), json!({"status": status, "snoozed_until": null})),
        Change::Label { label, add } => {
            expected_labels = before["labels"].as_array().ok_or("failed")?.iter().map(text).collect::<Result<_>>()?;
            if expected_labels.contains(&label.as_str()) == *add { return detail_row(state, generation, &before).await; }
            if *add { expected_labels.push(label); } else { expected_labels.retain(|name| *name != label); }
            (Resource::SetLabels(conversation_id), json!({"labels": expected_labels}))
        }
    };
    let uncertain = match state.resource(generation, route, &[], Some(body), None).await {
        Ok(_) => false,
        Err("uncertain") => true,
        Err(error) => return Err(error),
    };
    let after = detail_body(state, generation, conversation_id).await
        .map_err(|error| if error == "failed" { "uncertain" } else { error })?;
    let confirmed = match &change {
        Change::Agent { id } => after["meta"]["assignee"]["id"] == *id,
        Change::Team { id } => after["meta"]["team"]["id"] == *id,
        Change::Status { status } => after["status"] == json!(status),
        Change::Label { label, add } => after["labels"].as_array().is_some_and(|current| {
            current.iter().all(|v| text(v).is_ok())
                && current.iter().any(|v| v == label) == *add
                && expected_labels.iter().all(|name| current.iter().any(|v| v == name))
        }),
    };
    if !confirmed || after["inbox_id"] != inbox { return Err(if uncertain { "uncertain" } else { "conflict" }); }
    detail_row(state, generation, &after).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CannedResponse { id: u64, short_code: String, content: String }

#[tauri::command]
pub async fn canned_responses(state: State<'_, Sessions>, generation: u64, search: String) -> Result<Vec<CannedResponse>> {
    let search = search.trim();
    if search.len() > 1024 { return Err("failed"); }
    let query = (!search.is_empty()).then(|| ("search", search.to_owned()));
    let body = state.resource(generation, Resource::CannedResponses, query.as_slice(), None, None).await?;
    body.as_array().ok_or("failed")?.iter().map(|item| Ok(CannedResponse {
        id: id(&item["id"])?, short_code: text(&item["short_code"])?.into(), content: text(&item["content"])?.into(),
    })).collect()
}
