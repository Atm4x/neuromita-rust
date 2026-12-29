use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use thiserror::Error;

use super::{GenerationPreset, ProviderKind, ProviderTemplate, StructuredResponse};
use crate::character::CharacterContext;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum GenerationError {
    #[error("provider is not registered: {0:?}")]
    Unavailable(ProviderKind),
    #[error("provider is registered twice: {0:?}")]
    Duplicate(ProviderKind),
    #[error("transport error: {0}")]
    Transport(String),
    #[error("provider returned HTTP {0}")]
    Http(u16),
    #[error("invalid provider response: {0}")]
    Response(String),
}

pub struct GenerationRequest {
    pub context: CharacterContext,
    pub preset: GenerationPreset,
    pub prepared_knowledge: Option<String>,
}

impl GenerationRequest {
    pub fn new(
        context: CharacterContext,
        preset: GenerationPreset,
        prepared_knowledge: Option<String>,
    ) -> Self {
        Self {
            context,
            preset,
            prepared_knowledge,
        }
    }
}

pub use crate::turn::TurnProposal as ProposedResponse;

/// Providers consume an immutable character snapshot and already selected knowledge.
/// No provider performs retrieval or chooses between semantic and lexical modes.
#[derive(Clone)]
pub struct GenerationInput {
    pub context: CharacterContext,
    pub prepared_knowledge: Option<String>,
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
    /// The text request. Transient Native camera attachments and their
    /// descriptions are deliberately omitted from diagnostics.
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
        Self::from_player_turn(structured, &[], &[])
    }
    fn from_player_turn(
        mut structured: StructuredResponse,
        gestures: &[super::cappie::Gesture],
        outfits: &[String],
    ) -> Result<Self, GenerationError> {
        let (actions, outfit) = if (!gestures.is_empty() || !outfits.is_empty())
            && let [segment] = structured.segments.as_mut_slice()
        {
            super::cappie::presentation(&mut segment.text, gestures, outfits)
        } else {
            (vec![], None)
        };
        structured.validate()?;
        structured.ensure_supported_effects()?;
        let text = structured.full_text();
        let effects = structured.proposed_effects()?;
        let mut segments: Vec<_> = structured
            .segments
            .iter()
            .map(crate::turn::ResponseSegment::sanitized_for_persistence)
            .collect();
        // Only the typed cue can reach the presentation segment. Arbitrary
        // structured commands are still subject to the normal effect checks.
        let live_emotions = actions.iter().any(|g| g.field() == "emotions");
        for gesture in actions {
            gesture.apply(&mut segments[0]);
        }
        if let Some(outfit) = outfit {
            segments[0].clothes.push(outfit);
        }
        let mut response = Self::validated(text, segments, effects);
        response.live_emotions = live_emotions;
        Ok(response)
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
        let template = request.preset.template().clone();
        let kind = template.kind();
        let provider = self
            .providers
            .get(&kind)
            .ok_or(GenerationError::Unavailable(kind))?;
        let gestures = match &template {
            ProviderTemplate::OpenAi(t) if t.is_dialogue_text() => super::cappie::available(
                request.context.character_id,
                request.context.runtime_context.as_deref(),
            ),
            _ => Vec::new(),
        };
        let outfits = match &template {
            ProviderTemplate::OpenAi(t) if t.is_dialogue_text() => super::cappie::wardrobe(
                request.context.character_id,
                request.context.runtime_context.as_deref(),
            ),
            _ => Vec::new(),
        };
        let input = GenerationInput {
            context: request.context,
            prepared_knowledge: request.prepared_knowledge,
        };
        let native = input
            .context
            .runtime_context
            .as_ref()
            // Remote turns share text sanitization only. Their context never
            // supplies a live actor, wardrobe, invitation or gesture catalog.
            .filter(|r| {
                r.native.actor == Some(input.context.character_id) || r.native.remote.is_some()
            });
        let controlled = native.is_some()
            && matches!(
                &template, ProviderTemplate::OpenAi(t) if t.is_dialogue_text()
            );
        let fitting = native.and_then(|r| r.native.fitting.clone());
        let invitation = native.and_then(|r| r.native.invitation.clone());
        let choosing = native
            .and_then(|r| r.native.focus)
            .is_some_and(|f| f.choose_outfit);
        let mut structured = if let Some(reply) = native
            .filter(|r| !controlled || r.native.action_brief.is_none())
            .and_then(|r| r.native.local_reply.as_deref())
        {
            StructuredResponse::spoken(reply)
        } else {
            provider
                .generate_observed(input, template, observer)
                .await?
        };
        if controlled
            && choosing
            && !outfits.is_empty()
            && let [segment] = structured.segments.as_mut_slice()
        {
            segment.text = super::cappie::context::chosen_outfit(&segment.text, outfits.len());
        }
        if controlled
            && let Some(invitation) = invitation
            && let [segment] = structured.segments.as_mut_slice()
        {
            segment.text = invitation.resolve(&segment.text);
        }
        if controlled
            && let Some(approval) = fitting
            && let [segment] = structured.segments.as_mut_slice()
        {
            segment.text = approval.resolve(&segment.text);
        }
        if controlled && gestures.is_empty() && outfits.is_empty() {
            for segment in &mut structured.segments {
                super::cappie::presentation(&mut segment.text, &[], &[]);
            }
        }
        match ProposedResponse::from_player_turn(structured, &gestures, &outfits) {
            Ok(response) => Ok(response),
            Err(error) => {
                observer.failed(&error);
                Err(error)
            }
        }
    }
}

