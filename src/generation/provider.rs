use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use serde_json::Value;
use thiserror::Error;

use super::{
    GenerationPreset, ModelMemoryAddPolicy, ProviderKind, ProviderTemplate, StructuredResponse,
    ToolSettings,
};
use crate::prompts::PostDslProgram;
use crate::{character::CharacterContext, knowledge::history_window::HistoryWindow};

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum GenerationError {
    #[error("provider is not registered: {0:?}")]
    Unavailable(ProviderKind),
    #[error("provider is registered twice: {0:?}")]
    Duplicate(ProviderKind),
    #[error("transport error: {0}")]
    Transport(String),
    #[error("LLM request deadline exceeded")]
    DeadlineExceeded,
    #[error("provider returned HTTP {0}")]
    Http(u16),
    #[error("invalid provider response: {0}")]
    Response(String),
    #[error("structured response has no spoken segments")]
    EmptySpoken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedPrompt {
    pub set_name: Arc<str>,
    /// Stable template segments, independent of the request-specific context.
    pub stable: Arc<[Arc<str>]>,
    /// Dynamic template segments for this particular character snapshot.
    pub dynamic: Arc<[Arc<str>]>,
    pub(crate) skills: Option<Arc<crate::prompts::skills::SkillCatalog>>,
}

impl PreparedPrompt {
    pub fn new(set_name: String, stable: Vec<String>, dynamic: Vec<String>) -> Self {
        let into_segments = |segments: Vec<String>| -> Arc<[Arc<str>]> {
            segments
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .map(Arc::from)
                .collect::<Vec<_>>()
                .into()
        };
        Self {
            set_name: set_name.into(),
            stable: into_segments(stable),
            dynamic: into_segments(dynamic),
            skills: None,
        }
    }

    pub(crate) fn with_skills(
        mut self,
        skills: Option<Arc<crate::prompts::skills::SkillCatalog>>,
    ) -> Self {
        self.skills = skills;
        self
    }
}

pub struct GenerationRequest {
    pub context: CharacterContext,
    pub prompt: Option<PreparedPrompt>,
    pub post_dsl: Option<PostDslProgram>,
    /// Request-local nonlocal SET changes, owned by accepted response only.
    pub prompt_variables: BTreeMap<String, Value>,
    pub preset: GenerationPreset,
    pub prepared_knowledge: Option<String>,
    pub history_window: Option<HistoryWindow>,
    pub tools: ToolSettings,
    pub model_memory_policy: ModelMemoryAddPolicy,
    pub assets: Option<Arc<crate::timeline::storage::assets::TimelineAssetStore>>,
}

impl GenerationRequest {
    pub fn new(
        context: CharacterContext,
        preset: GenerationPreset,
        prepared_knowledge: Option<String>,
    ) -> Self {
        Self {
            context,
            prompt: None,
            post_dsl: None,
            prompt_variables: BTreeMap::new(),
            preset,
            prepared_knowledge,
            history_window: None,
            tools: ToolSettings::default(),
            assets: None,
            model_memory_policy: ModelMemoryAddPolicy::Ordinary,
        }
    }

    /// Capture the model-write policy with this request, never from mutable global state.
    pub fn with_model_memory_policy(mut self, policy: ModelMemoryAddPolicy) -> Self {
        self.model_memory_policy = policy;
        self
    }

    pub fn with_history_window(mut self, window: Option<HistoryWindow>) -> Self {
        self.history_window = window;
        self
    }

    pub fn with_assets(
        mut self,
        assets: Option<Arc<crate::timeline::storage::assets::TimelineAssetStore>>,
    ) -> Self {
        self.assets = assets;
        self
    }

    pub fn with_tools(mut self, tools: ToolSettings) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_post_dsl(mut self, program: Option<PostDslProgram>) -> Self {
        self.post_dsl = program;
        self
    }

    pub fn with_prompt(mut self, prompt: Option<PreparedPrompt>) -> Self {
        self.prompt = prompt;
        self
    }

    pub fn with_prompt_variables(mut self, variables: BTreeMap<String, Value>) -> Self {
        self.prompt_variables = variables;
        self
    }
}

pub use crate::turn::TurnProposal as ProposedResponse;

/// Providers consume an immutable character snapshot and already selected knowledge.
/// No provider performs retrieval or chooses between semantic and lexical modes.
#[derive(Clone)]
pub struct GenerationInput {
    pub context: CharacterContext,
    pub prompt: Option<PreparedPrompt>,
    pub prepared_knowledge: Option<String>,
    pub history_window: Option<HistoryWindow>,
    pub tool_history: Vec<PromptMessage>,
    pub(crate) native_tool_history: Vec<NativeToolExchange>,
    pub tool_settings: ToolSettings,
    pub assets: Option<Arc<crate::timeline::storage::assets::TimelineAssetStore>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NativeToolExchange {
    pub origin: super::structured::NativeToolOrigin,
    pub name: String,
    pub args: serde_json::Map<String, serde_json::Value>,
    pub result: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptMessage {
    pub role: PromptRole,
    pub text: Arc<str>,
}

/// Provider-reported token counts. Missing values stay missing; this type is
/// never populated from a local estimate or a previous response.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProviderUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct PreparedRequest {
    pub protocol: Arc<str>,
    pub dialect: Arc<str>,
    pub provider: ProviderKind,
    pub model: Arc<str>,
    /// Endpoint without credentials, query or fragment.
    pub endpoint: Arc<str>,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    /// The provider-neutral prompt used to produce `payload_json`.
    pub prompt: Arc<[PromptMessage]>,
    /// Exact request JSON for text-only requests. Media payloads are redacted
    /// before passing into observers to prevent retaining binary attachments.
    pub payload_json: Arc<str>,
    pub captured_at: SystemTime,
}

#[derive(Debug, Clone)]
pub struct ProviderReply {
    pub status: Option<u16>,
    /// Body received before provider decoding or application validation.
    pub raw_body: Arc<str>,
    /// Provider answer text before application validation, excluding thought parts.
    pub answer_text: Option<Arc<str>>,
    /// False when transport stopped or the bounded response limit was hit.
    pub complete: bool,
    pub finish_reason: Option<Arc<str>>,
    pub usage: Option<ProviderUsage>,
    pub elapsed: Duration,
}

/// Best-effort synchronous observation at the provider boundary. Observer
/// failures are not represented here and cannot change the generation result.
pub trait GenerationObserver: Send {
    fn request_prepared(&mut self, _request: PreparedRequest) {}
    fn response_received(&mut self, _response: ProviderReply) {}
    fn stream_body_started(&mut self) {}
    fn stream_delta(&mut self, _delta: &str) {}
    fn stream_reset(&mut self) {}
    fn tool_started(
        &mut self,
        _name: &str,
        _args: &serde_json::Map<String, serde_json::Value>,
        _spoken: &str,
    ) {
    }
    fn tool_finished(&mut self) {}
    fn failed(&mut self, _error: &GenerationError) {}
}

impl std::ops::Deref for GenerationInput {
    type Target = CharacterContext;
    fn deref(&self) -> &Self::Target {
        &self.context
    }
}

impl ProposedResponse {
    pub fn from_structured(structured: StructuredResponse) -> Result<Self, GenerationError> {
        Self::from_structured_with_memory_policy(structured, ModelMemoryAddPolicy::Ordinary)
    }

    /// The caller must capture the active memory policy with the generation request.
    /// This conversion is side-effect free; Timeline acceptance owns the write.
    pub fn from_structured_with_memory_policy(
        mut structured: StructuredResponse,
        policy: ModelMemoryAddPolicy,
    ) -> Result<Self, GenerationError> {
        structured.validate()?;
        structured.normalize_segment_hints()?;
        structured.ensure_supported_effects()?;
        let text = structured.full_text();
        let effects = structured.proposed_effects_with_memory_policy(policy)?;
        let segments = structured
            .segments
            .iter()
            .map(crate::turn::ResponseSegment::sanitized_for_persistence)
            .collect();
        Ok(Self::validated(text, segments, effects))
    }
}

pub type ProviderFuture<'a> =
    Pin<Box<dyn Future<Output = Result<StructuredResponse, GenerationError>> + Send + 'a>>;

pub trait GenerationProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn generate(&self, context: GenerationInput, template: ProviderTemplate) -> ProviderFuture<'_>;

    fn generate_observed<'a>(
        &'a self,
        context: GenerationInput,
        template: ProviderTemplate,
        _observer: &'a mut dyn GenerationObserver,
    ) -> ProviderFuture<'a> {
        self.generate(context, template)
    }
}

