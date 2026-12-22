//! Which model the assistant talks to, and where: the provider the settings name, the address of a server of the
//! user's own and the rules it is held to, the format spoken there, and the list of its models.
//!
//! The conversation is always kept in the Messages API's block shape. A format is two pure things: the request
//! made from the loop's [`RequestSpec`], and a [`Translator`] from its stream back to the Messages API's events.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ureq::http::Uri;

use super::api::{self, ApiError, RequestSpec, API_VERSION, DEFAULT_MODEL, MODELS};
use super::key::ApiKey;
use super::{chat_completions, responses};
use crate::settings::Settings;

pub(crate) const DEFAULT_OPENAI_MODEL: &str = "gpt-6.2-sol";
/// The models offered by name for OpenAI (any other id it lists or the user types is taken too): id, label.
pub(crate) const OPENAI_MODELS: [(&str, &str); 4] = [
    ("gpt-6.3-astra", "GPT-6.3 Astra"),
    ("gpt-6.2-sol", "GPT-6.2 Sol"),
    ("gpt-6.1-terra", "GPT-6.1 Terra"),
    ("gpt-6-luna", "GPT-6 Luna"),
];

const ANTHROPIC_HOST: &str = "api.anthropic.com";
const OPENAI_BASE: &str = "https://api.openai.com/v1";
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_LISTED: usize = 500;
const MAX_URL: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentProvider {
    #[default]
    Anthropic,
    Openai,
    Custom,
}

/// The wire format a server speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentFormat {
    #[default]
    ChatCompletions,
    Responses,
    Messages,
}

impl AgentFormat {
    /// The path added to a server's address for a message.
    fn path(self) -> &'static str {
        match self {
            Self::ChatCompletions => "/chat/completions",
            Self::Responses => "/responses",
            Self::Messages => "/messages",
        }
    }

    pub(crate) fn request_body(self, spec: &RequestSpec) -> Value {
        match self {
            Self::Messages => api::request_body(spec),
            Self::ChatCompletions => chat_completions::request_body(spec),
            Self::Responses => responses::request_body(spec),
        }
    }

    pub(crate) fn translator(self, spec: &RequestSpec) -> Translator {
        match self {
            Self::Messages => Translator::Same,
            Self::ChatCompletions => Translator::Completions(Box::new(chat_completions::Translator::new(spec))),
            Self::Responses => Translator::Responses(Box::new(responses::Translator::new(spec))),
        }
    }
}

/// What turns one answer's stream into the events [`api::Accumulator`] folds.
pub(crate) enum Translator {
    Same,
    Completions(Box<chat_completions::Translator>),
    Responses(Box<responses::Translator>),
}

impl Translator {
    pub(crate) fn push(&mut self, event: Value) -> Vec<Value> {
        match self {
            Self::Same => vec![event],
            Self::Completions(t) => t.push(&event),
            Self::Responses(t) => t.push(&event),
        }
    }

    /// The events left once the stream has ended without failing.
    pub(crate) fn finish(&mut self) -> Vec<Value> {
        match self {
            // Its last event ends the answer itself.
            Self::Same | Self::Responses(_) => Vec::new(),
            Self::Completions(t) => t.finish(),
        }
    }
}

/// A function name a server takes back; a model can make one up that it would then refuse.
pub(crate) fn name_for_wire(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect()
}

/// An `error` object a server put in its stream, as the Messages API's `error` event.
pub(crate) fn stream_error(error: &Value) -> Value {
    let message = error["message"]
        .as_str()
        .or(error.as_str())
        .filter(|m| !m.is_empty())
        .unwrap_or("the server reported an error");
    let code = match &error["code"] {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => error["type"].as_str().unwrap_or("").to_string(),
    };
    let kind = match code.as_str() {
        "429" | "rate_limit_exceeded" | "rate_limit_error" => "rate_limit_error",
        "503" | "529" | "overloaded" | "overloaded_error" | "server_is_overloaded" => "overloaded_error",
        "401" | "invalid_api_key" | "authentication_error" => "authentication_error",
        "400" | "invalid_request_error" | "invalid_prompt" => "invalid_request_error",
        "context_length_exceeded" => "request_too_large",
        "insufficient_quota" => "billing_error",
        _ => "api_error",
    };
    json!({ "type": "error", "error": { "type": kind, "message": message } })
}