struct NoopObserver;

impl GenerationObserver for NoopObserver {}

#[cfg(test)]
mod cappie_tests {
    use super::*;
    use crate::generation::cappie::{CLAP, JUMP, WAVE};

    #[test]
    fn acceptance_face_and_body_use_separate_fields_and_clean_history() {
        for (name, channel, expected) in [
            ("微笑", "emotions", "smile"),
            ("脸红", "face_params", "Shy"),
            ("取消爱心眼", "face_params", "LoveEyesOff"),
        ] {
            let face =
                crate::generation::cappie::Gesture::shortcut(&format!("/表情 {name}")).unwrap();
            let reply = StructuredResponse::spoken(format!(
                "[[{}+wave>clap]] 好呀！",
                face.token().trim_matches(['[', ']'])
            ));
            let result =
                ProposedResponse::from_player_turn(reply, &[face, WAVE, CLAP], &[]).unwrap();
            assert_eq!(&**result.text(), "好呀！");
            let live = &result.segments()[0];
            assert_eq!(live.animations, [WAVE.clip(), CLAP.clip()]);
            let wire = serde_json::to_value(live).unwrap();
            assert_eq!(wire[channel][0], expected);
            let saved = &result.persistent_segments()[0];
            assert!(
                saved.animations.is_empty()
                    && saved.emotions.is_empty()
                    && saved.face_params.is_empty()
            );
        }
    }

    #[test]
    fn ordered_cappie_actions_are_atomic_and_live_only() {
        let options = ["base".to_string(), "CatMelody".to_string()];
        for (tag, allowed, clothes, clips) in [
            (
                "wear:2>wave",
                &[WAVE, CLAP][..],
                vec!["CatMelody"],
                vec![WAVE.clip()],
            ),
            (
                "wave>clap",
                &[WAVE, CLAP],
                vec![],
                vec![WAVE.clip(), CLAP.clip()],
            ),
            ("wave>clap", &[WAVE], vec![], vec![]),
            ("wear:3>wave", &[WAVE], vec![], vec![]),
            ("wear:2>wave", &[], vec![], vec![]),
            ("wave>clap>jump", &[WAVE, CLAP], vec![], vec![]),
            ("wave>wave", &[WAVE], vec![], vec![]),
        ] {
            let input = StructuredResponse::spoken(format!("[[{tag}]] 好呀。"));
            let turn = ProposedResponse::from_player_turn(input, allowed, &options).unwrap();
            assert_eq!(&**turn.text(), "好呀。");
            let frame = &turn.segments()[0];
            assert_eq!(frame.animations, clips);
            assert_eq!(frame.clothes, clothes);
            let saved = frame.sanitized_for_persistence();
            assert!(saved.animations.is_empty() && saved.clothes.is_empty());
        }
    }

    #[test]
    fn wardrobe_tag_only_affects_the_live_frame() {
        let options = ["base".to_owned(), "CatMelody".to_owned()];
        for (tag, expected) in [
            ("[[wear:2]]", Some("CatMelody")),
            ("[[wear:1]]", Some("base")),
            ("[[wear:0]]", None),
            ("[[wear:3]]", None),
            ("[[wear:CatMelody]]", None),
            ("[[wear:2]][[wave]]", None),
            ("[[none]]", None),
        ] {
            let input = StructuredResponse::spoken(format!("{tag} 好呀。"));
            let turn = ProposedResponse::from_player_turn(input, &[WAVE], &options).unwrap();
            assert_eq!(&**turn.text(), "好呀。");
            let frame = &turn.segments()[0];
            assert_eq!(
                frame.clothes.iter().map(String::as_str).collect::<Vec<_>>(),
                expected.into_iter().collect::<Vec<_>>()
            );
            assert!(frame.sanitized_for_persistence().clothes.is_empty());
            assert!(frame.animations.is_empty());
        }
    }
    #[test]
    fn cue_is_only_in_the_live_segment_not_history_or_voice() {
        for action in [WAVE, CLAP, JUMP] {
            let mut answer = StructuredResponse::spoken("");
            answer.segments[0].text = format!("{} 你好！", action.token());
            let turn = ProposedResponse::from_player_turn(answer, &[action], &[]).unwrap();
            assert_eq!(&**turn.text(), "你好！");
            let first = &turn.segments()[0];
            assert_eq!(first.text, "你好！");
            assert_eq!(first.animations, [action.clip()]);
            assert!(first.sanitized_for_persistence().animations.is_empty());
            assert!(turn.effects().is_empty());
        }
        let mut unsafe_reply = StructuredResponse::spoken("[[wave]] 你好！");
        unsafe_reply.segments[0].animations.push("arbitrary".into());
        assert!(ProposedResponse::from_player_turn(unsafe_reply, &[WAVE], &[]).is_err());
    }
}
