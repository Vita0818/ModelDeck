//! Recovery when an old installation has active bindings but no snapshots.
//! Remove only identifiable ModelDeck overrides; never invent prior settings.
use super::{restoration, ClientProfile, DeckStore, Snapshot};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs};

pub(super) struct Ownership {
    token: String,
    endpoint: String,
    aliases: BTreeSet<String>,
    context: Option<u64>,
    output: Option<u64>,
}

impl Ownership {
    pub(super) fn from_profile(profile: &ClientProfile) -> Self {
        let model = profile
            .models
            .iter()
            .find(|m| m.id == profile.default_model);
        Self {
            token: profile.local_token.clone(),
            endpoint: profile.endpoint.clone(),
            aliases: profile.models.iter().map(|m| m.id.clone()).collect(),
            context: model.map(|m| m.context),
            output: model.map(|m| m.output),
        }
    }

    pub(super) fn from_store(store: &DeckStore, client: &str) -> Result<Self, String> {
        let binding = store
            .active_bindings
            .get(client)
            .ok_or("No applied connection to restore")?;
        let endpoint = store.endpoints.get(&binding.endpoint_id)
            .ok_or("Cannot identify the applied endpoint without its resource record or an original backup")?;
        let model = endpoint
            .routes
            .get(&binding.model)
            .and_then(|r| store.models.get(&r.model_id));
        let mut aliases: BTreeSet<_> = endpoint.routes.keys().cloned().collect();
        aliases.insert(binding.model.clone());
        if !binding.utility_model.is_empty() {
            aliases.insert(binding.utility_model.clone());
        }
        Ok(Self {
            token: endpoint.token.clone(),
            endpoint: if client == "cursor" {
                format!("{}/v1", endpoint.public_url.trim_end_matches('/'))
            } else {
                endpoint.public_url.clone()
            },
            aliases,
            context: model.map(|m| m.context),
            output: model.map(|m| m.output),
        })
    }

    fn model(&self, value: Option<&Value>) -> bool {
        value
            .and_then(Value::as_str)
            .is_some_and(|id| self.aliases.contains(id))
    }

    fn base(&self, client: &str, value: Option<&Value>) -> bool {
        let Some(base) = value.and_then(Value::as_str) else {
            return false;
        };
        let base = base.trim_end_matches('/');
        let expected = self.endpoint.trim_end_matches('/');
        if !expected.is_empty() && (base == expected || base == format!("{expected}/v1")) {
            return true;
        }
        url::Url::parse(base).is_ok_and(|url| {
            let path = url.path().trim_end_matches('/');
            ["deck-clients", "model-clients"].iter().any(|prefix| {
                path == format!("/{prefix}/{client}") || path == format!("/{prefix}/{client}/v1")
            })
        })
    }

    fn connection(
        &self,
        client: &str,
        base: Option<&Value>,
        token: Option<&Value>,
    ) -> Result<bool, String> {
        let owned_base = self.base(client, base);
        let owned_token =
            !self.token.is_empty() && token.and_then(Value::as_str) == Some(self.token.as_str());
        if owned_base != owned_token {
            return Err(format!("{client}: the model endpoint or credential changed; cannot safely recover without the original backup"));
        }
        Ok(owned_base && owned_token)
    }
}

fn remove(value: &mut Value, path: &[&str]) {
    let Some((head, tail)) = path.split_first() else {
        return;
    };
    let Some(map) = value.as_object_mut() else {
        return;
    };
    if tail.is_empty() {
        map.remove(*head);
        return;
    }
    if let Some(child) = map.get_mut(*head) {
        remove(child, tail);
        if child.as_object().is_some_and(|m| m.is_empty()) {
            map.remove(*head);
        }
    }
}

pub(super) fn managed_launcher(snapshot: &Snapshot) -> bool {
    snapshot
        .bytes
        .as_deref()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .is_some_and(|text| {
            text.starts_with("#!/bin/sh\n# Managed by ModelDeck:")
                || text.starts_with("#!/bin/sh\n# Managed by CC Switch:")
        })
}

fn rewrite(
    snapshot: &mut Snapshot,
    old: &Value,
    value: &Value,
    remove_empty: bool,
) -> Result<(), String> {
    if old == value {
        return Ok(());
    }
    snapshot.bytes = if remove_empty && value.as_object().is_some_and(|m| m.is_empty()) {
        None
    } else {
        Some(restoration::encode(
            &snapshot.path,
            snapshot.bytes.as_deref().unwrap_or_default(),
            old,
            value,
        )?)
    };
    Ok(())
}