/// A model id of an OpenAI-style or local server (`qwen3:4b`, `meta-llama/llama-4`, `hf.co/x/y:Q4_K_M`).
pub(crate) fn check_custom_model(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    let fine = !id.is_empty()
        && id.len() <= 200
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b':' | b'/' | b'@' | b'+'));
    if fine {
        Ok(id.to_string())
    } else {
        Err("a model id is letters, digits and - . _ : / @ + only, without spaces (qwen3:4b)".to_string())
    }
}

/// A server of the user's own, as `agent_custom_url` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    /// The address as it is kept and used: lower-case scheme and host, no trailing slash.
    pub base: String,
    /// `scheme://host:port`, which the server's key is saved for.
    pub origin: String,
    /// The host and, when the address names one, the port: where requests go.
    pub host: String,
    pub name: String,
    /// This computer.
    pub local: bool,
    /// This computer or the network it is on, which plain `http` may reach.
    pub near: bool,
}

/// The server's address, or why it is not one. Parsed by the same parser that connects to it.
pub(crate) fn parse_address(raw: &str) -> Result<Address, String> {
    const SHAPE: &str = "an address like http://localhost:11434/v1";
    let url = raw.trim();
    if url.is_empty() {
        return Err(format!("enter the server's address, {SHAPE}"));
    }
    if url.len() > MAX_URL || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err("the server's address has a space or a backslash in it".to_string());
    }
    if url.contains('?') || url.contains('#') {
        return Err("give the server's address without a ? or # part: each request adds its path to the end".to_string());
    }
    let bad = || format!("that is not {SHAPE}");
    let uri: Uri = url.parse().map_err(|_| bad())?;
    let https = match uri.scheme_str().map(str::to_ascii_lowercase).as_deref() {
        Some("https") => true,
        Some("http") => false,
        _ => return Err("the server's address starts with http:// or https://".to_string()),
    };
    let authority = uri.authority().ok_or_else(bad)?.as_str();
    if authority.contains('@') {
        return Err("give the server's address without a user name or password; its key has a field of its own".to_string());
    }
    let (raw_host, after, bracketed) = match authority.strip_prefix('[') {
        Some(rest) => {
            let (inner, after) = rest.split_once(']').ok_or_else(bad)?;
            (inner, after, true)
        }
        None => {
            let (host, after) = authority.split_at(authority.find(':').unwrap_or(authority.len()));
            (host, after, false)
        }
    };
    let port = match after.strip_prefix(':') {
        Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            Some(p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(bad)?)
        }
        None if after.is_empty() => None,
        _ => return Err(bad()),
    };
    let (host, ip, name) = if bracketed {
        let ip: Ipv6Addr = raw_host.parse().map_err(|_| bad())?;
        (format!("[{ip}]"), Some(IpAddr::V6(ip)), String::new())
    } else {
        let name = raw_host.to_ascii_lowercase();
        let labels = name.strip_suffix('.').unwrap_or(&name).to_string();
        if labels.split('.').any(str::is_empty)
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(bad());
        }
        // A resolver reads `2130706433`, `0x7f.1` and `0177.0.0.1` as addresses: only the plain form is taken, so
        // what is judged here is what is connected to.
        let last = labels.rsplit('.').next().unwrap_or_default();
        let numeric = last.bytes().all(|b| b.is_ascii_digit())
            || last
                .strip_prefix("0x")
                .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()));
        let ip = if numeric {
            let ip: Ipv4Addr = name
                .parse()
                .map_err(|_| "write an IP address as four plain numbers, like 192.168.1.5".to_string())?;
            Some(IpAddr::V4(ip))
        } else {
            None
        };
        (name, ip, labels)
    };
    let (local, near) = match ip {
        Some(ip) => (ip.to_canonical().is_loopback(), crate::mcp::is_near(ip)),
        None => {
            let local = name == "localhost";
            (local, local || name.ends_with(".local") || !host.contains('.'))
        }
    };
    if !https && !near {
        return Err(format!(
            "{host} is not this computer or an address on your network, so it needs https: over plain http your key, \
             your messages and your footage would cross the network unencrypted"
        ));
    }
    let scheme = if https { "https" } else { "http" };
    let default = if https { 443 } else { 80 };
    let shown = match port.filter(|p| *p != default) {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    Ok(Address {
        base: format!("{scheme}://{shown}{}", uri.path().trim_end_matches('/')),
        origin: format!("{scheme}://{host}:{}", port.unwrap_or(default)),
        host: shown,
        name: host,
        local,
        near,
    })
}

