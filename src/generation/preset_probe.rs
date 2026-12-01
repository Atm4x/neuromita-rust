//! Explicit, read-only provider catalog check. Does not generate a completion or persist a draft.
use super::{PresetCatalogError, PresetProtocol, SecretKey};
use reqwest::Url;
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};

pub struct PresetProbe {
    pub protocol: PresetProtocol,
    pub endpoint: String,
    /// None means resolve the saved credential; Some(empty) means unauthenticated.
    pub key: Option<SecretKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeModel {
    pub id: String,
    pub name: String,
    pub free: Option<bool>,
    pub context_length: Option<u64>,
}

fn invalid(reason: &str) -> PresetCatalogError {
    PresetCatalogError::Invalid(reason.into())
}

pub fn model_catalog_url(protocol: PresetProtocol, endpoint: &str) -> Result<Url, PresetCatalogError> {
    let mut url = Url::parse(endpoint).map_err(|_| invalid("invalid provider endpoint"))?;
    let local = url.host_str().is_some_and(|host| {
        host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
    });
    if (url.scheme() != "https" && !(url.scheme() == "http" && local))
        || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some()
        || url.query().is_some() || url.fragment().is_some() {
        return Err(invalid("endpoint requires HTTPS or loopback HTTP, without credentials/query/fragment"));
    }
    let path = url.path().trim_end_matches('/');
    let path = match protocol {
        PresetProtocol::Gemini => format!("{path}/models"),
        PresetProtocol::OpenAi(_) => {
            let base = path.strip_suffix("/chat/completions").or_else(|| path.strip_suffix("/responses"))
                .ok_or_else(|| invalid("model catalog URL cannot be derived from this endpoint"))?;
            format!("{base}/models")
        }
    };
    url.set_path(&path);
    Ok(url)
}

async fn read_page(client: &reqwest::Client, url: Url, protocol: PresetProtocol, key: Option<&SecretKey>) -> Result<Value, String> {
    let mut request = client.get(url);
    if let Some(key) = key.filter(|key| !key.expose().is_empty()) {
        if key.expose().chars().any(|c| c.is_control() || c.is_whitespace()) { return Err("Invalid API key".into()); }
        request = match protocol {
            PresetProtocol::Gemini => request.header("x-goog-api-key", key.expose()),
            PresetProtocol::OpenAi(_) => request.bearer_auth(key.expose()),
        };
    } else if protocol == PresetProtocol::Gemini { return Err("Gemini requires an API key".into()); }
    let mut response = request.send().await.map_err(|error| if error.is_timeout() { "Connection timed out" } else { "Provider connection failed" }.to_owned())?;
    if !response.status().is_success() { return Err(format!("HTTP {}", response.status().as_u16())); }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Failed to read model catalog")? {
        if bytes.len().saturating_add(chunk.len()) > 8 * 1024 * 1024 { return Err("Model catalog exceeds 8 MiB".into()); }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid model catalog response".into())
}

fn parse_models(protocol: PresetProtocol, page: &Value, models: &mut BTreeMap<String, ProbeModel>) -> Result<(), String> {
    let gemini = protocol == PresetProtocol::Gemini;
    let entries = page.get(if gemini { "models" } else { "data" }).and_then(Value::as_array)
        .ok_or("Model catalog response has no model list")?;
    for value in entries {
        if gemini && value.get("supportedGenerationMethods").and_then(Value::as_array)
            .is_some_and(|methods| !methods.iter().any(|method| method.as_str() == Some("generateContent"))) { continue; }
        let Some(id) = value.get(if gemini { "name" } else { "id" }).and_then(Value::as_str) else { continue; };
        let id = if gemini { id.strip_prefix("models/").unwrap_or(id) } else { id };
        if id.is_empty() || id.len() > 256 || id.chars().any(|c| c.is_whitespace() || c.is_control()) { continue; }
        let name = value.get(if gemini { "displayName" } else { "name" }).and_then(Value::as_str).unwrap_or(id);
        let free = match protocol {
            PresetProtocol::OpenAi(super::openai::OpenAiProtocol::OpenRouter) => Some(id.ends_with(":free")),
            _ => None,
        };
        let context_length = value.get(if gemini { "inputTokenLimit" } else { "context_length" }).and_then(Value::as_u64);
        models.entry(id.into()).or_insert_with(|| ProbeModel { id: id.into(), name: name.into(), free, context_length });
        if models.len() > 20_000 { return Err("Model catalog exceeds 20000 entries".into()); }
    }
    Ok(())
}

pub async fn check(probe: PresetProbe) -> Result<Vec<ProbeModel>, String> {
    let url = model_catalog_url(probe.protocol, &probe.endpoint).map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15)).build().map_err(|_| "Could not initialize provider client")?;
    let mut models = BTreeMap::new();
    let mut next = None::<String>;
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..32 {
        let mut page_url = url.clone();
        if let Some(token) = next.take() { page_url.query_pairs_mut().append_pair("pageToken", &token); }
        let page = read_page(&client, page_url, probe.protocol, probe.key.as_ref()).await?;
        parse_models(probe.protocol, &page, &mut models)?;
        if probe.protocol != PresetProtocol::Gemini { return Ok(models.into_values().collect()); }
        match page.get("nextPageToken").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            None => return Ok(models.into_values().collect()),
            Some(token) if token.len() <= 4096 && seen.insert(token.to_owned()) => next = Some(token.into()),
            _ => return Err("Invalid model catalog pagination".into()),
        }
    }
    Err("Model catalog exceeds 32 pages".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generation::openai::OpenAiProtocol;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn catalog_urls_preserve_local_prefix_and_gemini_base() {
        let p = PresetProtocol::OpenAi(OpenAiProtocol::Ollama);
        assert_eq!(model_catalog_url(p, "http://127.0.0.1:11434/proxy/v1/chat/completions").unwrap().as_str(), "http://127.0.0.1:11434/proxy/v1/models");
        assert_eq!(model_catalog_url(PresetProtocol::Gemini, "https://example.com/v1beta/").unwrap().as_str(), "https://example.com/v1beta/models");
        for url in ["http://example.com/v1/chat/completions", "https://example.com/v1/chat/completions?key=secret", "https://user@example.com/v1/chat/completions"] { assert!(model_catalog_url(p,url).is_err()); }
    }

    async fn fixture(status: &str, body: &str, expected: &str) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/chat/completions", listener.local_addr().unwrap());
        let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let expected = expected.to_owned();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") { let mut byte = [0]; stream.read_exact(&mut byte).await.unwrap(); request.push(byte[0]); }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with(&expected));
            stream.write_all(response.as_bytes()).await.unwrap();
            request
        });
        (endpoint, task)
    }

    #[tokio::test]
    async fn authenticated_check_lists_models_without_generation() {
        let (endpoint, server) = fixture("200 OK", r#"{"data":[{"id":"model-b"},{"id":"model-a","context_length":4096},{"id":"model-a"}]}"#, "GET /v1/models HTTP/1.1").await;
        let models = check(PresetProbe { protocol: PresetProtocol::OpenAi(OpenAiProtocol::Ollama), endpoint, key: Some(SecretKey::new("fixture-key")) }).await.unwrap();
        assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["model-a", "model-b"]);
        assert_eq!(models[0].context_length, Some(4096));
        assert!(server.await.unwrap().to_lowercase().contains("authorization: bearer fixture-key"));
    }

    #[tokio::test]
    async fn failed_check_reports_status_without_echoing_secret() {
        let (endpoint, server) = fixture("401 Unauthorized", r#"{"error":"fixture-key"}"#, "GET /v1/models HTTP/1.1").await;
        let error = check(PresetProbe { protocol: PresetProtocol::OpenAi(OpenAiProtocol::Compatible), endpoint, key: Some(SecretKey::new("fixture-key")) }).await.unwrap_err();
        assert_eq!(error, "HTTP 401");
        server.await.unwrap();
    }
}
