use crate::{http::Resource, session::{Sessions, valid_id}};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{Manager, State};

type Result<T, E = &'static str> = std::result::Result<T, E>;

pub(crate) fn id(value: &Value) -> Result<u64> {
    value.as_u64().filter(|id| valid_id(*id)).ok_or("failed")
}

fn string(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.trim().is_empty())
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filter { Mine, All, Pending }

fn list_query(page: u64, filter: Filter, inbox_id: Option<u64>, search: &str) -> (Resource, Vec<(&'static str, String)>) {
    let mut query = vec![("page", page.to_string())];
    if !search.is_empty() {
        query.push(("q", search.into()));
        return (Resource::Search, query);
    }
    let (assignee, status) = match filter {
        Filter::Mine => ("me", "open"),
        Filter::All => ("all", "open"),
        Filter::Pending => ("all", "pending"),
    };
    query.extend([("assignee_type", assignee.into()), ("status", status.into()), ("sort_by", "latest".into())]);
    if let Some(inbox) = inbox_id { query.push(("inbox_id", inbox.to_string())); }
    (Resource::Conversations, query)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    id: u64,
    #[serde(skip)]
    pub(crate) avatar_url: Option<reqwest::Url>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) avatar: Option<String>,
    name: String,
    pub(crate) inbox_id: u64,
    preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_message_id: Option<u64>,
    created_at: u64,
    unread: u64,
    status: String,
    pub(crate) can_reply: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    contact_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    team: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assignee: Option<String>,
    labels: Vec<String>,
}

pub(crate) fn row(value: &Value, search: bool) -> Result<Row> {
    let meta = &value["meta"];
    let contact = if search && value["contact"].is_object() { &value["contact"] } else { &meta["sender"] };
    let last = &value["last_non_activity_message"];
    let message = if search {
        &value["message"]
    } else if crate::messages::deleted(last) || string(&last["content"]).is_some() {
        last
    } else {
        value["messages"].as_array().and_then(|items| items.last()).unwrap_or(last)
    };
    let preview = if crate::messages::deleted(message) { "Mensagem apagada" }
        else { string(&message["content"]).unwrap_or_default() };
    Ok(Row {
        id: id(&value["id"])?,
        inbox_id: if search && value["inbox"].is_object() { id(&value["inbox"]["id"])? } else { id(&value["inbox_id"])? },
        name: string(&contact["name"]).unwrap_or("Contato").into(),
        avatar_url: crate::avatar::url(&contact["thumbnail"]).or_else(|| crate::avatar::url(&contact["avatar_url"])),
        avatar: None,
        preview: preview.into(),
        preview_message_id: id(&message["id"]).ok(),
        created_at: value["last_activity_at"].as_u64().or_else(|| value["created_at"].as_u64()).unwrap_or_default(),
        status: string(&value["status"]).unwrap_or("unknown").into(),
        unread: value["unread_count"].as_u64().unwrap_or_default(),
        can_reply: !search && value["can_reply"].as_bool() == Some(true),
        contact_id: id(&contact["id"]).ok(),
        team: string(&meta["team"]["name"]).map(str::to_owned),
        assignee: string(&meta["assignee"]["name"]).or_else(|| search.then(|| string(&value["agent"]["name"])).flatten()).map(str::to_owned),
        labels: value["labels"].as_array().into_iter().flatten().filter_map(string).map(str::to_owned).collect(),
    })
}

fn rows(body: &Value, search: bool) -> Result<Vec<Row>> {
    let payload = if search { &body["payload"]["conversations"] } else { &body["data"]["payload"] };
    payload.as_array().ok_or("failed")?.iter().map(|item| row(item, search)).collect()
}

#[tauri::command]
pub async fn list_conversations(state: State<'_, Sessions>, generation: u64, request_id: u64, page: u64, filter: Filter, inbox_id: Option<u64>, search: String) -> Result<Vec<Row>> {
    let search = search.trim();
    if !valid_id(request_id) || !valid_id(page) || inbox_id.is_some_and(|id| !valid_id(id)) || search.len() > 1024 {
        return Err("failed");
    }
    let (route, query) = list_query(page, filter, inbox_id, search);
    let body = state.resource(generation, route, &query, None, Some(request_id)).await?;
    let mut result = rows(&body, !search.is_empty())?;
    state.register_avatars(generation, &mut result).await?;
    Ok(result)
}

#[derive(Serialize)]
pub struct Choice {
    pub(crate) id: u64,
    name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    reactions: bool,
}

pub(crate) fn supports_reactions(item: &Value) -> bool {
    item["channel_type"] == "Channel::Api" && item["additional_attributes"]["wa_reactions"] == 1
}

pub(crate) fn choices(items: &Value) -> Result<Vec<Choice>> {
    items.as_array().ok_or("failed")?.iter().map(|item| Ok(Choice {
        id: id(&item["id"])?, name: string(&item["name"]).ok_or("failed")?.into(),
        reactions: supports_reactions(item),
    })).collect()
}

#[tauri::command]
pub async fn list_inboxes(state: State<'_, Sessions>, generation: u64) -> Result<Vec<Choice>> {
    let body = state.resource(generation, Resource::Inboxes, &[], None, None).await?;
    choices(&body["payload"])
}

pub(crate) async fn detail_body(state: &Sessions, generation: u64, conversation_id: u64) -> Result<Value> {
    if !valid_id(conversation_id) { return Err("failed"); }
    let body = state.resource(generation, Resource::Conversation(conversation_id), &[], None, None).await?;
    if id(&body["id"])? != conversation_id { return Err("failed"); }
    Ok(body)
}

