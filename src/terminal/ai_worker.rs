use neuromita::{ai_runtime::AiService, app::ApplicationLifecycle};

enum AiWorkerCommand {
    Status,
}

fn parse_ai_worker_command(input: &str) -> Result<AiWorkerCommand, &'static str> {
    let words: Vec<_> = input.split_whitespace().collect();
    match words.as_slice() {
        ["/ai", "worker", "status"] => Ok(AiWorkerCommand::Status),
        _ => Err("usage: /ai worker status"),
    }
}

pub(super) async fn run(app: &ApplicationLifecycle, line: &str) -> Result<String, String> {
    match parse_ai_worker_command(line).map_err(str::to_owned)? {
        AiWorkerCommand::Status => {
            let snapshot = app.presenter().ai_runtime.refresh_status().await;
            let mut lines = Vec::new();
            for service in [
                AiService::Embedding,
                AiService::Reranker,
                AiService::Tts,
                AiService::Asr,
            ] {
                let status = snapshot.service(service);
                let generation = status
                    .generation
                    .map_or_else(|| "none".to_owned(), |id| id.to_string());
                let model = status
                    .active_model
                    .as_ref()
                    .map_or("none", |model| model.plugin_id.as_str());
                lines.push(format!(
                    "{service:?}: {:?}; generation={generation}; model={model}; error={}",
                    status.phase,
                    status.last_error.as_deref().unwrap_or("none"),
                ));
            }
            Ok(lines.join("\n"))
        }
    }
}
