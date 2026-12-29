//! Keep the model's dialogue independent from the one optional action.
//! There is deliberately no natural-language classifier on the reply.
#[derive(Default, serde::Deserialize)]
pub(super) struct Reply {
    #[serde(default)]
    pub wear: Option<usize>,
    #[serde(default)]
    pub decision: String,
    #[serde(default, alias = "text", alias = "reply", alias = "response")]
    pub line: String,
}

impl Reply {
    pub fn read(raw: &str) -> Self {
        let raw = raw.trim().trim_start_matches('\u{feff}').trim();
        let raw = raw
            .strip_prefix("```json")
            .or_else(|| raw.strip_prefix("```JSON"))
            .or_else(|| raw.strip_prefix("```"))
            .and_then(|body| body.trim_end().strip_suffix("```"))
            .map(str::trim)
            .unwrap_or(raw);
        let mut result = if raw.starts_with('{') {
            // Duplicate protocol fields and trailing content cannot choose
            // an action. When possible, keep only the readable dialogue.
            serde_json::from_str::<Self>(raw).unwrap_or_else(|_| {
                let value = serde_json::Deserializer::from_str(raw)
                    .into_iter::<serde_json::Value>()
                    .next()
                    .and_then(Result::ok);
                let line = value
                    .as_ref()
                    .and_then(|v| {
                        ["line", "text", "reply", "response"]
                            .iter()
                            .find_map(|key| v.get(key)?.as_str())
                    })
                    .unwrap_or_default();
                Self {
                    line: line.into(),
                    ..Self::default()
                }
            })
        } else if raw.starts_with('[') && !raw.starts_with("[[") {
            Self {
                line: serde_json::from_str::<Vec<String>>(raw)
                    .ok()
                    .and_then(|a| a.last().cloned())
                    .unwrap_or_else(|| raw.to_owned()),
                ..Self::default()
            }
        } else {
            Self {
                line: raw.to_owned(),
                ..Self::default()
            }
        };
        // An inline control fragment is never a second command. This
        // presenter uses only the single, typed decision field above.
        super::take_tag(&mut result.line);
        result.line = result.line.trim().to_owned();
        if result.line.is_empty() {
            result.decision.clear();
            result.wear = None;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::Reply;

    #[test]
    fn model_text_is_not_graded_for_style_or_syntax() {
        let line = "好啊！不过帽檐要是歪了，我可就赖你了。\n来，手借我一下。";
        let raw = serde_json::json!({"line":line,"decision":"[[allow:headpat]]","mood":"curious"});
        let reply = Reply::read(&format!("```json\n{raw}\n```"));
        assert_eq!(reply.line, line);
        assert_eq!(reply.decision, "[[allow:headpat]]");
        assert_eq!(Reply::read("嗯，我还在想呢。").line, "嗯，我还在想呢。");
    }

    #[test]
    fn missing_or_multiple_decisions_carry_no_effect_and_no_replacement_text() {
        for sample in [
            r#"{"decision":"one","decision":"two","line":"原话"}"#,
            r#"{"decision":"one","line":"原话"} trailing"#,
            "原话",
            "[[allow:hug]]原话",
        ] {
            let reply = Reply::read(sample);
            assert!(reply.decision.is_empty());
            assert_eq!(reply.line, "原话");
        }
        assert_eq!(Reply::read("[[allow:hug]]").line, "");
    }
}
