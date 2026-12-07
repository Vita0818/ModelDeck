use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    OpenaiChat,
    OpenaiResponses,
    Anthropic,
    Gemini,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenaiChat => "openai-chat",
            Self::OpenaiResponses => "openai-responses",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub protocol: Protocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_meta: Option<serde_json::Value>,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub key_env: String,
    #[serde(default)]
    pub key_source: Option<String>,
}

impl UpstreamProvider {
    pub(super) fn is_retired(&self) -> bool {
        crate::product::is_retired_upstream(&self.base_url, self.provider_meta.as_ref())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelResource {
    pub id: String,
    pub provider_id: String,
    pub upstream_id: String,
    pub name: String,
    pub context: u64,
    pub output: u64,
    #[serde(default)]
    pub reasoning: Vec<String>,
    #[serde(default)]
    pub reasoning_supported: Option<bool>,
    /// Explicit Claude compatibility identity for a deployment with an opaque ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_behaves_as: Option<String>,
    #[serde(default = "yes")]
    pub tools: bool,
    #[serde(default)]
    pub images: bool,
}

pub(super) const CLAUDE_LONG_CONTEXT_TOKENS: u64 = 1_000_000;

pub(super) fn canonical_claude_model(id: &str) -> Option<String> {
    let (id, _) = super::strip_claude_context_suffix(id.trim());
    let id = id.rsplit('/').next()?.to_ascii_lowercase();
    let id = id.rsplit("anthropic.").next()?.split(':').next()?;
    let id = id.replace('.', "-");
    let mut parts = id.strip_prefix("claude-")?.split('-');
    let family = parts.next()?;
    if !matches!(family, "opus" | "sonnet" | "haiku" | "fable" | "mythos") {
        return None;
    }
    let version = |part: &str| part.len() <= 2 && part.parse::<u8>().is_ok();
    let major = parts.next().filter(|part| version(part))?;
    let mut model = format!("claude-{family}-{major}");
    if let Some(minor) = parts.next().filter(|part| version(part)) {
        model.push('-');
        model.push_str(minor);
    }
    Some(model)
}

pub(super) fn claude_max_effort(levels: &[String]) -> Option<&'static str> {
    ["max", "xhigh", "high", "medium", "low"]
        .into_iter()
        .find(|level| levels.iter().any(|candidate| candidate == level))
}

impl ModelResource {
    pub(super) fn claude_behaves_as(&self, alias: &str, protocol: Protocol) -> Option<String> {
        if let Some(model) = self
            .claude_behaves_as
            .as_deref()
            .and_then(canonical_claude_model)
            .or_else(|| canonical_claude_model(&self.upstream_id))
        {
            return Some(model);
        }
        if let Some(model) = canonical_claude_model(alias) {
            return Some(model);
        }
        // A GPT Messages bridge can expose a Claude role for the client to use
        // when choosing request features. The outbound model remains the GPT ID.
        if !matches!(protocol, Protocol::OpenaiChat | Protocol::OpenaiResponses)
            || !self.upstream_id.starts_with("gpt-")
            || !crate::proxy::providers::transform::supports_reasoning_effort(&self.upstream_id)
        {
            return None;
        }
        let role = alias
            .strip_prefix("anthropic/")
            .unwrap_or(alias)
            .strip_prefix("claude-")?
            .split('-')
            .next()?;
        match role {
            "fable" => Some("claude-fable-5-1".into()),
            "opus" => Some("claude-opus-5-5".into()),
            "sonnet" => Some("claude-sonnet-5-5".into()),
            "haiku" => Some("claude-haiku-5-5".into()),
            _ => None,
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRoute {
    pub model_id: String,
    #[serde(default)]
    pub effort: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExposedEndpoint {
    pub id: String,
    pub name: String,
    pub protocols: Vec<Protocol>,
    /// Public ingress to this endpoint, including its /deck/<id> prefix.
    #[serde(default)]
    pub public_url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub routes: BTreeMap<String, ModelRoute>,
}

/// References only. Provider credentials, model metadata and tiers belong to
/// the global resource graph, never to a harness binding.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessBinding {
    pub endpoint_id: String,
    pub model: String,
    #[serde(default)]
    pub utility_model: String,
    #[serde(default)]
    pub executable: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_protocol: Option<Protocol>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub imported_providers: usize,
    pub imported_models: usize,
    pub retained: Vec<String>,
}

/// Preserve selections for removed clients without keeping them active or
/// allowing their references to prevent edits to the current resource graph.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetiredBindings {
    #[serde(default)]
    pub bindings: BTreeMap<String, HarnessBinding>,
    #[serde(default)]
    pub active_bindings: BTreeMap<String, HarnessBinding>,
}

impl RetiredBindings {
    fn is_empty(&self) -> bool {
        self.bindings.is_empty() && self.active_bindings.is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStore {
    pub schema_version: u32,
    pub revision: u64,
    pub providers: BTreeMap<String, UpstreamProvider>,
    pub models: BTreeMap<String, ModelResource>,
    pub endpoints: BTreeMap<String, ExposedEndpoint>,
    pub bindings: BTreeMap<String, HarnessBinding>,
    pub active_bindings: BTreeMap<String, HarnessBinding>,
    #[serde(default, skip_serializing_if = "RetiredBindings::is_empty")]
    pub retired_bindings: RetiredBindings,
    pub migration: MigrationReport,
}

impl Default for DeckStore {
    fn default() -> Self {
        Self {
            schema_version: 1,
            revision: 0,
            providers: BTreeMap::new(),
            models: BTreeMap::new(),
            endpoints: BTreeMap::new(),
            bindings: BTreeMap::new(),
            active_bindings: BTreeMap::new(),
            retired_bindings: RetiredBindings::default(),
            migration: MigrationReport::default(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compatibility {
    pub client: String,
    pub endpoint_id: String,
    pub models: Vec<String>,
    pub issue: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckView {
    pub store: DeckStore,
    pub compatibility: Vec<Compatibility>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retired_provider_ids: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable_clients: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable_active_clients: Vec<String>,
    pub origin: String,
    pub commands: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restored_without_backup: bool,
}
