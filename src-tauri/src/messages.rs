use crate::{conversations::{detail, id}, http::Resource, session::{Sessions, valid_id}};
use serde::Serialize;
use serde_json::{Value, json};
use tauri::State;

type Result<T, E = &'static str> = std::result::Result<T, E>;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Msg {
    pub(crate) id: u64,
    pub(crate) conversation_id: u64,
    pub(crate) created_at: u64,
    pub(crate) author: String,
    pub(crate) text: String,
    has_text: bool,
    deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    sender_id: Option<u64>,
    pub(crate) kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) echo_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reaction: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<crate::media::Attachment>,
}

fn allowed_reaction(emoji: &str) -> bool {
    matches!(emoji, "" | "👍" | "❤️" | "😂" | "😮" | "😢" | "🙏" | "👎" | "🔥" | "🎉" | "👏")
}

fn reaction(attrs: &Value) -> Option<Value> {
    id(&attrs["in_reply_to"]).ok()?;
    let event = &attrs["wa_reaction"];
    let actor = event["actor"].as_str()?;
    let emoji = event["emoji"].as_str()?;
    let kind = event["kind"].as_str()?;
    if event["v"] != 1 || actor.is_empty() || actor.len() > 128 || emoji.len() > 128
        || actor.contains(char::is_control) || emoji.contains(char::is_control) { return None; }
    let mut result = json!({"actor":actor, "emoji":emoji, "kind":kind});
    match kind {
        "received" => {
            if let Some(label) = event["label"].as_str().filter(|s| s.len() <= 256) { result["label"] = json!(label); }
            if let Ok(ms) = id(&event["timestamp_ms"]) { result["timestamp_ms"] = json!(ms); }
        }
        "request" | "confirmed" | "failed" if actor == "self" && allowed_reaction(emoji) => {
            if kind != "request" { result["request_id"] = json!(id(&event["request_id"]).ok()?); }
        }
        _ => return None,
    }
    Some(result)
}

pub(crate) fn deleted(item: &Value) -> bool {
    item["content_attributes"]["deleted"] == true
}

fn sender_id(item: &Value) -> Option<u64> {
    if item["message_type"].as_u64() != Some(1) { return None; }
    let sender = &item["sender"];
    let mut types = [sender.get("type"), item.get("sender_type")].into_iter().flatten();
    if !types.next()?.as_str()?.eq_ignore_ascii_case("user")
        || types.any(|t| !t.as_str().is_some_and(|s| s.eq_ignore_ascii_case("user"))) { return None; }
    let user = id(sender.get("id").unwrap_or(&item["sender_id"])).ok()?;
    if item.get("sender_id").is_some_and(|v| v.as_u64() != Some(user)) { return None; }
    Some(user)
}

pub(crate) fn decode_message(value: &Value, expected_conversation_id: u64) -> Result<Msg> {
    let conversation_id = id(&value["conversation_id"])?;
    if conversation_id != expected_conversation_id { return Err("failed"); }
    let message_type = value["message_type"].as_u64().ok_or("failed")?;
    let private = value["private"].as_bool().ok_or("failed")?;
    let kind = match (message_type, private) {
        (2, _) => "activity",
        (1, true) => "note",
        (0, false) => "incoming",
        (1 | 3, false) => "outgoing",
        _ => return Err("failed"),
    };
    let deleted = deleted(value);
    let files = value["attachments"].as_array().filter(|_| !deleted);
    let attachment = files.is_some_and(|items| !items.is_empty());
    let attachments = files.into_iter().flatten().filter_map(crate::media::metadata).collect::<Vec<_>>();
    let text = match value.get("content") {
        _ if deleted => String::new(),
        Some(Value::String(text)) if !text.is_empty() || !attachment => text.clone(),
        Some(Value::Null | Value::String(_)) | None if !attachments.is_empty() => String::new(),
        Some(Value::Null | Value::String(_)) | None if attachment => "Anexo (visualização indisponível)".into(),
        Some(Value::Null) => String::new(),
        _ => return Err("failed"),
    };
    let author = value["sender"]["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(match kind {
        "incoming" => "Contato", "activity" => "Sistema", _ => "Atendimento",
    });
    Ok(Msg {
        id: id(&value["id"])?, conversation_id,
        created_at: value["created_at"].as_u64().filter(|t| *t <= 8_640_000_000_000).ok_or("failed")?,
        author: author.into(), text, kind,
        sender_id: sender_id(value), deleted,
        has_text: !deleted && value["content"].as_str().is_some_and(|text| !text.trim().is_empty()),
        echo_id: value["echo_id"].as_str().filter(|s| valid_echo(s)).map(str::to_owned),
        status: value["status"].as_str().map(str::to_owned),
        reply_to: id(&value["content_attributes"]["in_reply_to"]).ok().filter(|_| !deleted),
        reaction: if kind == "note" && !deleted { reaction(&value["content_attributes"]) } else { None },
        attachments,
    })
}