pub(crate) async fn detail(state: &Sessions, generation: u64, conversation_id: u64) -> Result<Row> {
    detail_row(state, generation, &detail_body(state, generation, conversation_id).await?).await
}

pub(crate) async fn detail_row(state: &Sessions, generation: u64, body: &Value) -> Result<Row> {
    let mut result = row(body, false)?;
    state.register_avatars(generation, std::slice::from_mut(&mut result)).await?;
    Ok(result)
}

#[tauri::command]
pub async fn conversation_detail(state: State<'_, Sessions>, generation: u64, conversation_id: u64) -> Result<Row> {
    detail(&state, generation, conversation_id).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryRow { id: u64, subject: String, created_at: u64, status: String }

#[derive(Serialize)]
pub struct ContactHistory {
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phone: Option<String>,
    history: Vec<HistoryRow>,
}

#[tauri::command]
pub async fn contact_history(state: State<'_, Sessions>, generation: u64, contact_id: u64) -> Result<ContactHistory> {
    if !valid_id(contact_id) { return Err("failed"); }
    let contact = state.resource(generation, Resource::Contact(contact_id), &[], None, None).await?;
    let contact = &contact["payload"];
    if id(&contact["id"])? != contact_id { return Err("failed"); }
    let history = state.resource(generation, Resource::History(contact_id), &[], None, None).await?;
    let history = history["payload"].as_array().ok_or("failed")?.iter().map(|item| {
        let id = id(&item["id"])?;
        Ok(HistoryRow {
            id,
            subject: string(&item["subject"]).map(str::to_owned).unwrap_or_else(|| format!("Conversa #{id}")),
            created_at: item["created_at"].as_u64().unwrap_or_default(),
            status: string(&item["status"]).unwrap_or("unknown").into(),
        })
    }).collect::<Result<_>>()?;
    Ok(ContactHistory { email: string(&contact["email"]).map(str::to_owned), phone: string(&contact["phone_number"]).map(str::to_owned), history })
}

fn confirmed_name(body: &Value, contact_id: u64) -> Result<String> {
    let contact = &body["payload"];
    if contact["id"].as_u64() != Some(contact_id) { return Err("uncertain"); }
    string(&contact["name"]).map(str::to_owned).ok_or("uncertain")
}

#[tauri::command]
pub async fn rename_contact(state: State<'_, Sessions>, generation: u64, conversation_id: u64, contact_id: u64, name: String) -> Result<String> {
    let name = name.trim();
    if !valid_id(contact_id) || name.is_empty() || name.chars().count() > 255 || name.contains(char::is_control) {
        return Err("failed");
    }
    if detail(&state, generation, conversation_id).await?.contact_id != Some(contact_id) {
        return Err("conflict");
    }
    let body = state.resource(generation, Resource::RenameContact(contact_id), &[],
        Some(serde_json::json!({ "name": name })), None).await?;
    confirmed_name(&body, contact_id)
}

#[derive(Serialize)]
pub struct Seen { id: u64, unread: u64 }

#[tauri::command]
pub async fn mark_seen(window: tauri::WebviewWindow, state: State<'_, Sessions>, generation: u64, conversation_id: u64) -> Result<Seen> {
    if !valid_id(conversation_id) || !window.is_visible().unwrap_or(false) || !window.is_focused().unwrap_or(false) {
        return Err("failed");
    }
    let body = state.resource(generation, Resource::Seen(conversation_id), &[], None, None).await?;
    let id = id(&body["id"])?;
    if id != conversation_id { return Err("failed"); }
    let unread = body["unread_count"].as_u64().ok_or("failed")?;
    if unread == 0 { crate::desktop::dismiss(window.app_handle(), generation, id); }
    Ok(Seen { id, unread })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rename_requires_the_expected_contact_and_a_confirmed_name() {
        let response = json!({"payload":{"id":17,"name":"José Lima"}});
        assert_eq!(confirmed_name(&response, 17).as_deref(), Ok("José Lima"));
        assert_eq!(confirmed_name(&response, 18), Err("uncertain"));
        assert_eq!(confirmed_name(&json!({"payload":{"id":17,"name":" "}}), 17), Err("uncertain"));
    }

    #[test]
    fn conversations_pending_is_not_an_assignee_and_search_uses_only_page_and_q() {
        assert_eq!(list_query(2, Filter::Pending, Some(3), ""), (Resource::Conversations, vec![
            ("page", "2".into()), ("assignee_type", "all".into()), ("status", "pending".into()),
            ("sort_by", "latest".into()), ("inbox_id", "3".into()),
        ]));
        assert_eq!(list_query(3, Filter::Mine, Some(8), "café"), (Resource::Search, vec![("page", "3".into()), ("q", "café".into())]));
    }

    #[test]
    fn conversations_decode_queue_and_search_without_inventing_reply_permission() {
        let fixture: Value = serde_json::from_str(include_str!("../../tests/fixtures/conversations.json")).unwrap();
        let queue = rows(&fixture["queuePage1"], false).unwrap();
        assert_eq!((queue[0].id, queue[0].unread, queue[0].can_reply), (41, 2, true));
        assert!(rows(&fixture["queuePage3"], false).unwrap().is_empty());
        let search = rows(&json!({"payload":{"conversations":[{
            "id":41,"created_at":25,"contact":{"id":7,"name":"Contato A"},
            "inbox":{"id":3,"name":"Caixa A"},"message":{"content":"Teste"}
        }]}}), true).unwrap().pop().unwrap();
        assert_eq!((search.inbox_id, search.name.as_str(), search.preview.as_str(), search.contact_id), (3, "Contato A", "Teste", Some(7)));
        assert_eq!((search.can_reply, search.status.as_str()), (false, "unknown"));
    }
}