pub struct ResponseGenerator {
    providers: HashMap<ProviderKind, Arc<dyn GenerationProvider>>,
}

const EMPTY_SPOKEN_REPAIR: &str = "Your previous structured response contained no spoken text. Return one or more non-empty spoken segments and complete the requested action.";

impl ResponseGenerator {
    pub fn new(
        providers: impl IntoIterator<Item = Arc<dyn GenerationProvider>>,
    ) -> Result<Self, GenerationError> {
        let mut registered = HashMap::new();
        for provider in providers {
            let kind = provider.kind();
            if registered.insert(kind, provider).is_some() {
                return Err(GenerationError::Duplicate(kind));
            }
        }
        Ok(Self {
            providers: registered,
        })
    }

    pub async fn generate(
        &self,
        request: GenerationRequest,
    ) -> Result<ProposedResponse, GenerationError> {
        self.generate_observed(request, &mut NoopObserver).await
    }

    pub async fn generate_observed(
        &self,
        request: GenerationRequest,
        observer: &mut dyn GenerationObserver,
    ) -> Result<ProposedResponse, GenerationError> {
        request.model_memory_policy.validate()?;
        if request
            .history_window
            .as_ref()
            .is_some_and(|window| !window.matches(&request.context.view))
        {
            return Err(GenerationError::Response(
                "history window does not match the admitted Timeline".into(),
            ));
        }
        let captured = &request.context;
        if captured.anchor.branch_id != captured.view.branch.0
            || captured.anchor.through != captured.view.through
            || captured.character_id != captured.view.observer()
            || captured.turn.selection.branch_id != captured.view.branch
            || captured.turn.context_head != captured.view.through
            || captured.turn.character != captured.character_id
        {
            return Err(GenerationError::Response(
                "generation view, character and Timeline turn have different captured anchors"
                    .into(),
            ));
        }
        let mut attempts = request.preset.attempts();
        let mut deadline = attempt_deadline(attempts.template())?;
        let post_dsl = request.post_dsl;
        let model_memory_policy = request.model_memory_policy;
        let prompt_variables = request.prompt_variables;
        let context_variables = request.context.variables.clone();
        request.tools.validate()?;
        let tools = request.tools;
        let mut input = GenerationInput {
            context: request.context,
            prompt: request.prompt,
            prepared_knowledge: request.prepared_knowledge,
            history_window: request.history_window,
            tool_history: Vec::new(),
            native_tool_history: Vec::new(),
            tool_settings: tools.clone(),
            assets: request.assets,
        };
        let mut depth = 0;
        let mut empty_spoken_repair_attempted = false;
        let structured = loop {
            let template = attempts.template().clone();
            let kind = template.kind();
            let mut attempt = AttemptObserver { inner: observer, body_started: false };
            let result = if let Some(provider) = self.providers.get(&kind) {
                tokio::time::timeout_at(deadline, provider.generate_observed(input.clone(), template, &mut attempt))
                    .await.unwrap_or(Err(GenerationError::DeadlineExceeded))
            } else { Err(GenerationError::Unavailable(kind)) };
            let mut output = match result {
                Ok(output) => { attempts.lock(); output }
                Err(GenerationError::EmptySpoken) if !empty_spoken_repair_attempted => {
                    attempts.lock();
                    empty_spoken_repair_attempted = true;
                    input.tool_history.push(PromptMessage {
                        role: PromptRole::User,
                        text: EMPTY_SPOKEN_REPAIR.into(),
                    });
                    observer.stream_reset();
                    tokio::task::yield_now().await;
                    continue;
                }
                Err(error) => {
                    if !attempt.body_started && let Some(delay) = attempts.advance(&error) {
                        observer.stream_reset();
                        if !delay.is_zero() { tokio::time::sleep(delay).await; } else { tokio::task::yield_now().await; }
                        deadline = attempt_deadline(attempts.template())?;
                        continue;
                    }
                    observer.failed(&error);
                    return Err(error);
                }
            };
            let Some(tool_call) = output.tool_call.clone() else {
                break output;
            };
            if tool_call.name == "reminder" {
                if tool_call.native_origin.is_some() {
                    return Err(GenerationError::Response(
                        "native reminder tool is not registered".into(),
                    ));
                }
                break output;
            }
            if depth >= tools.max_depth {
                return Err(GenerationError::Response("tool depth exhausted".into()));
            }
            // An intermediate tool step must not carry changes that could be
            // discarded while another provider turn is being prepared.
            output.tool_call = None;
            output.ensure_supported_effects()?;
            if !output.proposed_effects()?.is_empty() {
                return Err(GenerationError::Response(
                    "intermediate tool response must not propose state changes".into(),
                ));
            }
            if output.segments.iter().any(|part| {
                part.hint.is_some() || !part.intents.is_empty() || !part.emotions.is_empty()
            }) {
                return Err(GenerationError::Response(
                    "intermediate tool response must not include segment actions".into(),
                ));
            }
            let request_tools = super::tools::RequestTools::new(&tools, input.prompt.as_ref()).with_runtime(&input.context);
            if !request_tools.supports(&tool_call.name) {
                return Err(GenerationError::Response(format!(
                    "tool {}: disabled or unknown tool",
                    tool_call.name
                )));
            }
            let spoken = if tool_call.native_origin.is_some() {
                String::new()
            } else {
                output.full_text().to_string()
            };
            observer.tool_started(&tool_call.name, &tool_call.args, &spoken);
            let result = tokio::time::timeout_at(
                deadline,
                super::tools::execute(
                    request_tools,
                    &tool_call.name,
                    &tool_call.args,
                    &input.context,
                ),
            )
            .await;
            observer.tool_finished();
            let result = match result {
                Ok(result) => result?,
                Err(_) => {
                    let error = GenerationError::DeadlineExceeded;
                    observer.failed(&error);
                    return Err(error);
                }
            };
            if let Some(origin) = tool_call.native_origin {
                if !input.tool_history.is_empty() {
                    return Err(GenerationError::Response(
                        "cannot mix structured and native tool continuations".into(),
                    ));
                }
                input.native_tool_history.push(NativeToolExchange {
                    origin,
                    name: tool_call.name,
                    args: tool_call.args,
                    result,
                });
            } else {
                if !input.native_tool_history.is_empty() {
                    return Err(GenerationError::Response(
                        "cannot mix native and structured tool continuations".into(),
                    ));
                }
                let tool_request = serde_json::json!({"name":tool_call.name,"args":tool_call.args});
                input.tool_history.push(PromptMessage {
                    role: PromptRole::Assistant,
                    text: format!("Tool call: {tool_request}").into(),
                });
                input.tool_history.push(PromptMessage {
                    role: PromptRole::User,
                    text: super::tools::format_result(&tool_call.name, &result).into(),
                });
            }
            observer.stream_reset();
            depth += 1;
            tokio::task::yield_now().await;
        };
        let (structured, post_variables) = match post_dsl {
            Some(program) => {
                let output = match program.apply(structured, &context_variables) {
                    Ok(output) => output,
                    Err(error) => {
                        let failure = GenerationError::Response(format!("post-DSL: {error}"));
                        observer.failed(&failure);
                        return Err(failure);
                    }
                };
                for message in &output.logs {
                    tracing::debug!(target: "neuromita::prompts::post_dsl", %message, "post-DSL LOG");
                }
                (output.response, output.variables)
            }
            None => (structured, Default::default()),
        };
        let mut variables = prompt_variables;
        variables.extend(post_variables);
        match ProposedResponse::from_structured_with_memory_policy(structured, model_memory_policy)
        {
            Ok(response) => Ok(response.with_character_variables(variables)),
            Err(error) => {
                observer.failed(&error);
                Err(error)
            }
        }
    }
}

fn attempt_deadline(template: &ProviderTemplate) -> Result<tokio::time::Instant, GenerationError> {
    tokio::time::Instant::now().checked_add(template.timeout())
        .ok_or_else(|| GenerationError::Response("provider timeout exceeds clock range".into()))
}

struct AttemptObserver<'a> {
    inner: &'a mut dyn GenerationObserver,
    body_started: bool,
}
impl GenerationObserver for AttemptObserver<'_> {
    fn request_prepared(&mut self, request: PreparedRequest) { self.inner.request_prepared(request); }
    fn response_received(&mut self, response: ProviderReply) { self.inner.response_received(response); }
    fn stream_body_started(&mut self) { self.body_started = true; self.inner.stream_body_started(); }
    fn stream_delta(&mut self, delta: &str) { self.body_started = true; self.inner.stream_delta(delta); }
    fn stream_reset(&mut self) { self.inner.stream_reset(); }
}

struct NoopObserver;

impl GenerationObserver for NoopObserver {}
