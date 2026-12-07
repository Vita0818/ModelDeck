//! Distribution sources are deliberately compiled into the app. IPC accepts an
//! ID and an action, never a URL, package name, shell fragment or executable.
#[derive(Clone, Copy)]
pub struct Harness {
    pub id: &'static str,
    pub binaries: &'static [&'static str],
    pub app: Option<&'static str>,
    pub website: &'static str,
    pub npm: Option<&'static str>,
    pub installer: Option<&'static str>,
    pub update: Option<&'static str>,
    pub brew: &'static [&'static str],
}

pub const CATALOG: &[Harness] = &[
    Harness {
        id: "codex",
        binaries: &["codex"],
        app: None,
        website: "https://developers.openai.com/codex/cli",
        npm: Some("@openai/codex"),
        installer: None,
        update: None,
        brew: &["codex"],
    },
    Harness {
        id: "claude",
        binaries: &["claude"],
        app: None,
        website: "https://code.claude.com/docs/en/setup",
        npm: Some("@anthropic-ai/claude-code"),
        installer: Some("https://claude.ai/install.sh"),
        update: Some("update"),
        brew: &["claude-code", "claude-code@latest"],
    },
    Harness {
        id: "claude-desktop",
        binaries: &[],
        app: Some("Claude"),
        website: "https://claude.ai/download",
        npm: None,
        installer: None,
        update: None,
        brew: &[],
    },
    Harness {
        id: "antigravity",
        binaries: &["agy"],
        app: None,
        website: "https://antigravity.google/docs/cli/install/",
        npm: None,
        installer: Some("https://antigravity.google/cli/install.sh"),
        update: Some("update"),
        brew: &["antigravity-cli"],
    },
    Harness {
        id: "cursor-agent",
        binaries: &["cursor-agent-local", "cursor-agent", "agent"],
        app: None,
        website: "https://cursor.com/docs/cli/installation",
        npm: None,
        installer: Some("https://cursor.com/install"),
        update: Some("update"),
        brew: &[],
    },
    Harness {
        id: "cursor",
        binaries: &["cursor"],
        app: Some("Cursor"),
        website: "https://cursor.com/downloads",
        npm: None,
        installer: None,
        update: None,
        brew: &[],
    },
    Harness {
        id: "grokbuild",
        binaries: &["grok"],
        app: None,
        website: "https://docs.x.ai/build/overview",
        npm: Some("@xai-official/grok"),
        installer: Some("https://x.ai/cli/install.sh"),
        update: Some("update"),
        brew: &[],
    },
    Harness {
        id: "muse",
        binaries: &["muse"],
        app: None,
        website: "https://dev.meta.ai/docs/muse-code",
        npm: None,
        installer: Some("https://dev.meta.ai/install.sh"),
        update: None,
        brew: &[],
    },
    Harness {
        id: "opencode",
        binaries: &["opencode"],
        app: None,
        website: "https://opencode.ai/docs/",
        npm: Some("opencode-ai"),
        installer: Some("https://opencode.ai/install"),
        update: Some("upgrade"),
        brew: &["opencode"],
    },
    Harness {
        id: "hermes",
        binaries: &["hermes"],
        app: None,
        website: "https://hermes-agent.nousresearch.com/docs/getting-started/installation",
        npm: None,
        installer: Some("https://hermes-agent.nousresearch.com/install.sh"),
        update: Some("update"),
        brew: &[],
    },
];

pub fn lookup(id: &str) -> Result<&'static Harness, String> {
    CATALOG
        .iter()
        .find(|h| h.id == id)
        .ok_or_else(|| "Unknown harness".into())
}
