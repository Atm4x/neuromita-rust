use super::{Book, Connection, UseFor, camera_allowed, local};
use crate::generation::{
    CredentialReference,
    openai::{JsonOutput, NativeVision, OpenAiPresetDefinition, OpenAiProtocol, OpenAiTemplate},
};
use uuid::Uuid;

pub struct RuntimeSelection {
    pub revision: Uuid,
    pub chat: OpenAiTemplate,
    pub vision: NativeVision,
    pub endpoint: String,
}

impl Connection {
    fn template(&self, camera: bool) -> Result<OpenAiTemplate, String> {
        let protocol = OpenAiProtocol::Compatible;
        let mut options = protocol.options();
        options.output = JsonOutput::Text;
        let def = OpenAiPresetDefinition {
            protocol,
            options,
            transforms: protocol.transforms(),
            endpoint: self.endpoint.to_string(),
            model: self.model.clone(),
            credential: self.key.as_ref().map(|_| {
                CredentialReference::Local(
                    if camera {
                        "native_vision"
                    } else {
                        "native_chat"
                    }
                    .into(),
                )
            }),
            temperature: if camera { 0.1 } else { 0.7 },
            max_output_tokens: 512,
            timeout_ms: if camera { 25000 } else { 60000 },
        };
        OpenAiTemplate::new(def, self.key.as_ref().map(|v| v.expose()))
            .map_err(|_| "所选预设的地址、模型或密钥不可用。".into())
    }
}

impl Book {
    /// Resolve once. Each request carries its own matched pair of providers,
    /// even if the user switches the active preset while it is being generated.
    pub fn runtime(&self, mode: &str) -> Result<RuntimeSelection, String> {
        let id = self
            .choice(UseFor::Chat)
            .ok_or("请在面板的 API 预设中选择对话模型。")?;
        let chat = self.resolve(id)?;
        let native_chat = chat.endpoint.host_str() == Some("api.deepseek.com")
            && chat.endpoint.scheme() == "https";
        if self.local.chat.is_none()
            && self.saved(id).is_none()
            && !(native_chat
                && matches!(
                    chat.endpoint.path(),
                    "/chat/completions" | "/v1/chat/completions"
                )
                && chat.model.starts_with("deepseek-")
                && chat.endpoint.port().is_none())
        {
            return Err("原版当前预设已变化，请在 API 预设里明确选择对话服务。".into());
        }
        let vision = match mode {
            "off" => NativeVision::Off,
            "deepseek" if native_chat || local(&chat.endpoint) => NativeVision::Dialogue,
            "deepseek" => return Err("直读模式需要 DeepSeek 或本机服务。请切回默认启动器。".into()),
            "gemini" => {
                let selected = self.choice(UseFor::Camera).ok_or("请选择识图预设。")?;
                let camera = self
                    .resolve(selected)
                    .map_err(|_| "请在 API 预设中设置识图服务，或使用关闭视觉启动。")?;
                if !camera_allowed(&camera.endpoint, &camera.model) || camera.key.is_none() {
                    return Err("请核对 Gemini 识图模型、地址和密钥。".into());
                }
                NativeVision::Describe(Box::new(camera.template(true)?))
            }
            _ => return Err("未知的视觉模式。".into()),
        };
        let model = chat.template(false)?.paired_with(vision.clone());
        Ok(RuntimeSelection {
            revision: self.revision(),
            chat: model,
            vision,
            endpoint: chat.endpoint.into(),
        })
    }
}
