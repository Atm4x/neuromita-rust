use neuromita::fish_voice;
mod logging;
mod settings_cli;
mod terminal;

use std::{error::Error, num::NonZeroUsize, process::ExitCode, sync::Arc, time::Duration};

use neuromita::{
    adapters::gemini_embedding::{GeminiEmbeddingProtocol, GeminiEmbeddingProvider},
    app::{ApplicationConfig, ApplicationLifecycle, RuntimeLimits},
    generation::{
        CredentialReference, GenerationPreset, GenerationProvider, ProviderTemplate,
        ResponseGenerator,
        gemini::{GeminiProvider, GeminiTemplate, GenerationSettings},
        openai::{
            JsonOutput, NativeVision, OpenAiPresetDefinition, OpenAiProtocol, OpenAiProvider,
            OpenAiTemplate,
        },
    },
    knowledge::{
        KnowledgeRetrieval, embedding::EmbeddingProvider, semantic_memory::SemanticMemoryRetriever,
    },
};

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(error) = logging::init() {
        eprintln!("Logging initialization failed: {error}");
        return ExitCode::FAILURE;
    }
    tracing::debug!("starting application");
    let mut arguments = std::env::args_os();
    let _program = arguments.next();
    let command = arguments.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("dataset")) {
        let dataset = match arguments
            .map(|argument| {
                argument.into_string().map_err(|_| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "dataset arguments must be valid Unicode",
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(arguments) => arguments,
            Err(error) => return fail(error),
        };
        return match neuromita::finetune::cli::run(dataset) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => fail(error),
        };
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("launcher")) {
        return match neuromita::launcher::run_cli(arguments.collect::<Vec<_>>()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                tracing::error!(error = %error, "application failed");
                ExitCode::FAILURE
            }
        };
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("hardware")) {
        return match neuromita::ai_runtime::hardware::run_cli(arguments.collect::<Vec<_>>()).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                tracing::error!(error = %error, "application failed");
                ExitCode::FAILURE
            }
        };
    }
    match Box::pin(run()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %error, "application failed");
            ExitCode::FAILURE
        }
    }
}

fn fail(error: impl std::fmt::Display) -> ExitCode {
    tracing::error!(error = %error, "application failed");
    eprintln!("error: {error}");
    ExitCode::FAILURE
}