fn clean_claude(value: &mut Value, ownership: &Ownership) -> Result<(), String> {
    let owned = ownership.connection(
        "claude",
        value.pointer("/env/ANTHROPIC_BASE_URL"),
        value.pointer("/env/ANTHROPIC_AUTH_TOKEN"),
    )?;
    if !owned {
        return Ok(());
    }
    remove(value, &["env", "ANTHROPIC_BASE_URL"]);
    remove(value, &["env", "ANTHROPIC_AUTH_TOKEN"]);
    for field in [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_DEFAULT_FABLE_MODEL",
    ] {
        remove(value, &["env", field]);
    }
    remove(value, &["model"]);
    if let Some(picker) = value.get_mut("modelPicker") {
        if let Some(options) = picker.get_mut("options").and_then(Value::as_array_mut) {
            options.retain(|row| {
                let model = row.get("model").and_then(Value::as_str);
                !model.is_some_and(|model| {
                    ownership
                        .aliases
                        .contains(crate::deck::strip_claude_context_suffix(model).0)
                })
            });
            if options.is_empty() {
                remove(picker, &["options"]);
            }
        }
        if picker.get("replaceBuiltInOptions") == Some(&json!(true)) {
            remove(picker, &["replaceBuiltInOptions"]);
        }
        if picker.as_object().is_some_and(|m| m.is_empty()) {
            remove(value, &["modelPicker"]);
        }
    }
    Ok(())
}

fn clean_codex(value: &mut Value, ownership: &Ownership) -> Result<bool, String> {
    let provider = value.pointer("/model_providers/modeldeck");
    let owned = ownership.connection(
        "codex",
        provider.and_then(|v| v.get("base_url")),
        provider.and_then(|v| v.get("experimental_bearer_token")),
    )?;
    if !owned {
        return Ok(false);
    }
    let mut remove_catalog = false;
    if value.get("model_provider").and_then(Value::as_str) == Some("modeldeck") {
        remove(value, &["model_provider"]);
        remove(value, &["model"]);
        remove(value, &["model_reasoning_effort"]);
        let catalog = value
            .get("model_catalog_json")
            .and_then(Value::as_str)
            .is_some_and(crate::codex_config::is_generated_codex_catalog_reference);
        if catalog {
            remove_catalog = true;
            remove(value, &["model_catalog_json"]);
            if value.get("web_search").and_then(Value::as_str) == Some("disabled") {
                remove(value, &["web_search"]);
            }
        }
    }
    remove(value, &["model_providers", "modeldeck"]);
    Ok(remove_catalog)
}

fn clean_grok(value: &mut Value, ownership: &Ownership) -> Result<(), String> {
    let mut owned = Vec::new();
    if let Some(models) = value.get("model").and_then(Value::as_object) {
        for (id, model) in models {
            if ownership.connection("grokbuild", model.get("base_url"), model.get("api_key"))? {
                owned.push(id.clone());
            }
        }
    }
    if value
        .pointer("/models/default")
        .and_then(Value::as_str)
        .is_some_and(|s| owned.iter().any(|id| id == s))
    {
        remove(value, &["models", "default"]);
    }
    for id in owned {
        remove(value, &["model", &id]);
    }
    Ok(())
}

fn clean_opencode(value: &mut Value, ownership: &Ownership) -> Result<(), String> {
    let provider = value.pointer("/provider/modeldeck/options");
    if ownership.connection(
        "opencode",
        provider.and_then(|v| v.get("baseURL")),
        provider.and_then(|v| v.get("apiKey")),
    )? {
        remove(value, &["provider", "modeldeck"]);
        if value
            .get("model")
            .and_then(Value::as_str)
            .is_some_and(|s| s.starts_with("modeldeck/"))
        {
            remove(value, &["model"]);
        }
        if value
            .get("small_model")
            .and_then(Value::as_str)
            .is_some_and(|s| s.starts_with("modeldeck/"))
        {
            remove(value, &["small_model"]);
        }
    }
    Ok(())
}