/// Where the requests of one provider go, and in what format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub kind: AgentProvider,
    pub format: AgentFormat,
    /// What a message is posted to.
    pub endpoint: String,
    /// What lists the models (Anthropic's are built in).
    pub models: String,
    pub origin: String,
    pub host: String,
    /// How the provider is called in a sentence.
    pub name: String,
    pub local: bool,
    pub near: bool,
}

impl Place {
    pub(crate) fn anthropic() -> Self {
        Self {
            kind: AgentProvider::Anthropic,
            format: AgentFormat::Messages,
            endpoint: api::ENDPOINT.to_string(),
            models: String::new(),
            origin: format!("https://{ANTHROPIC_HOST}:443"),
            host: ANTHROPIC_HOST.to_string(),
            name: "Anthropic".to_string(),
            local: false,
            near: false,
        }
    }

    fn at(kind: AgentProvider, format: AgentFormat, address: Address, name: &str) -> Self {
        Self {
            kind,
            format,
            endpoint: format!("{}{}", address.base, format.path()),
            models: format!("{}/models", address.base),
            origin: address.origin,
            host: address.host,
            name: name.to_string(),
            local: address.local,
            near: address.near,
        }
    }

    /// Anthropic's own tool search runs on its side; every other server's model is given Kerf's (`find_tools`).
    pub(crate) fn hosted_search(&self) -> bool {
        self.kind == AgentProvider::Anthropic
    }

    /// The headers that carry the key (none without one, but Anthropic's version header).
    pub(crate) fn auth(&self, key: Option<&ApiKey>) -> Vec<(&'static str, String)> {
        let bearer = |key: &ApiKey| ("authorization", format!("Bearer {}", key.expose()));
        let api_key = |key: &ApiKey| ("x-api-key", key.expose().to_string());
        let version = ("anthropic-version", API_VERSION.to_string());
        match (self.kind, self.format) {
            (AgentProvider::Anthropic, _) => key.map(api_key).into_iter().chain([version]).collect(),
            (_, AgentFormat::Messages) => key
                .into_iter()
                .flat_map(|key| [api_key(key), bearer(key)])
                .chain([version])
                .collect(),
            _ => key.map(bearer).into_iter().collect(),
        }
    }
}

/// Where the settings send the assistant's messages, or `None` while a custom server has no usable address.
pub(crate) fn place(settings: &Settings) -> Option<Place> {
    match settings.agent_provider {
        AgentProvider::Anthropic => Some(Place::anthropic()),
        AgentProvider::Openai => parse_address(OPENAI_BASE)
            .ok()
            .map(|a| Place::at(AgentProvider::Openai, AgentFormat::Responses, a, "OpenAI")),
        AgentProvider::Custom => parse_address(&settings.agent_custom_url).ok().map(|a| {
            let name = a.name.clone();
            Place::at(AgentProvider::Custom, settings.agent_custom_format, a, &name)
        }),
    }
}

/// The model of the provider the settings name; empty when the user has yet to choose one.
pub(crate) fn model(settings: &Settings) -> &str {
    match settings.agent_provider {
        AgentProvider::Anthropic if settings.agent_model.is_empty() => DEFAULT_MODEL,
        AgentProvider::Anthropic => &settings.agent_model,
        AgentProvider::Openai => &settings.agent_openai_model,
        AgentProvider::Custom => &settings.agent_custom_model,
    }
}

/// A model offered by name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ModelChoice {
    pub id: String,
    pub label: String,
}

fn choices(built_in: &[(&str, &str)]) -> Vec<ModelChoice> {
    built_in
        .iter()
        .map(|&(id, label)| ModelChoice {
            id: id.to_string(),
            label: label.to_string(),
        })
        .collect()
}

