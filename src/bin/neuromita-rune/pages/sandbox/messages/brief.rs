use super::{El, State, c, col, i18n, label, row};
use serde_json::{Map, Value};

struct Card {
    title: String,
    quote: Option<String>,
    lines: Vec<String>,
    accent: &'static str,
}

struct Brief {
    changes: [Option<f64>; 3],
    cards: Vec<Card>,
}

fn display(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.trim().to_owned(),
        Value::Array(values) => values
            .iter()
            .map(display)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(fields) => fields
            .iter()
            .filter_map(|(key, value)| line(key, display(value)))
            .collect::<Vec<_>>()
            .join(" · "),
        other => other.to_string(),
    }
}

fn field(key: &str, value: &Value) -> String {
    if key == "intents"
        && let Some(items) = value.as_array()
    {
        return items
            .iter()
            .map(|item| {
                let Some(name) = item.get("type").and_then(Value::as_str) else {
                    return display(item);
                };
                let payload = item.get("payload").unwrap_or(&Value::Null);
                let decoded = payload
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .filter(|v| v.is_object() || v.is_array());
                let args = display(decoded.as_ref().unwrap_or(payload));
                if args.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name} ({args})")
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
    }
    display(value)
}

fn line(key: &str, text: String) -> Option<String> {
    (!text.is_empty()).then(|| format!("{}  ·  {text}", key.replace('_', " ")))
}

fn lines(fields: &Map<String, Value>) -> Vec<String> {
    fields
        .iter()
        .filter_map(|(key, value)| line(key, field(key, value)))
        .collect()
}

fn parse(source: &str) -> Option<Brief> {
    let mut root = serde_json::from_str::<Map<String, Value>>(source).ok()?;
    let changes = ["attitude_change", "boredom_change", "stress_change"].map(|key| {
        let number = root.get(key)?.as_f64()?;
        root.remove(key);
        Some(number)
    });
    let mut cards = Vec::new();
    if let Some(segments) = root.remove("segments") {
        let Value::Array(items) = segments else {
            return None;
        };
        for (index, item) in items.into_iter().enumerate() {
            let Value::Object(mut fields) = item else {
                return None;
            };
            let quote = fields
                .remove("text")
                .map(|v| display(&v))
                .filter(|s| !s.is_empty())
                .map(|text| {
                    if text.chars().count() > 120 {
                        format!("«{}…»", text.chars().take(119).collect::<String>())
                    } else {
                        format!("«{text}»")
                    }
                });
            let lines = lines(&fields);
            if quote.is_some() || !lines.is_empty() {
                cards.push(Card {
                    title: format!("Seg {}", index + 1),
                    quote,
                    lines,
                    accent: "#60A5FA",
                });
            }
        }
    }
    for (key, value) in root {
        let accent = match key.as_str() {
            k if k.starts_with("memory_") => "#34D399",
            k if k.starts_with("reminder_") || k.starts_with("timer_") => "#FBBF24",
            "entities" | "relations" => "#38BDF8",
            _ => "#C4B5FD",
        };
        let rows = match &value {
            Value::Object(fields) => lines(fields),
            Value::Array(items) => items
                .iter()
                .map(display)
                .filter(|s| !s.is_empty())
                .collect(),
            _ => vec![display(&value)],
        };
        if rows.iter().any(|s| !s.is_empty()) {
            cards.push(Card {
                title: key.replace('_', " "),
                quote: None,
                lines: rows,
                accent,
            });
        }
    }
    (!cards.is_empty() || changes.iter().any(Option::is_some)).then_some(Brief { changes, cards })
}

fn delta(value: f64) -> (String, &'static str) {
    if value == 0.0 {
        ("±0".into(), "#9CA3AF")
    } else {
        (
            format!("{value:+}"),
            if value > 0.0 { "#34D399" } else { "#F87171" },
        )
    }
}

pub(super) fn panel(
    s: &State,
    size: f32,
    copy_key: String,
    source: impl Fn(&State) -> Option<&str> + 'static,
) -> Option<El> {
    let brief = parse(source(s)?)?;
    let mut body = col().w_full().min_w(0.0).gap(6.0);
    if brief.changes.iter().any(Option::is_some) {
        let stats = [
            (
                s.t(i18n("rune.session-panel.attitude", "Отношение")),
                "#F472B6",
            ),
            (s.t(i18n("rune.session-panel.boredom", "Скука")), "#A78BFA"),
            (s.t(i18n("rune.session-panel.stress", "Стресс")), "#FBBF24"),
        ];
        let mut badges = row().w_full().flex_wrap().gap(6.0);
        for ((title, color), change) in stats.into_iter().zip(brief.changes) {
            let Some(change) = change else { continue };
            let (value, tint) = delta(change);
            badges = badges.child(
                row()
                    .gap(5.0)
                    .padding(5.0)
                    .radius(6.0)
                    .fill(c("#FFFFFF0D"))
                    .border(1.0, c("#FFFFFF1A"))
                    .child(label(title, size, 600.0, color))
                    .child(label(value, size, 700.0, tint)),
            );
        }
        body = body.child(badges);
    }
    for card in brief.cards {
        let mut block = col()
            .w_full()
            .min_w(0.0)
            .padding(9.0)
            .gap(4.0)
            .radius(8.0)
            .fill(c(&format!("{}0D", card.accent)))
            .border(1.0, c(&format!("{}33", card.accent)))
            .child(label(card.title, size, 650.0, card.accent).wrap_anywhere());
        if let Some(quote) = card.quote {
            block = block.child(
                label(quote, size, 500.0, "#E5E7EB")
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
        for line in card.lines {
            block = block.child(
                label(line, size, 400.0, "#B6BECC")
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
        body = body.child(block);
    }
    let caption = s.t(i18n("rune.diagnostics.copy-json", "Копировать JSON"));
    let copy = rune_kit::headless::Button::new(
        label(&caption, size, 600.0, "#C4B5FD")
            .key(copy_key)
            .padding(6.0)
            .radius(6.0)
            .hover_fill(c(super::SETTINGS_HEADER_HOVER))
            .focus_ring(2.0, 1.0, c(super::ACCENT)),
    )
    .label(caption)
    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
        if let Some(text) = source(s) {
            tx.copy(text.to_owned());
        }
        tx.live_only();
    })
    .build();
    Some(body.child(row().child(copy)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_button_preserves_the_entire_archive_string() {
        const SOURCE: &str = r#"{
          "segments":[{"text":"Длинная реплика, которая заведомо превышает лимит карточки и должна полностью попасть в буфер обмена, включая завершающие слова и символы. Конец!",
          "intents":[{"type":"actor.look_at_target","payload":"{\"target\":\"player\"}"}]}],
          "extra":1e+07, "extra":"\u0041", "empty":[]
        }"#;
        let mut rt = rune::Runtime::new(
            State::fixture(),
            |s, _| panel(s, 13.0, "brief-copy".into(), |_| Some(SOURCE)).unwrap(),
            (640.0, 480.0),
            rune::Env::new(true, 1.0),
        );
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.016);
        let (x, y) = rt.find("brief-copy").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert_eq!(clipboard.text().unwrap().as_str(), SOURCE);
    }

    #[test]
    fn separates_segments_actions_and_state() {
        let source = r#"{
            "segments":[
                {"text":"Снимаешь?", "emotions":["smileobv"], "idle_animations":["posing"],
                 "intents":[{"type":"actor.look_at_target","payload":"{\"target\":\"player\"}"}]},
                {"text":"Да.", "allow_sleep":false, "hint":"", "animations":[]}
            ],
            "attitude_change":1,"boredom_change":-0.5,"stress_change":0,
            "working_state":{"focus":"Camera","next_steps":["Keep secret","Smile"]}
        }"#;
        let brief = parse(source).unwrap();
        assert_eq!(
            brief.changes.map(|v| delta(v.unwrap()).0),
            ["+1", "-0.5", "±0"]
        );
        let [first, second, state] = brief.cards.as_slice() else {
            panic!()
        };
        assert_eq!(first.title, "Seg 1");
        assert_eq!(first.quote.as_deref(), Some("«Снимаешь?»"));
        assert_eq!(
            first.lines,
            [
                "emotions  ·  smileobv",
                "idle animations  ·  posing",
                "intents  ·  actor.look_at_target (target  ·  player)"
            ]
        );
        assert_eq!(second.title, "Seg 2");
        assert_eq!(second.lines, ["allow sleep  ·  false"]);
        assert_eq!(
            state.lines,
            ["focus  ·  Camera", "next steps  ·  Keep secret, Smile"]
        );
    }

    #[test]
    fn truncates_only_the_preview_and_supports_object_payloads() {
        let source = serde_json::json!({"segments":[{"text":"Я".repeat(150),
            "intents":[{"type":"move", "payload":{"distance":2}}]}]})
        .to_string();
        let brief = parse(&source).unwrap();
        let card = &brief.cards[0];
        assert_eq!(card.quote, Some(format!("«{}…»", "Я".repeat(119))));
        assert_eq!(card.lines, ["intents  ·  move (distance  ·  2)"]);
        assert!(source.contains(&"Я".repeat(150)));
        assert_eq!(brief.changes, [None; 3]);
    }

    #[test]
    fn unusable_answers_keep_the_original_view() {
        for source in [
            "обычный текст",
            "{",
            "[]",
            "{}",
            r#"{"segments":[null]}"#,
            r#"{"segments":[]}"#,
        ] {
            assert!(parse(source).is_none());
        }
    }
}