fn clean_hermes(value: &mut Value, ownership: &Ownership) -> Result<(), String> {
    let mut owned = false;
    if let Some(providers) = value
        .get_mut("custom_providers")
        .and_then(Value::as_array_mut)
    {
        let mut remove_rows = Vec::new();
        for (i, provider) in providers.iter().enumerate() {
            if provider.get("name").and_then(Value::as_str) == Some("modeldeck")
                && ownership.connection(
                    "hermes",
                    provider.get("base_url"),
                    provider.get("api_key"),
                )?
            {
                remove_rows.push(i);
                owned = true;
            }
        }
        for i in remove_rows.into_iter().rev() {
            providers.remove(i);
        }
        if providers.is_empty() {
            remove(value, &["custom_providers"]);
        }
    }
    if owned && value.pointer("/model/provider").and_then(Value::as_str) == Some("modeldeck") {
        remove(value, &["model", "provider"]);
        remove(value, &["model", "default"]);
        if ownership.base("hermes", value.pointer("/model/base_url")) {
            remove(value, &["model", "base_url"]);
        }
        for (field, expected) in [
            ("context_length", ownership.context),
            ("max_tokens", ownership.output),
        ] {
            if expected.is_some()
                && value
                    .get("model")
                    .and_then(|v| v.get(field))
                    .and_then(Value::as_u64)
                    == expected
            {
                remove(value, &["model", field]);
            }
        }
    }
    Ok(())
}

pub(super) fn plan(
    client: &str,
    ownership: &Ownership,
    before: &[Snapshot],
) -> Result<Vec<Snapshot>, String> {
    if client == "cursor" {
        return cursor(ownership, before);
    }
    let mut restored = before.to_vec();
    let launcher_dir = crate::config::get_app_config_dir().join("bin");
    let has_launcher = before
        .iter()
        .any(|s| s.path.parent() == Some(launcher_dir.as_path()) && managed_launcher(s));
    for snapshot in &mut restored {
        if snapshot.path.parent() == Some(launcher_dir.as_path()) && managed_launcher(snapshot) {
            snapshot.bytes = None;
        }
    }
    if client == "cursor-agent" {
        return Ok(restored);
    }
    if client == "claude-desktop" {
        return desktop(ownership, restored);
    }
    let Some(snapshot) = restored.first_mut() else {
        return Err("Native configuration path is unavailable".into());
    };
    let Some(old) = restoration::parse(&snapshot.path, snapshot.bytes.as_deref())? else {
        return Ok(restored);
    };
    if !old.is_object() {
        return Err(format!("Invalid {client} configuration root"));
    }
    let mut value = old.clone();
    let mut remove_catalog = false;
    match client {
        "claude" => clean_claude(&mut value, ownership)?,
        "codex" => {
            remove_catalog = clean_codex(&mut value, ownership)?;
        }
        "grokbuild" => clean_grok(&mut value, ownership)?,
        "opencode" => clean_opencode(&mut value, ownership)?,
        "hermes" => clean_hermes(&mut value, ownership)?,
        "muse" => {
            if ownership.base(client, value.pointer("/endpoint_transport/base_url")) {
                remove(&mut value, &["endpoint_transport", "base_url"]);
                if value
                    .pointer("/endpoint_transport/auth")
                    .and_then(Value::as_str)
                    == Some("bearer")
                {
                    remove(&mut value, &["endpoint_transport", "auth"]);
                }
                remove(&mut value, &["model"]);
            }
        }
        "antigravity" => {
            if has_launcher {
                if ownership.model(value.get("model")) {
                    remove(&mut value, &["model"]);
                    if value.get("modelProvider").and_then(Value::as_str) == Some("gemini") {
                        remove(&mut value, &["modelProvider"]);
                    }
                }
                for alias in &ownership.aliases {
                    let row = value
                        .get("customModelsConfig")
                        .and_then(|v| v.get("customModels"))
                        .and_then(|v| v.get(alias));
                    if row.and_then(|v| v.get("modelId")).and_then(Value::as_str)
                        == Some(alias.as_str())
                    {
                        remove(&mut value, &["customModelsConfig", "customModels", alias]);
                    }
                }
            }
        }
        _ => return Err("Unknown harness".into()),
    }
    rewrite(snapshot, &old, &value, false)?;
    if remove_catalog {
        if let Some(catalog) = restored
            .iter_mut()
            .find(|s| s.path == crate::codex_config::get_codex_model_catalog_path())
        {
            catalog.bytes = None;
        }
    }
    Ok(restored)
}