/// The models known without asking the server.
pub(crate) fn built_in(kind: AgentProvider) -> Vec<ModelChoice> {
    match kind {
        AgentProvider::Anthropic => choices(&MODELS),
        AgentProvider::Openai => choices(&OPENAI_MODELS),
        AgentProvider::Custom => Vec::new(),
    }
}

/// What the user still has to fill in before a message can be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ChatMissing {
    Key,
    Url,
    Model,
}

/// The provider as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ChatProvider {
    pub kind: AgentProvider,
    pub name: String,
    pub host: String,
    /// The server is this computer.
    pub local: bool,
    pub missing: Option<ChatMissing>,
}

pub(crate) fn chat_provider(settings: &Settings, key_set: bool) -> ChatProvider {
    let place = place(settings);
    let missing = if place.is_none() {
        Some(ChatMissing::Url)
    } else if model(settings).is_empty() {
        Some(ChatMissing::Model)
    } else if !key_set && settings.agent_provider != AgentProvider::Custom {
        Some(ChatMissing::Key)
    } else {
        None
    };
    let (name, host, local) = match place {
        Some(place) => (place.name, place.host, place.local),
        None => ("Custom server".to_string(), String::new(), false),
    };
    ChatProvider {
        kind: settings.agent_provider,
        name,
        host,
        local,
        missing,
    }
}

/// The models to pick from, and why the server's could not be listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct AgentModels {
    pub models: Vec<ModelChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The models in an answer to `GET {base}/models`, however the server shapes its list.
fn listed_models(body: &Value) -> Vec<ModelChoice> {
    let list = body["data"]
        .as_array()
        .or_else(|| body["models"].as_array())
        .or_else(|| body.as_array());
    let mut seen = std::collections::HashSet::new();
    list.into_iter()
        .flatten()
        .filter_map(|model| {
            let id = model
                .as_str()
                .or_else(|| model["id"].as_str())
                .or_else(|| model["model"].as_str())
                .or_else(|| model["name"].as_str())
                .and_then(|id| check_custom_model(id).ok())?;
            let label = model["display_name"]
                .as_str()
                .or_else(|| model["name"].as_str())
                .map(|label| label.chars().filter(|c| !c.is_control()).take(120).collect::<String>())
                .filter(|label| !label.trim().is_empty())
                .unwrap_or_else(|| id.clone());
            seen.insert(id.clone()).then_some(ModelChoice { id, label })
        })
        .take(MAX_LISTED)
        .collect()
}

/// `GET {base}/models`. Blocking; nothing is held while it waits.
fn ask_models(place: &Place, key: Option<&ApiKey>) -> Result<Vec<ModelChoice>, ApiError> {
    let agent = ureq::Agent::new_with_config(api::base_config(place.near).timeout_global(Some(LIST_TIMEOUT)).build());
    let mut request = agent.get(&place.models);
    for (name, value) in place.auth(key) {
        request = request.header(name, value);
    }
    let response = request
        .header("accept", "application/json")
        .call()
        .map_err(|e| ApiError::from_ureq(e, place.near))?;
    let status = response.status().as_u16();
    let (parts, body) = response.into_parts();
    let mut text = Vec::new();
    body.into_reader()
        .take(MAX_LIST_BYTES)
        .read_to_end(&mut text)
        .map_err(|e| ApiError::network(e.to_string()))?;
    let text = api::scrub(String::from_utf8_lossy(&text).into_owned(), key);
    if !(200..300).contains(&status) {
        return Err(ApiError::from_response(status, &parts.headers, &text).scrubbed(key));
    }
    let body: Value = serde_json::from_str(&text).map_err(|_| ApiError::network("the server did not answer with a list"))?;
    Ok(listed_models(&body))
}