fn cursor(before: Option<u64>, after: Option<u64>) -> Result<Vec<(&'static str, String)>> {
    match (before, after) {
        (None, None) => Ok(vec![]),
        (Some(id), None) if valid_id(id) => Ok(vec![("before", id.to_string())]),
        (None, Some(id)) if id == 0 || valid_id(id) => Ok(vec![("after", id.to_string())]),
        // Chatwoot clamps between bounds to a signed 32-bit message ID.
        (Some(hi), Some(lo)) if lo > 0 && lo < hi && hi <= 2_147_483_647 =>
            Ok(vec![("after", lo.to_string()), ("before", hi.to_string())]),
        _ => Err("failed"),
    }
}

fn decode_page(body: &Value, conversation_id: u64) -> Result<Vec<Msg>> {
    let mut messages = body["payload"].as_array().ok_or("failed")?.iter()
        .map(|value| decode_message(value, conversation_id)).collect::<Result<Vec<_>>>()?;
    messages.sort_by_key(|message| message.id);
    messages.dedup_by_key(|message| message.id);
    messages.sort_unstable_by_key(|message| (message.created_at, message.id));
    Ok(messages)
}

#[tauri::command]
pub async fn conversation_messages(state: State<'_, Sessions>, generation: u64, conversation_id: u64, before: Option<u64>, after: Option<u64>) -> Result<Vec<Msg>> {
    if !valid_id(conversation_id) { return Err("failed"); }
    let body = state.resource(generation, Resource::Messages(conversation_id), &cursor(before, after)?, None, None).await?;
    decode_page(&body, conversation_id)
}

