pub const APP_NAME: &str = "ModelDeck";

/// Supported provider-backed clients. Legacy enum values remain readable for
/// database compatibility, but are excluded from automatic client operations.
pub fn supports_provider_app(app: &crate::app_config::AppType) -> bool {
    use crate::app_config::AppType;
    matches!(
        app,
        AppType::Codex
            | AppType::Claude
            | AppType::ClaudeDesktop
            | AppType::GrokBuild
            | AppType::OpenCode
            | AppType::Hermes
    )
}

pub(crate) fn is_copilot_provider_type(kind: &str) -> bool {
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "github_copilot" | "github-copilot" | "githubcopilot"
    )
}

pub(crate) fn is_copilot_endpoint(base_url: &str) -> bool {
    url::Url::parse(base_url).is_ok_and(|url| {
        url.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.');
            host == "githubcopilot.com" || host.ends_with(".githubcopilot.com")
        })
    })
}

/// Old resources can still be edited or deleted, but cannot be used upstream.
pub(crate) fn is_retired_upstream(base_url: &str, meta: Option<&serde_json::Value>) -> bool {
    is_copilot_endpoint(base_url)
        || meta.is_some_and(|meta| {
            ["/providerType", "/authBinding/authProvider"]
                .iter()
                .any(|field| {
                    meta.pointer(field)
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(is_copilot_provider_type)
                })
        })
}
