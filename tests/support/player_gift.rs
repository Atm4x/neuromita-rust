use neuromita::{
    generation::GenerationInput,
    request::TurnIntent,
    timeline::{EventId, domain::EventKind},
};
use serde_json::{Value, json};
use uuid::Uuid;

pub fn offer(token: &str, context: Value) -> Value {
    json!({
        "action":"create_task", "req_id":Uuid::new_v4().simple().to_string(),
        "type":"react", "sender":"Player", "character":"Kind", "participants":[],
        "data":{
            "player_gift_offer_id":token, "observer_character_id":"Kind",
            "reason_type":"PlayerItemOffer", "react_level":"Answer",
            "reason_content":format!("The player offers you an Arcade blaster. offer_id={token}")
        },
        "context":context
    })
}

pub fn assert_reaction(input: &GenerationInput, task: &Value) {
    let id = EventId(Uuid::parse_str(task["req_id"].as_str().unwrap()).unwrap());
    assert_eq!(input.context.focus.intent, TurnIntent::React(id));
    let token = task["data"]["player_gift_offer_id"].as_str().unwrap();
    let runtime = input.context.runtime_context.as_ref().unwrap();
    assert_eq!(runtime.world["player_gift_offer_id"], token);
    let events = input.context.view.world_events();
    let mut offers = events.iter().filter(|event| {
        event
            .payload
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| text.contains(token))
    });
    let event = offers.next().expect("private gift event");
    assert_eq!(event.event_id, id);
    assert_eq!(event.kind, EventKind::UnityEvent);
    assert_eq!(
        event.payload["text"],
        format!(
            "[PlayerItemOffer] {}",
            task["data"]["reason_content"].as_str().unwrap()
        )
    );
    assert!(offers.next().is_none(), "duplicated offer");
    let messages = input.context.view.messages();
    assert!(
        messages
            .iter()
            .all(|message| message.event_id != id && !message.content.contains(token))
    );
}
