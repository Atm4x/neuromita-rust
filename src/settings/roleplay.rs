use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleplayMode {
    #[default]
    Off,
    Subtle,
    Expressive,
    Full,
}

impl RoleplayMode {
    pub(crate) fn instruction(self) -> Option<String> {
        let style = match self {
            Self::Off => return None,
            Self::Subtle => {
                "Default to dialogue. Add an occasional short gesture when it adds meaning."
            }
            Self::Expressive => {
                "Use short action beats when they express emotion, intent or reaction. Keep the dialogue moving."
            }
            Self::Full => {
                "Develop the character's actions across several beats where appropriate. A purely nonverbal reply is allowed."
            }
        };
        Some(format!(
            "[Roleplay Actions]\nIn each segment's text, write spoken dialogue in plain text and put each fictional action inside single asterisks on one line. This text format applies when earlier instructions limit segment text to speech. Use available game actions through the normal fields or intents. Narrate only when there is no matching available action. Do not narrate an action already sent to or reported by the game. A narrated action does not change game state.\n{style}\n[/Roleplay Actions]"
        ))
    }

    pub(crate) fn spoken_text(self, text: &str) -> std::sync::Arc<str> {
        if self == Self::Off {
            return text.into();
        }
        let bytes = text.as_bytes();
        let mut asterisks = text.match_indices('*').map(|(index, _)| index).peekable();
        let mut plain = String::new();
        let mut copied = 0;
        while let Some(open) = asterisks.next() {
            let Some(&close) = asterisks.peek() else {
                break;
            };
            if (open > 0 && matches!(bytes[open - 1], b'\\' | b'*'))
                || bytes.get(close + 1) == Some(&b'*')
            {
                continue;
            }
            let action = &text[open + 1..close];
            if action.contains(['\n', '\r'])
                || !action.chars().next().is_some_and(|c| !c.is_whitespace())
                || action.ends_with(char::is_whitespace)
            {
                continue;
            }
            plain.push_str(&text[copied..open]);
            plain.push(' ');
            copied = close + 1;
            asterisks.next();
        }
        plain.push_str(&text[copied..]);
        plain.trim().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_spoken_text_reaches_voice_in_roleplay_modes() {
        let mode = RoleplayMode::Full;
        for (original, spoken) in [
            ("Привет. *Поправляет рукав.*", "Привет."),
            ("*Кивает.*", ""),
            ("**Важно**: 2 * 3", "**Важно**: 2 * 3"),
            (r"\*literal* and *nods*hello", r"\*literal* and  hello"),
            ("*line\nbreak*", "*line\nbreak*"),
        ] {
            assert_eq!(mode.spoken_text(original).as_ref(), spoken);
            assert_eq!(RoleplayMode::Off.spoken_text(original).as_ref(), original);
        }
    }
}
