use super::*;
use crate::{assignment::{Change, Status, apply}, http::Resource::*};

fn request(route: crate::http::Resource, body: Option<Value>, status: u16, response: Value) -> Step {
    step(Route::Account(11, route), Some(T), body, Ok(Reply::test(status, response, None)))
}

async fn change(steps: Vec<Step>, change: Change) -> Result<Value> {
    let s = sessions([begin(accepted()), profile(11,T,None)].into_iter().chain(steps), Ok(None));
    let generation = confirmed(login(&s, false).await, 11).generation;
    apply(&s, generation, 41, change).await.map(|row| serde_json::to_value(row).unwrap())
}

#[test]
fn assignment_label_preserves_other_labels_and_returns_concurrent_additions() {
    tauri::async_runtime::block_on(async {
        let before = json!({"id":41,"inbox_id":3,"labels":["outra","urgente"]});
        let after = json!({"id":41,"inbox_id":3,"labels":["nova","outra"]});
        let result = change(vec![
            request(Labels, None, 200, json!({"payload":[{"title":"urgente"}]})),
            request(Conversation(41), None, 200, before),
            request(SetLabels(41), Some(json!({"labels":["outra"]})), 200, json!({"payload":["outra"]})),
            request(Conversation(41), None, 200, after),
        ], Change::Label { label: "urgente".into(), add: false }).await.unwrap();
        assert_eq!(result["labels"], json!(["nova","outra"]));
    });
}

#[test]
fn assignment_rejects_unlisted_agent_and_lost_access_after_transfer() {
    tauri::async_runtime::block_on(async {
        let before = || request(Conversation(41), None, 200, json!({"id":41,"inbox_id":3}));
        assert_eq!(change(vec![before(), request(Agents, None, 200, json!({"payload":[]}))],
            Change::Agent { id: 5 }).await, Err("conflict"));
        for status in [403, 404] {
            assert_eq!(change(vec![before(),
                request(Agents, None, 200, json!({"payload":[{"id":5,"name":"Ana"}]})),
                request(Assign(41), Some(json!({"assignee_id":5})), 200, json!({"id":5})),
                request(Conversation(41), None, status, Value::Null),
            ], Change::Agent { id: 5 }).await, Err("forbidden"));
        }
    });
}

#[test]
fn assignment_reconciles_ambiguous_post_once_and_detects_concurrent_status() {
    tauri::async_runtime::block_on(async {
        let before = || request(Conversation(41), None, 200, json!({"id":41,"inbox_id":3,"status":"open"}));
        let post = |status| request(ToggleStatus(41), Some(json!({"status":"resolved","snoozed_until":null})),
            status, json!({"payload":{"current_status":"resolved"}}));
        let resolve = || Change::Status { status: Status::Resolved };
        assert_eq!(change(vec![before(), post(200), before()], resolve()).await, Err("conflict"));
        let after = request(Conversation(41), None, 200, json!({"id":41,"inbox_id":3,"status":"resolved"}));
        assert_eq!(change(vec![before(), post(502), after], resolve()).await.unwrap()["status"], "resolved");
    });
}