async fn run() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().as_deref() == Some(std::ffi::OsStr::new("settings")) {
        return settings_cli::run(arguments.collect());
    }
    let Some(options) = terminal::Options::parse()? else {
        return Ok(());
    };
    let force_silent = std::env::var("NEUROMITA_DISABLE_TTS").as_deref() == Ok("1");
    let desktop_voice =
        !force_silent && std::env::var("NEUROMITA_DESKTOP_SPEECH").as_deref() == Ok("1");
    let launch_id = std::env::var("NEUROMITA_LAUNCH_ID")
        .ok()
        .map(|id| uuid::Uuid::parse_str(&id))
        .transpose()?;
    let vision_mode = std::env::var("NEUROMITA_VISION_MODE").unwrap_or_else(|_| "off".into());
    if vision_mode != "off"
        && (options.openai_endpoint.is_none() || options.openai_output.as_deref() != Some("text"))
    {
        return Err("Native vision requires a text chat completion preset".into());
    }
    let local = if let Some(revision) = std::env::var_os("NEUROMITA_NATIVE_API") {
        if !(force_silent || desktop_voice)
            || launch_id.is_none()
            || std::env::var_os("NEUROMITA_PANEL_KEY").is_none()
        {
            return Err("Native preset selection requires a desktop launcher".into());
        }
        let dir = std::env::current_dir()?;
        if dir.file_name() != Some(std::ffi::OsStr::new("Runtime")) {
            return Err("Missing Native runtime directory".into());
        }
        let pair =
            neuromita::panel::presets::Book::open(dir.parent().ok_or("Missing Native folder")?)?
                .runtime(&vision_mode)?;
        if revision != std::ffi::OsStr::new(&pair.revision.to_string())
            || pair.chat.model() != options.model
            || Some(&pair.endpoint) != options.openai_endpoint.as_ref()
        {
            return Err("The selected Native API preset changed during startup".into());
        }
        Some(pair)
    } else {
        None
    };
    let vision = if let Some(selection) = &local {
        selection.vision.clone()
    } else {
        match vision_mode.as_str() {
            "off" => NativeVision::Off,
            "deepseek" => NativeVision::Dialogue,
            "gemini" => {
                let key = std::env::var("NEUROMITA_VISION_KEY")
                    .map_err(|_| "Missing Gemini vision key")?;
                let protocol = OpenAiProtocol::Compatible;
                let mut settings = protocol.options();
                settings.output = JsonOutput::Text;
                let definition = OpenAiPresetDefinition {
                    protocol,
                    endpoint: std::env::var("NEUROMITA_VISION_ENDPOINT")?,
                    model: std::env::var("NEUROMITA_VISION_MODEL")?,
                    credential: Some(CredentialReference::Environment(
                        "NEUROMITA_VISION_KEY".into(),
                    )),
                    temperature: 0.1,
                    max_output_tokens: 512,
                    timeout_ms: 25000,
                    options: settings,
                    transforms: protocol.transforms(),
                };
                NativeVision::Describe(Box::new(OpenAiTemplate::new(definition, Some(&key))?))
            }
            _ => return Err("Unknown NEUROMITA_VISION_MODE".into()),
        }
    };
    let camera_enabled = !matches!(vision, NativeVision::Off);
    let output_limit = std::env::var("NEUROMITA_MAX_OUTPUT_TOKENS")
        .ok()
        .map(|s| s.parse::<u32>())
        .transpose()?
        .unwrap_or(2048);
    if !(64..=2048).contains(&output_limit) {
        return Err("Invalid chat completion limit".into());
    }
    let template = if let Some(selection) = &local {
        ProviderTemplate::OpenAi(selection.chat.clone())
    } else if let Some(endpoint) = &options.openai_endpoint {
        let key = std::env::var("OPENAI_API_KEY").map_err(|_| "OPENAI_API_KEY must be set")?;
        let protocol = OpenAiProtocol::Compatible;
        let mut settings = protocol.options();
        settings.output = match options.openai_output.as_deref() {
            Some("text") => JsonOutput::Text,
            Some("object") | None => JsonOutput::Object,
            Some(_) => return Err("--openai-output must be text or object".into()),
        };
        let definition = OpenAiPresetDefinition {
            protocol,
            endpoint: endpoint.clone(),
            model: options.model.clone(),
            credential: Some(CredentialReference::Environment("OPENAI_API_KEY".into())),
            temperature: 0.7,
            max_output_tokens: output_limit,
            timeout_ms: 60000,
            options: settings,
            transforms: protocol.transforms(),
        };
        ProviderTemplate::OpenAi(OpenAiTemplate::new(definition, Some(&key))?)
    } else {
        let key = std::env::var("GEMINI_API_KEY").map_err(|_| "GEMINI_API_KEY must be set")?;
        let settings = GenerationSettings::new(0.7, 2048, Duration::from_secs(60))?;
        ProviderTemplate::Gemini(GeminiTemplate::google(&options.model, &key, settings)?)
    };
    let desktop = if let Some(secret) = std::env::var_os("NEUROMITA_PANEL_KEY") {
        let ProviderTemplate::OpenAi(chat) = &template else {
            return Err("Desktop mode needs an explicit OpenAI-compatible chat template".into());
        };
        if !(force_silent || desktop_voice) || launch_id.is_none() {
            return Err("Desktop mode requires launcher ownership".into());
        }
        let runtime = std::env::current_dir()?;
        let port = options.unity_port.unwrap_or(43831);
        let trial = std::env::var_os("NEUROMITA_TRIAL_ID");
        let path = if let Some(ref id) = trial {
            // A fresh process can resume a trial. Its launch ID is rotated
            // while the save ID stays fixed. Unity uses the installation's
            // transfer directory, independent of the Rust save location.
            let profile = id
                .to_str()
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                .filter(|v| !v.is_nil())
                .ok_or("Invalid trial id")?
                .to_string();
            let transfer = std::env::var_os("NEUROMITA_TRANSFER_ROOT")
                .map(std::path::PathBuf::from)
                .ok_or("Missing game transfer root")?;
            let installed = runtime
                .parent()
                .ok_or("Invalid runtime")?
                .join("GameTransfer");
            let probe = port != 43831 && transfer == options.data_dir.join("GameTransfer");
            if id != std::ffi::OsStr::new(&profile)
                || options.data_dir != runtime.join("Trials").join(&profile)
                || (!probe && transfer != installed)
            {
                return Err("Invalid isolated trial paths".into());
            }
            runtime.join(format!("panel-{port}-{profile}.json"))
        } else {
            runtime.join(format!("panel-{port}.json"))
        };
        let hub = neuromita::panel::Hub::open_desktop(
            uuid::Uuid::parse_str(secret.to_str().ok_or("Invalid desktop session")?)?,
            path,
            chat.clone(),
            vision.clone(),
            local.as_ref().map(|v| v.revision),
        )?;
        if trial.is_some() {
            hub.enable_trial()?;
        }
        Some(hub)
    } else {
        None
    };
    let preset = GenerationPreset::new(template);
    let provider: Arc<dyn GenerationProvider> = Arc::new(GeminiProvider::new()?);
    let generator = ResponseGenerator::new([
        provider,
        Arc::new(
            OpenAiProvider::with_native_vision(vision)
                .map_err(|e| e.to_string())?
                .with_desktop(desktop.clone()),
        ) as Arc<dyn GenerationProvider>,
    ])?;
    let mut knowledge = KnowledgeRetrieval::lexical();
    if let Some(model) = std::env::var_os("NEUROMITA_MEMORY_EMBEDDING_MODEL") {
        let protocol = match model.to_str() {
            Some("gemini-embedding-001") => GeminiEmbeddingProtocol::Embedding001,
            Some("gemini-embedding-2") => GeminiEmbeddingProtocol::Embedding2,
            _ => return Err("NEUROMITA_MEMORY_EMBEDDING_MODEL must name gemini-embedding-001 or gemini-embedding-2".into()),
        };
        let key = std::env::var("GEMINI_API_KEY")
            .map_err(|_| "Gemini embeddings require GEMINI_API_KEY")?;
        let embedding: Arc<dyn EmbeddingProvider> =
            Arc::new(GeminiEmbeddingProvider::google(protocol, &key, 768)?);
        knowledge =
            KnowledgeRetrieval::semantic(Arc::new(SemanticMemoryRetriever::new(embedding, 512)?));
    }
    let limits = RuntimeLimits {
        request_queue: NonZeroUsize::new(16).expect("positive limit"),
        discovery_buffer: NonZeroUsize::new(128).expect("positive limit"),
        character_commands: NonZeroUsize::new(32).expect("positive limit"),
        presenter_updates: NonZeroUsize::new(128).expect("positive limit"),
        retained_finished: NonZeroUsize::new(100).expect("positive limit"),
    };
    let mut config = ApplicationConfig::persistent(
        preset,
        generator,
        limits,
        options.listen,
        &options.data_dir,
    )?;
    if let Some(path) = options.finetune_config.as_ref() {
        config.finetune = Some(neuromita::finetune::FineTuneSettings::load(path)?);
    }
    #[cfg(feature = "sqlite-system")]
    if let (Some(hub), Some(settings)) =
        (&desktop, std::env::var_os("NEUROMITA_REFERENCE_SETTINGS"))
    {
        knowledge = hub.configure_recall(&options.data_dir, std::path::Path::new(&settings))?;
    }
    config.knowledge = knowledge;
    if desktop_voice {
        let settings =
            std::env::var_os("NEUROMITA_REFERENCE_SETTINGS").ok_or("missing reference settings")?;
        config.voice = desktop
            .as_ref()
            .ok_or("missing desktop")?
            .configure_speech(&options.data_dir, std::path::Path::new(&settings))?;
    } else if !force_silent && let Some(path) = std::env::var_os("NEUROMITA_FISH_PRESET_FILE") {
        config.voice = Arc::new(fish_voice::FishVoice::load(std::path::Path::new(&path))?);
    }
    if let Some(root) = std::env::var_os("NEUROMITA_PROMPTS_DIR") {
        config = config.with_prompt_catalog(neuromita::prompts::PromptCatalog::new(root));
    }
    if options.serve || options.unity_port.is_some() {
        let mut link = neuromita::game_link::GameLinkConfig::unity();
        if let Some(dir) = std::env::var_os("NEUROMITA_TRANSFER_ROOT") {
            link.native_transfer = Some(neuromita::game_link::NativeTransfer::new(dir.into())?);
        }
        link.force_silent = force_silent;
        link.launch_id = launch_id;
        link.native_camera = camera_enabled;
        link.desktop = desktop;
        link.local_shortcuts = options.openai_output.as_deref() == Some("text");
        tracing::info!(vision=%vision_mode,force_silent,"Native options");
        if let Some(port) = options.unity_port {
            link.bind.set_port(port);
        }
        config.game_link = Some(link);
    }
    let app = Box::pin(ApplicationLifecycle::start(config)).await?;
    tracing::info!(address = %app.server().address(), "server listening");
    let result = if options.serve {
        println!(
            "Unity ready on {}",
            app.game_link().expect("configured game link").address()
        );
        if let Some(id) = launch_id {
            let request = std::env::current_dir()?.join(format!("{id}.stop"));
            tokio::select! {
                signal = tokio::signal::ctrl_c() => signal,
                _ = async {
                    while !request.is_file() {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                    let _ = tokio::fs::remove_file(request).await;
                } => Ok(()),
            }
        } else {
            tokio::signal::ctrl_c().await
        }
    } else {
        terminal::run(&app.presenter().chat, options, app.finetune()).await
    };
    let stopped = app.shutdown().await;
    result?;
    stopped?;
    tracing::info!("application stopped");
    Ok(())
}