fn valid_echo(echo: &str) -> bool {
    !echo.is_empty() && echo.len() <= 128 && echo.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn validate_send(text: &str, echo_id: &str, media: bool) -> Result<()> {
    if (!media && text.trim().is_empty()) || text.len() > 100_000 || text.contains('\0') || !valid_echo(echo_id) { return Err("failed"); }
    Ok(())
}

fn quote(item: &Value, private: bool) -> Result<Value> {
    let source_private = item["private"].as_bool().ok_or("failed")?;
    if !private && source_private { return Err("failed"); }
    Ok(json!({"in_reply_to": id(&item["id"])?}))
}

fn correlate(mut message: Msg, private: bool, echo_id: &str) -> Result<Msg> {
    if message.kind != if private { "note" } else { "outgoing" }
        || message.echo_id.as_deref().is_some_and(|echo| echo != echo_id) {
        return Err("uncertain");
    }
    if message.echo_id.is_none() { message.echo_id = Some(echo_id.into()); }
    Ok(message)
}

pub(crate) async fn history_item(state: &Sessions, generation: u64, conversation: u64, message: u64) -> Result<Value> {
    if !valid_id(conversation) || !valid_id(message) { return Err("failed"); }
    let query = [("after", (message - 1).to_string())];
    let mut body = state.resource(generation, Resource::Messages(conversation), &query, None, None).await?;
    body["payload"].as_array_mut().and_then(|items| items.iter_mut().find(|item|
        item["id"].as_u64() == Some(message) && item["conversation_id"].as_u64() == Some(conversation)))
        .filter(|item| !deleted(item)).map(Value::take).ok_or("failed")
}

#[tauri::command]
pub async fn react_message(state: State<'_, Sessions>, generation: u64, conversation_id: u64, message_id: u64, emoji: String) -> Result<Msg> {
    if !allowed_reaction(&emoji) || !valid_id(message_id) { return Err("failed"); }
    let row = detail(&state, generation, conversation_id).await?;
    if !row.can_reply { return Err("failed"); }
    let inboxes = state.resource(generation, Resource::Inboxes, &[], None, None).await?;
    if !inboxes["payload"].as_array().is_some_and(|items| items.iter().any(|item|
        item["id"] == row.inbox_id && crate::conversations::supports_reactions(item))) { return Err("failed"); }
    let target = history_item(&state, generation, conversation_id, message_id).await?;
    if target["private"] != false || !matches!(target["message_type"].as_u64(), Some(0 | 1 | 3)) { return Err("failed"); }
    let text = if emoji.is_empty() { "Solicitação: remover reação do WhatsApp".into() }
        else { format!("Solicitação de reação no WhatsApp: {emoji}") };
    let payload = json!({"private":true, "message_type":"outgoing", "content":text,
        "content_attributes":{"in_reply_to":message_id, "wa_reaction":{"v":1,"kind":"request","actor":"self","emoji":emoji}}});
    let body = state.resource(generation, Resource::Send(conversation_id), &[], Some(payload), None).await?;
    let ack = decode_message(&body, conversation_id).map_err(|_| "uncertain")?;
    if ack.reply_to != Some(message_id) || !ack.reaction.as_ref().is_some_and(|r| r["kind"] == "request" && r["emoji"] == emoji) {
        return Err("uncertain");
    }
    Ok(ack)
}

pub(crate) async fn delete(state: &Sessions, generation: u64, conversation: u64, message: u64) -> Result<()> {
    let item = history_item(state, generation, conversation, message).await?;
    if sender_id(&item) != Some(state.user_id(generation).await?) { return Err("failed"); }
    state.resource(generation, Resource::DeleteMessage(conversation, message), &[], None, None).await?;
    Ok(())
}

#[tauri::command]
pub async fn delete_message(state: State<'_, Sessions>, generation: u64, conversation_id: u64, message_id: u64) -> Result<()> {
    delete(&state, generation, conversation_id, message_id).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn send_message(state: State<'_, Sessions>, generation: u64, conversation_id: u64, text: String,
    private: bool, echo_id: String, reply_to: Option<u64>, upload_id: Option<String>) -> Result<Msg> {
    let upload = if let Some(key) = upload_id {
        Some(state.with_upload(Some(generation), |slot|
            crate::media::consume(slot, &key, conversation_id, private)).await?)
    } else { None };
    send(&state, generation, conversation_id, &text, private, &echo_id, (reply_to, upload)).await
}

#[cfg(test)]
pub(crate) async fn send_text(state: &Sessions, generation: u64, conversation_id: u64, text: &str, private: bool, echo_id: &str) -> Result<Msg> {
    send(state, generation, conversation_id, text, private, echo_id, (None, None)).await
}

async fn send(state: &Sessions, generation: u64, conversation_id: u64, text: &str, private: bool,
    echo_id: &str, (reply_to, upload): (Option<u64>, Option<reqwest::multipart::Part>)) -> Result<Msg> {
    if !valid_id(conversation_id) { return Err("failed"); }
    validate_send(text, echo_id, upload.is_some())?;
    let attributes = if let Some(target) = reply_to {
        let item = history_item(state, generation, conversation_id, target).await?;
        Some(quote(&item, private)?)
    } else { None };
    if !private && !detail(state, generation, conversation_id).await?.can_reply { return Err("failed"); }
    let resource = Resource::Send(conversation_id);
    let body = if let Some(part) = upload {
        let mut form = reqwest::multipart::Form::new().part("attachments[]", part)
            .text("private", private.to_string()).text("echo_id", echo_id.to_owned());
        if !text.is_empty() { form = form.text("content", text.to_owned()); }
        if let Some(attributes) = attributes { form = form.text("content_attributes", attributes.to_string()); }
        state.request_resource(generation, resource, &[], None, None, Some(form)).await?
    } else {
        let mut payload = json!({"content":text,"private":private,"echo_id":echo_id});
        if let Some(attributes) = attributes { payload["content_attributes"] = attributes; }
        state.resource(generation, resource, &[], Some(payload), None).await?
    };
    if body.get("echo_id").is_some_and(|value| !value.is_null() && value.as_str() != Some(echo_id)) {
        return Err("uncertain");
    }
    if let Ok(message) = decode_message(&body, conversation_id) {
        return correlate(message, private, echo_id);
    }
    // A partial acknowledgement is not a second send. Read the acknowledged ID once.
    let message_id = id(&body["id"]).map_err(|_| "uncertain")?;
    if body["conversation_id"].as_u64() != Some(conversation_id)
        || body["private"].as_bool() != Some(private)
        || body["echo_id"].as_str() != Some(echo_id) { return Err("uncertain"); }
    let query = cursor(None, message_id.checked_sub(1).filter(|id| *id > 0))?;
    let history = state.resource(generation, Resource::Messages(conversation_id), &query, None, None).await
        .map_err(|err| if matches!(err, "stale" | "session") { err } else { "uncertain" })?;
    let message = history["payload"].as_array().and_then(|items| items.iter().find(|item| item["id"].as_u64() == Some(message_id))).ok_or("uncertain")?;
    correlate(decode_message(message, conversation_id).map_err(|_| "uncertain")?, private, echo_id)
}

#[cfg(test)]
#[test]
fn media_quote_and_metadata_never_expose_private_source_or_signed_url() {
    let item = json!({"id":5,"private":true});
    assert_eq!(quote(&item, false), Err("failed"));
    assert_eq!(quote(&item, true).unwrap(), json!({"in_reply_to":5}));
    let message = json!({"id":6,"conversation_id":41,"message_type":1,"private":true,"created_at":1,
        "content_attributes":{"in_reply_to":5},
        "attachments":[{"id":10,"file_type":"image","content_type":"image/png","data_url":"secret"}]});
    let dto = serde_json::to_value(decode_message(&message, 41).unwrap()).unwrap();
    assert_eq!(dto["replyTo"], 5);
    assert_eq!(dto["attachments"], json!([{"id":10,"kind":"image","name":"anexo-10.png"}]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleted_message_redacts_content_attachments_and_preview() {
        let mut item = json!({"id":6,"conversation_id":41,"message_type":1,"private":true,"created_at":1,
            "sender":{"type":"user","id":7},"content":"segredo","content_attributes":{"in_reply_to":5},
            "attachments":[{"id":10,"file_type":"image","content_type":"image/png","data_url":"secret"}]});
        let dto = serde_json::to_value(decode_message(&item, 41).unwrap()).unwrap();
        assert_eq!(dto["senderId"], 7);
        assert_eq!(dto["hasText"], true);
        item["content_attributes"]["deleted"] = json!(true);
        let dto = serde_json::to_value(decode_message(&item, 41).unwrap()).unwrap();
        assert_eq!(dto["deleted"], true);
        assert_eq!(dto["hasText"], false);
        assert_eq!(dto["text"], "");
        assert!(dto.get("attachments").is_none() && dto.get("replyTo").is_none());
        let row = crate::conversations::row(&json!({"id":41,"inbox_id":3,"last_non_activity_message":item}), false).unwrap();
        let preview = serde_json::to_value(row).unwrap();
        assert_eq!(preview["preview"], "Mensagem apagada");
        assert_eq!(preview["previewMessageId"], 6);
    }

    #[test]
    fn messages_reactions_require_opt_in_and_private_linked_events() {
        let mut inbox = json!({"channel_type":"Channel::Api"});
        assert!(!crate::conversations::supports_reactions(&inbox));
        inbox["additional_attributes"] = json!({"wa_reactions":1});
        assert!(crate::conversations::supports_reactions(&inbox));
        let mut item = json!({"id":9,"conversation_id":7,"created_at":100,"message_type":1,"private":true,
            "content":"ok","content_attributes":{"in_reply_to":4,"wa_reaction":{"v":1,"kind":"confirmed","actor":"self","emoji":"","request_id":8,"secret":true}}});
        let event = |v: &Value| decode_message(v,7).unwrap().reaction;
        assert_eq!(event(&item), Some(json!({"kind":"confirmed","actor":"self","emoji":"","request_id":8})));
        item["private"] = json!(false);
        assert!(event(&item).is_none());
        item["private"] = json!(true);
        item["content_attributes"]["wa_reaction"]["emoji"] = json!("ordinary text");
        assert!(event(&item).is_none());
        item["content_attributes"]["wa_reaction"] = json!({"v":1,"kind":"received","actor":"contact","emoji":"🥳","timestamp_ms":123});
        assert_eq!(event(&item).unwrap()["timestamp_ms"], 123);
        item["content_attributes"]["deleted"] = json!(true);
        assert!(event(&item).is_none());
    }

    #[test]
    fn messages_reject_double_cursor_and_normalize_overlapping_history() {
        assert_eq!(cursor(Some(10), Some(5)).unwrap(), vec![("after", "5".into()), ("before", "10".into())]);
        assert_eq!(cursor(Some(5), Some(5)), Err("failed"));
        assert_eq!(cursor(Some(4), Some(5)), Err("failed"));
        assert_eq!(cursor(Some(2_147_483_648), Some(5)), Err("failed"));
        assert_eq!(cursor(None, Some(0)).unwrap(), vec![("after", "0".into())]);
        assert_eq!(cursor(Some(0), None), Err("failed"));
        assert_eq!(cursor(Some(10), Some(0)), Err("failed"));
        assert_eq!(cursor(None, Some(5)).unwrap(), vec![("after", "5".into())]);
        let fixture: Value = serde_json::from_str(include_str!("../../tests/fixtures/conversations.json")).unwrap();
        let items = &fixture["after5"]["payload"];
        let page = json!({"payload":[items[1], items[0], items[0]]});
        assert_eq!(decode_page(&page, 41).unwrap().iter().map(|msg| msg.id).collect::<Vec<_>>(), [5, 12]);
        assert!(decode_page(&page, 42).is_err());
    }

    #[test]
    fn messages_never_apply_partial_events_or_correlate_by_text() {
        let fixture: Value = serde_json::from_str(include_str!("../../tests/fixtures/messages.json")).unwrap();
        assert!(decode_message(&fixture["roomMessages"][0]["data"], 41).is_err());
        let message = decode_message(&fixture["textResponse"], 41).unwrap();
        assert!(correlate(message.clone(), true, "teste-envio-1").is_err());
        assert!(correlate(message.clone(), false, "outro-eco").is_err());
        assert_eq!(correlate(message, false, "teste-envio-1").unwrap().id, 900);
        assert!(validate_send("   ", "teste-envio-1", false).is_err());
        assert!(validate_send("", "teste-envio-1", true).is_ok());
        let mut attachment = fixture["textResponse"].clone();
        attachment["content"] = Value::Null;
        attachment["attachments"] = json!([{"id":13,"data_url":"https://example.invalid/synthetic"}]);
        let placeholder = decode_message(&attachment, 41).unwrap();
        assert_eq!(placeholder.text, "Anexo (visualização indisponível)");
        assert!(!placeholder.has_text);
    }
}