fn desktop(ownership: &Ownership, mut restored: Vec<Snapshot>) -> Result<Vec<Snapshot>, String> {
    if restored.len() != 4 {
        return Err("Incomplete Claude Desktop configuration paths".into());
    }
    let profile = restoration::parse(&restored[2].path, restored[2].bytes.as_deref())?;
    let meta = restoration::parse(&restored[3].path, restored[3].bytes.as_deref())?;
    let id = crate::claude_desktop_config::PROFILE_ID;
    let owned = ownership.connection(
        "claude-desktop",
        profile
            .as_ref()
            .and_then(|v| v.get("inferenceGatewayBaseUrl")),
        profile
            .as_ref()
            .and_then(|v| v.get("inferenceGatewayApiKey")),
    )? || meta
        .as_ref()
        .and_then(|v| v.get("appliedId"))
        .and_then(Value::as_str)
        == Some(id);
    if !owned {
        return Ok(restored);
    }
    for snapshot in &mut restored[..2] {
        if let Some(old) = restoration::parse(&snapshot.path, snapshot.bytes.as_deref())? {
            let mut value = old.clone();
            if value.get("deploymentMode").and_then(Value::as_str) == Some("3p") {
                value["deploymentMode"] = json!("1p");
            }
            rewrite(snapshot, &old, &value, false)?;
        }
    }
    if let Some(old) = profile {
        let mut value = old.clone();
        for key in [
            "inferenceProvider",
            "inferenceGatewayBaseUrl",
            "inferenceGatewayAuthScheme",
            "inferenceGatewayApiKey",
            "inferenceModels",
        ] {
            remove(&mut value, &[key]);
        }
        rewrite(&mut restored[2], &old, &value, true)?;
    }
    if let Some(old) = meta {
        let mut value = old.clone();
        if let Some(entries) = value.get_mut("entries").and_then(Value::as_array_mut) {
            entries.retain(|v| v.get("id").and_then(Value::as_str) != Some(id));
        }
        if value.get("appliedId").and_then(Value::as_str) == Some(id) {
            remove(&mut value, &["appliedId"]);
        }
        rewrite(&mut restored[3], &old, &value, false)?;
    }
    Ok(restored)
}

fn cursor(ownership: &Ownership, before: &[Snapshot]) -> Result<Vec<Snapshot>, String> {
    use rusqlite::{params, OptionalExtension};
    // A stale legacy record can outlive an uninstalled Cursor. There is no
    // native database to recover or recreate in that case.
    if before.iter().all(|snapshot| snapshot.bytes.is_none()) {
        return Ok(before.to_vec());
    }
    let (directory, mut conn) = restoration::cursor_copy(before)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let storage_key = crate::model_clients::native::CURSOR_STORAGE;
    let raw: Option<String> = tx
        .query_row(
            "SELECT value FROM ItemTable WHERE key=?1",
            [storage_key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let api_key: Option<String> = tx
        .query_row(
            "SELECT value FROM ItemTable WHERE key='cursorAuth/openAIKey'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut storage: Value = raw
        .map(|s| serde_json::from_str(&s))
        .transpose()
        .map_err(|_| "Invalid Cursor model storage")?
        .unwrap_or(json!({}));
    let owned = ownership.connection(
        "cursor",
        storage.get("openAIBaseUrl"),
        api_key.as_ref().map(|s| Value::String(s.clone())).as_ref(),
    )?;
    if !owned {
        tx.rollback().map_err(|e| e.to_string())?;
        return Ok(before.to_vec());
    }
    {
        remove(&mut storage, &["openAIBaseUrl"]);
        if storage.get("useOpenAIKey") == Some(&json!(true)) {
            storage["useOpenAIKey"] = json!(false);
        }
        if let Some(aliases) = storage
            .pointer_mut("/aiSettings/userAddedModels")
            .and_then(Value::as_array_mut)
        {
            aliases.retain(|id| !ownership.model(Some(id)));
        }
        for feature in ["composer", "plan-execution"] {
            let selected = storage
                .get_mut("aiSettings")
                .and_then(|v| v.get_mut("modelConfig"))
                .and_then(|v| v.get_mut(feature));
            if let Some(selected) = selected {
                if ownership.model(selected.get("modelName")) {
                    remove(selected, &["modelName"]);
                    if let Some(rows) = selected
                        .get_mut("selectedModels")
                        .and_then(Value::as_array_mut)
                    {
                        rows.retain(|v| !ownership.model(v.get("modelId")));
                    }
                    if selected.get("maxMode") == Some(&json!(false)) {
                        remove(selected, &["maxMode"]);
                    }
                }
            }
        }
        tx.execute(
            "UPDATE ItemTable SET value=?2 WHERE key=?1",
            params![storage_key, storage.to_string()],
        )
        .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM ItemTable WHERE key='cursorAuth/openAIKey'", [])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    conn.close().map_err(|(_, e)| e.to_string())?;
    let bytes = fs::read(directory.path().join("state.vscdb")).map_err(|e| e.to_string())?;
    Ok(before
        .iter()
        .map(|s| {
            let mut s = s.clone();
            s.bytes = (s.path.file_name().and_then(|s| s.to_str()) == Some("state.vscdb"))
                .then(|| bytes.clone());
            s
        })
        .collect())
}