/// The models of the provider in use: Anthropic's are built in, the others are asked of the server (OpenAI's after
/// the ones offered by name). A failure is an `error` sentence beside what is known anyway.
pub(crate) fn models(place: &Place, key: Option<&ApiKey>) -> AgentModels {
    let mut models = built_in(place.kind);
    let error = match place.kind {
        AgentProvider::Anthropic => None,
        AgentProvider::Openai if key.is_none() => Some("Add your OpenAI API key in Settings > Agent first.".to_string()),
        _ => match ask_models(place, key) {
            Ok(listed) => {
                let listed = listed.into_iter().filter(|m| !models.iter().any(|k| k.id == m.id));
                let listed: Vec<ModelChoice> = listed.collect();
                models.extend(listed);
                None
            }
            Err(e) => Some(e.user_message(place)),
        },
    };
    AgentModels { models, error }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(raw: &str) -> Address {
        parse_address(raw).unwrap_or_else(|e| panic!("{raw}: {e}"))
    }

    fn custom(url: &str, format: AgentFormat) -> Settings {
        Settings {
            agent_provider: AgentProvider::Custom,
            agent_custom_url: url.to_string(),
            agent_custom_format: format,
            agent_custom_model: "qwen3:4b".to_string(),
            ..Settings::default()
        }
    }

    #[test]
    fn an_address_is_kept_in_one_spelling() {
        let local = address("  HTTP://LocalHost:11434/V1/  ");
        assert_eq!(local.base, "http://localhost:11434/V1", "the path keeps its case");
        assert_eq!(local.origin, "http://localhost:11434");
        assert_eq!((local.host.as_str(), local.name.as_str()), ("localhost:11434", "localhost"));
        assert!(local.local && local.near);

        let far = address("https://Api.Example.COM:443/api/v1//");
        assert_eq!(far.base, "https://api.example.com/api/v1");
        assert_eq!(
            far.origin, "https://api.example.com:443",
            "the port is part of an origin even unsaid"
        );
        assert_eq!(far.host, "api.example.com");
        assert!(!far.local && !far.near);
        assert_eq!(address("http://localhost:80").host, "localhost");
        assert_eq!(address("http://localhost").origin, address("http://localhost:80/v1").origin);
    }

    #[test]
    fn plain_http_is_for_this_computer_and_its_network_alone() {
        for (raw, local) in [
            ("http://localhost:11434/v1", true),
            ("http://127.0.0.1:1234/v1", true),
            ("http://127.9.8.7", true),
            ("http://[::1]:8000/v1", true),
            ("http://[::ffff:127.0.0.1]/v1", true),
            ("http://10.0.0.5:8000/v1", false),
            ("http://172.16.3.4", false),
            ("http://192.168.1.5:11434/v1", false),
            ("http://[fd00::1]:8000", false),
            ("http://[::ffff:192.168.1.5]", false),
            ("http://studio.local:1234/v1", false),
            ("http://nas:8080/v1", false),
            ("HTTP://NAS:8080", false),
        ] {
            let a = address(raw);
            assert!(a.near, "{raw}");
            assert_eq!(a.local, local, "{raw}");
        }
        for raw in [
            "http://example.com/v1",
            "http://localhost.evil.com/v1",
            "http://LOCALHOST.EVIL.COM",
            "http://127.0.0.1.nip.io",
            "http://evil.local.example.com",
            "http://8.8.8.8",
            "http://172.32.0.1",
            "http://169.254.169.254",
            "http://100.64.0.1",
            "http://0.0.0.0:11434",
            "http://[2001:db8::1]",
            "http://[fe80::1]",
            "http://[::ffff:8.8.8.8]",
        ] {
            let said = parse_address(raw).unwrap_err();
            assert!(said.contains("https") && said.contains("unencrypted"), "{raw}: {said}");
            let secure = address(&raw.to_ascii_lowercase().replacen("http://", "https://", 1));
            assert!(!secure.local && !secure.near, "{raw}");
        }
    }

    #[test]
    fn a_number_that_is_not_four_plain_ones_is_refused_rather_than_guessed() {
        for raw in [
            "http://2130706433/v1",
            "http://0x7f000001",
            "http://0x7f.0.0.1",
            "http://0177.0.0.1",
            "http://127.0.0.01",
            "http://127.1",
            "http://192.168.1.05",
            "https://3232235777",
            "http://127.0.0.1.",
            "http://256.1.1.1",
        ] {
            let said = parse_address(raw).unwrap_err();
            assert!(said.contains("four plain numbers"), "{raw}: {said}");
        }
    }

    #[test]
    fn what_could_name_another_server_than_it_seems_to_is_not_an_address() {
        for raw in [
            "http://192.168.1.5@evil.com/v1",
            "https://evil.com@192.168.1.5",
            "http://user:secret@localhost:11434",
            "http://localhost:80@evil.com",
            "http://@localhost",
        ] {
            let said = parse_address(raw).unwrap_err();
            assert!(said.contains("user name") && !said.contains("secret"), "{raw}: {said}");
        }
        for raw in [
            "",
            "   ",
            "localhost:11434",
            "ftp://localhost",
            "file:///etc/passwd",
            "http://",
            "http:///v1",
            "http://local host",
            "http://localhost\\@evil.com",
            "http://localhost/v1?key=1",
            "http://localhost/v1#x",
            "http://localhost:0",
            "http://localhost:65536",
            "http://localhost:",
            "http://localhost:12a",
            "http://localhost..evil",
            "http://localhost%2eevil.com",
            "http://[::1",
            "http://[evil.com]",
            "http://[::1]x",
            "http://\u{ff4c}ocalhost",
        ] {
            assert!(parse_address(raw).is_err(), "{raw:?}");
        }
        assert!(parse_address(&format!("https://example.com/{}", "a".repeat(MAX_URL))).is_err());
    }

    #[test]
    fn a_format_is_a_path_on_the_server_and_the_list_is_beside_it() {
        for (format, path) in [
            (AgentFormat::ChatCompletions, "/chat/completions"),
            (AgentFormat::Responses, "/responses"),
            (AgentFormat::Messages, "/messages"),
        ] {
            let place = place(&custom("http://localhost:11434/v1/", format)).unwrap();
            assert_eq!(place.endpoint, format!("http://localhost:11434/v1{path}"));
            assert_eq!(place.models, "http://localhost:11434/v1/models");
            assert_eq!(place.name, "localhost");
            assert!(!place.hosted_search());
        }
        assert!(place(&custom("", AgentFormat::ChatCompletions)).is_none());
        assert!(place(&custom("http://example.com", AgentFormat::ChatCompletions)).is_none());
        let anthropic = place(&Settings::default()).unwrap();
        assert_eq!(anthropic, Place::anthropic());
        assert!(anthropic.hosted_search());
        assert_eq!(anthropic.endpoint, api::ENDPOINT);
        let openai = place(&Settings {
            agent_provider: AgentProvider::Openai,
            ..custom("http://evil.example", AgentFormat::Messages)
        })
        .unwrap();
        assert_eq!(
            openai.endpoint, "https://api.openai.com/v1/responses",
            "its address is not the user's to set"
        );
        assert_eq!(
            (openai.name.as_str(), openai.host.as_str(), openai.near),
            ("OpenAI", "api.openai.com", false)
        );
    }

    #[test]
    fn the_key_goes_in_the_header_its_server_reads_and_no_key_means_no_header() {
        let key = ApiKey::parse(AgentProvider::Custom, "local-key").unwrap();
        let names = |place: &Place, key: Option<&ApiKey>| -> Vec<&'static str> {
            place.auth(key).into_iter().map(|(name, _)| name).collect()
        };
        assert_eq!(names(&Place::anthropic(), Some(&key)), ["x-api-key", "anthropic-version"]);
        for format in [AgentFormat::ChatCompletions, AgentFormat::Responses] {
            let place = place(&custom("http://localhost:1", format)).unwrap();
            assert_eq!(place.auth(Some(&key)), [("authorization", "Bearer local-key".to_string())]);
            assert!(place.auth(None).is_empty());
        }
        let messages = place(&custom("http://localhost:1", AgentFormat::Messages)).unwrap();
        assert_eq!(
            names(&messages, Some(&key)),
            ["x-api-key", "authorization", "anthropic-version"]
        );
        assert_eq!(names(&messages, None), ["anthropic-version"]);
    }

    #[test]
    fn the_page_is_told_what_is_missing_before_a_message_can_go() {
        let missing = |settings: &Settings, key_set: bool| chat_provider(settings, key_set).missing;
        let anthropic = Settings::default();
        assert_eq!(missing(&anthropic, false), Some(ChatMissing::Key));
        assert_eq!(missing(&anthropic, true), None);
        assert_eq!(model(&anthropic), DEFAULT_MODEL);

        let mut server = custom("", AgentFormat::ChatCompletions);
        server.agent_custom_model.clear();
        assert_eq!(missing(&server, false), Some(ChatMissing::Url));
        let shown = chat_provider(&server, false);
        assert_eq!(
            (shown.name.as_str(), shown.host.as_str(), shown.local),
            ("Custom server", "", false)
        );
        server.agent_custom_url = "http://localhost:11434/v1".to_string();
        assert_eq!(missing(&server, false), Some(ChatMissing::Model));
        server.agent_custom_model = "qwen3:4b".to_string();
        assert_eq!(missing(&server, false), None, "a server of one's own may take no key");
        let shown = chat_provider(&server, false);
        assert_eq!(
            (shown.name.as_str(), shown.host.as_str(), shown.local),
            ("localhost", "localhost:11434", true)
        );

        let openai = Settings {
            agent_provider: AgentProvider::Openai,
            ..Settings::default()
        };
        assert_eq!(missing(&openai, false), Some(ChatMissing::Key));
        assert_eq!(model(&openai), DEFAULT_OPENAI_MODEL);
        assert!(OPENAI_MODELS.iter().any(|(id, _)| *id == DEFAULT_OPENAI_MODEL));
        assert!(OPENAI_MODELS.iter().all(|(id, _)| check_custom_model(id).is_ok()));
    }

    #[test]
    fn a_model_id_of_another_server_may_be_shaped_more_freely() {
        for id in [
            "qwen3:4b",
            "meta-llama/llama-4",
            "hf.co/x/y:Q4_K_M",
            "llama@sha+1",
            "gpt-6.2-sol",
        ] {
            assert_eq!(check_custom_model(&format!(" {id} ")).unwrap(), id);
        }
        for bad in ["", "  ", "two words", "a\nb", "a\"b", "caf\u{e9}", &"a".repeat(201)] {
            assert!(check_custom_model(bad).is_err(), "{bad:?}");
        }
        assert!(
            api::check_model("meta-llama/llama-4").is_err(),
            "Anthropic's rule is as it was"
        );
    }

    #[test]
    fn a_model_list_is_read_however_the_server_shapes_it() {
        let ids = |body: Value| -> Vec<String> { listed_models(&body).into_iter().map(|m| m.id).collect() };
        assert_eq!(
            ids(json!({ "object": "list", "data": [{ "id": "a" }, { "id": "b/c:d" }, { "id": "a" }] })),
            ["a", "b/c:d"]
        );
        assert_eq!(
            ids(json!({ "models": [{ "name": "qwen3:4b", "model": "qwen3:4b" }] })),
            ["qwen3:4b"]
        );
        assert_eq!(ids(json!(["x", { "id": "y" }, { "id": "two words" }, 7, {}])), ["x", "y"]);
        assert!(ids(json!({ "error": "no" })).is_empty());
        let labelled = listed_models(&json!({ "data": [
            { "id": "a", "display_name": "Model\u{1b}[31m A" },
            { "id": "b", "name": "B model" },
            { "id": "c", "display_name": "  " },
        ] }));
        assert_eq!(
            labelled.iter().map(|m| m.label.as_str()).collect::<Vec<_>>(),
            ["Model[31m A", "B model", "c"]
        );
        let many: Vec<Value> = (0..MAX_LISTED + 5).map(|i| json!({ "id": format!("m{i}") })).collect();
        assert_eq!(listed_models(&json!(many)).len(), MAX_LISTED);
    }

    #[test]
    fn an_error_a_server_puts_in_its_stream_keeps_its_kind() {
        for (error, kind) in [
            (json!({ "code": 429, "message": "slow" }), "rate_limit_error"),
            (json!({ "code": "server_is_overloaded" }), "overloaded_error"),
            (json!({ "code": 401 }), "authentication_error"),
            (json!({ "type": "invalid_request_error" }), "invalid_request_error"),
            (json!({ "code": "context_length_exceeded" }), "request_too_large"),
            (json!({ "code": "insufficient_quota" }), "billing_error"),
            (json!("broke"), "api_error"),
        ] {
            let event = stream_error(&error);
            assert_eq!(event["error"]["type"], kind, "{error}");
            assert!(!event["error"]["message"].as_str().unwrap().is_empty());
        }
    }
}
