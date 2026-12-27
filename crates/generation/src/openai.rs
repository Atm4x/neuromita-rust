use super::MessageTransform;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenAiProtocol {
    Compatible,
    ProxyApi,
    Groq,
    Together,
    Chutes,
    KodikRouter,
    Ollama,
    Mistral,
    OpenRouter,
    Aiio,
    LmStudio,
    Responses,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonOutput {
    Schema,
    Object,
    Prompt,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenAiOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<super::parameter_schema::Document>,
    pub send_temperature: bool,
    pub send_max_output_tokens: bool,
    pub top_p: Option<f32>,
    pub presence_penalty: Option<f32>,
    pub frequency_penalty: Option<f32>,
    pub output: JsonOutput,
    pub reasoning_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<super::openrouter_routing::OpenRouterRouting>,
    #[serde(default)]
    pub stream: bool,
    #[serde(default = "default_retries")]
    pub max_retries: u8,
}

fn default_retries() -> u8 {
    2
}

impl OpenAiProtocol {
    pub fn id(self) -> &'static str {
        match self {
            Self::Compatible
            | Self::ProxyApi
            | Self::Groq
            | Self::Together
            | Self::Chutes
            | Self::KodikRouter
            | Self::Ollama => "openai_compatible_default",
            Self::Mistral => "mistral_default",
            Self::OpenRouter => "openrouter_default",
            Self::Aiio => "aiio_default",
            Self::LmStudio => "lmstudio_default",
            Self::Responses => "openai_responses_default",
        }
    }
    pub fn template_id(self) -> &'static str {
        match self {
            Self::Compatible => "compatible",
            Self::ProxyApi => "proxyapi",
            Self::Groq => "groq",
            Self::Together => "together",
            Self::Chutes => "chutes",
            Self::KodikRouter => "kodikrouter",
            Self::Ollama => "ollama",
            Self::Mistral => "mistral",
            Self::OpenRouter => "openrouter",
            Self::Aiio => "aiio",
            Self::LmStudio => "lmstudio",
            Self::Responses => "openai",
        }
    }
    pub fn dialect(self) -> &'static str {
        if self == Self::Responses {
            "openai_responses"
        } else {
            "openai_chat_completions"
        }
    }

    pub fn options(self) -> OpenAiOptions {
        OpenAiOptions {
            parameters: None,
            send_temperature: true,
            send_max_output_tokens: true,
            top_p: None,
            presence_penalty: None,
            frequency_penalty: None,
            output: match self {
                Self::Aiio => JsonOutput::Prompt,
                Self::OpenRouter => JsonOutput::Object,
                _ => JsonOutput::Schema,
            },
            reasoning_enabled: None,
            routing: (self == Self::OpenRouter)
                .then(super::openrouter_routing::OpenRouterRouting::default),
            stream: false,
            max_retries: default_retries(),
        }
    }
    pub fn transforms(self) -> Vec<MessageTransform> {
        match self {
            Self::Mistral => vec![
                MessageTransform::EnsureAlternatingRoles,
                MessageTransform::EnsureLastMessageUser {
                    fallback_user_text: ".".into(),
                },
            ],
            Self::Aiio => vec![MessageTransform::SystemToUserPrefix {
                tag: "[SYSTEM CONTEXT]".into(),
            }],
            _ => Vec::new(),
        }
    }
}
