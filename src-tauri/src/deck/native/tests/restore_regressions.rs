use super::*;

fn persist_active(client: &str) {
    let mut store = crate::deck::tests::fixture();
    store.active_bindings.insert(
        client.into(),
        HarnessBinding {
            endpoint_id: "entry".into(),
            model: if client == "claude-desktop" {
                "claude-sonnet-5"
            } else {
                "coding"
            }
            .into(),
            ..Default::default()
        },
    );
    crate::deck::write_store(&store).unwrap();
}

#[cfg(unix)]
#[test]
#[serial]
fn missing_snapshots_recover_client_connections_without_erasing_logins_or_preferences() {
    use std::os::unix::fs::PermissionsExt;
    let home = TestHome::new();
    let state = home.state();
    let executable = home.dir.path().join("native-probe");
    fs::write(&executable, "#!/bin/sh\nprintf '1.2.16\\n'\n").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let clients = [
        "claude",
        "codex",
        "grokbuild",
        "opencode",
        "hermes",
        "muse",
        "antigravity",
        "claude-desktop",
    ];
    for client in clients {
        let mut profile = home.projection(client);
        profile.executable = executable.to_string_lossy().into();
        let files = paths(client).unwrap();
        if matches!(client, "claude" | "opencode" | "muse" | "antigravity") {
            let value =
                json!({"theme":"dark", "auth":{"token":"native-login"},"env":{"USER_ENV":"keep"}});
            fs::create_dir_all(files[0].parent().unwrap()).unwrap();
            fs::write(&files[0], serde_json::to_vec(&value).unwrap()).unwrap();
        }
        if matches!(client, "codex" | "grokbuild") {
            fs::create_dir_all(files[0].parent().unwrap()).unwrap();
            fs::write(&files[0], "approval_policy = \"on-request\"\n").unwrap();
        }
        if client == "hermes" {
            fs::create_dir_all(files[0].parent().unwrap()).unwrap();
            fs::write(&files[0], "memory:\n  memory_enabled: false\ncustom_providers:\n  - name: personal\n    base_url: https://personal.test/v1\n").unwrap();
        }
        if client == "claude-desktop" {
            for path in &files[..2] {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(
                    path,
                    br#"{"deploymentMode":"1p","oauth":{"token":"native-login"}}"#,
                )
                .unwrap();
            }
        }
        let auth = crate::codex_config::get_codex_auth_path();
        fs::create_dir_all(auth.parent().unwrap()).unwrap();
        fs::write(
            &auth,
            br#"{"tokens":{"access_token":"fresh-official-login"}}"#,
        )
        .unwrap();
        apply(client, &profile, None, &state, || Ok(())).unwrap();
        persist_active(client);
        fs::remove_file(backup_path(client).unwrap()).unwrap();
        let recovered = restore(client, || Ok(())).unwrap();
        assert!(
            recovered,
            "{client} must report that the original snapshot was missing"
        );
        assert!(!backup_path(client).unwrap().exists());
        assert!(fs::read_to_string(&auth)
            .unwrap()
            .contains("fresh-official-login"));
        match client {
            "claude" | "opencode" | "muse" | "antigravity" => {
                let value: Value = read_json_file(&files[0]).unwrap();
                assert_eq!(value["theme"], "dark", "{client}");
                assert_eq!(value["auth"]["token"], "native-login", "{client}");
                assert_eq!(value["env"]["USER_ENV"], "keep", "{client}");
                assert!(value.get("model").is_none(), "{client}");
                assert!(value.pointer("/provider/modeldeck").is_none());
                assert!(value.pointer("/env/ANTHROPIC_AUTH_TOKEN").is_none());
                assert!(value.pointer("/endpoint_transport/base_url").is_none());
                assert!(value
                    .pointer("/customModelsConfig/customModels/coding")
                    .is_none());
            }
            "codex" | "grokbuild" => {
                let value: toml::Value = fs::read_to_string(&files[0]).unwrap().parse().unwrap();
                assert_eq!(value["approval_policy"].as_str(), Some("on-request"));
                assert!(value.get("model_provider").is_none());
                assert!(value.get("model").is_none());
                assert!(value.get("model_catalog_json").is_none());
            }
            "hermes" => {
                let value: Value = serde_yaml::from_slice(&fs::read(&files[0]).unwrap()).unwrap();
                assert_eq!(value["memory"]["memory_enabled"], false);
                assert_eq!(value["custom_providers"].as_array().unwrap().len(), 1);
                assert_eq!(value["custom_providers"][0]["name"], "personal");
                assert!(value.pointer("/model/provider").is_none());
                assert!(value.pointer("/model/base_url").is_none());
            }
            "claude-desktop" => {
                for path in &files[..2] {
                    let value: Value = read_json_file(path).unwrap();
                    assert_eq!(value["deploymentMode"], "1p");
                    assert_eq!(value["oauth"]["token"], "native-login");
                }
                assert!(!files[2].exists());
            }
            _ => unreachable!(),
        }
        assert!(!get_app_config_dir().join("bin").join(client).exists());
    }
    let archives: Vec<_> = fs::read_dir(get_app_config_dir().join("deck-recovery"))
        .unwrap()
        .collect();
    assert_eq!(
        archives.len(),
        clients.len(),
        "preserve the pre-recovery state even without original snapshots"
    );
}

#[test]
#[serial]
fn missing_snapshot_recovery_stops_on_changed_credentials_and_remains_retryable() {
    let home = TestHome::new();
    let state = home.state();
    let profile = home.projection("codex");
    apply("codex", &profile, None, &state, || Ok(())).unwrap();
    persist_active("codex");
    fs::remove_file(backup_path("codex").unwrap()).unwrap();
    let path = crate::codex_config::get_codex_config_path();
    let original = fs::read_to_string(&path).unwrap();
    let changed = original.replace("gateway-only", "external-token-never-print");
    assert_ne!(changed, original);
    fs::write(&path, &changed).unwrap();
    let error = restore("codex", || panic!("must not commit")).unwrap_err();
    assert!(error.contains("cannot safely recover"));
    assert!(!error.contains("external-token-never-print"));
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    assert!(!backup_path("codex").unwrap().exists());
    fs::write(&path, &original).unwrap();
    assert_eq!(
        restore("codex", || Err("store failed".into())).unwrap_err(),
        "store failed"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let backup = read_backup("codex", &backup_path("codex").unwrap())
        .unwrap()
        .unwrap();
    assert!(backup.original_missing);
    assert!(restore("codex", || Ok(())).unwrap());
    let value: toml::Value = fs::read_to_string(path).unwrap().parse().unwrap();
    assert!(value.get("model_provider").is_none());
}

#[test]
#[serial]
fn reapplying_an_active_connection_without_a_backup_does_not_back_up_the_reroute_as_original() {
    let home = TestHome::new();
    let state = home.state();
    let profile = home.projection("codex");
    apply("codex", &profile, None, &state, || Ok(())).unwrap();
    fs::remove_file(backup_path("codex").unwrap()).unwrap();
    apply("codex", &profile, Some(&profile), &state, || Ok(())).unwrap();
    assert!(restore("codex", || Ok(())).unwrap());
    let value: toml::Value = fs::read_to_string(crate::codex_config::get_codex_config_path())
        .unwrap()
        .parse()
        .unwrap();
    assert!(value.get("model_provider").is_none());
    assert!(value.get("model").is_none());
}

#[test]
#[serial]
fn stale_active_record_without_snapshot_does_not_overwrite_new_native_configuration() {
    let home = TestHome::new();
    let state = home.state();
    apply(
        "claude",
        &home.projection("claude"),
        None,
        &state,
        || Ok(()),
    )
    .unwrap();
    persist_active("claude");
    fs::remove_file(backup_path("claude").unwrap()).unwrap();
    let path = crate::config::get_claude_settings_path();
    let current =
        br#"{"model":"sonnet","theme":"dark","env":{"ANTHROPIC_API_KEY":"client-owned"}}"#;
    fs::write(&path, current).unwrap();
    assert!(restore("claude", || Ok(())).unwrap());
    assert_eq!(fs::read(path).unwrap(), current);
}

#[test]
#[serial]
fn replacement_apply_uses_the_active_record_when_the_previous_profile_cannot_be_projected() {
    let home = TestHome::new();
    let state = home.state();
    let profile = home.projection("codex");
    apply("codex", &profile, None, &state, || Ok(())).unwrap();
    persist_active("codex");
    fs::remove_file(backup_path("codex").unwrap()).unwrap();
    apply("codex", &profile, None, &state, || Ok(())).unwrap();
    assert!(restore("codex", || Ok(())).unwrap());
    let value: toml::Value = fs::read_to_string(crate::codex_config::get_codex_config_path())
        .unwrap()
        .parse()
        .unwrap();
    assert!(value.get("model_provider").is_none());
}

#[test]
#[serial]
fn cursor_cli_without_snapshot_removes_only_the_managed_launcher_and_keeps_native_login() {
    let home = TestHome::new();
    persist_active("cursor-agent");
    let launcher = paths("cursor-agent").unwrap()[0].clone();
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    fs::write(
        &launcher,
        "#!/bin/sh\n# Managed by ModelDeck: Cursor model catalog and BYOK only.\nexit 0\n",
    )
    .unwrap();
    let native = home.dir.path().join(".cursor/cli-config.json");
    fs::create_dir_all(native.parent().unwrap()).unwrap();
    let login = br#"{"auth":{"accessToken":"native-login"},"theme":"dark"}"#;
    fs::write(&native, login).unwrap();
    assert!(restore("cursor-agent", || Ok(())).unwrap());
    assert!(!launcher.exists());
    assert_eq!(fs::read(&native).unwrap(), login);
    // A user replacement at that same path has no ModelDeck marker and must
    // not be deleted merely because an old activation record still exists.
    fs::write(&launcher, "#!/bin/sh\n# My own launcher\nexit 0\n").unwrap();
    assert!(restore("cursor-agent", || Ok(())).unwrap());
    assert!(launcher.exists());
}

#[test]
#[serial]
fn cursor_without_snapshot_recovers_native_account_mode_without_reverting_auth_rows() {
    use rusqlite::{params, Connection, OptionalExtension};
    let home = TestHome::new();
    let mut profile = home.projection("opencode");
    profile.endpoint = "https://gateway.test/deck/entry/v1".into();
    let ownership = super::super::recovery::Ownership::from_profile(&profile);
    let files = paths("cursor").unwrap();
    fs::create_dir_all(files[0].parent().unwrap()).unwrap();
    let conn = Connection::open(&files[0]).unwrap();
    conn.execute(
        "CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value TEXT)",
        [],
    )
    .unwrap();
    let storage = json!({"openAIBaseUrl":profile.endpoint,"useOpenAIKey":true,"theme":"dark", "cursorCreds":{"accessToken":"fresh-login"},"aiSettings":{"userAddedModels":["coding","personal"],"modelConfig":{"composer":{"modelName":"coding","maxMode":false,"selectedModels":[{"modelId":"coding","parameters":[]}],"extra":"keep"}}}});
    conn.execute(
        "INSERT INTO ItemTable VALUES (?1,?2)",
        params![adapters::CURSOR_STORAGE, storage.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO ItemTable VALUES ('cursorAuth/openAIKey',?1)",
        [&profile.local_token],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO ItemTable VALUES ('cursorAuth/accessToken','fresh-login')",
        [],
    )
    .unwrap();
    drop(conn);
    let before = capture(&files).unwrap();
    let plan = super::super::recovery::plan("cursor", &ownership, &before).unwrap();
    restore_files(&plan).unwrap();
    let conn = Connection::open(&files[0]).unwrap();
    let raw: String = conn
        .query_row(
            "SELECT value FROM ItemTable WHERE key=?1",
            [adapters::CURSOR_STORAGE],
            |r| r.get(0),
        )
        .unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["useOpenAIKey"], false);
    assert!(value.get("openAIBaseUrl").is_none());
    assert_eq!(value["cursorCreds"]["accessToken"], "fresh-login");
    assert_eq!(value["theme"], "dark");
    assert_eq!(value["aiSettings"]["userAddedModels"], json!(["personal"]));
    assert_eq!(
        value["aiSettings"]["modelConfig"]["composer"]["extra"],
        "keep"
    );
    let key: Option<String> = conn
        .query_row(
            "SELECT value FROM ItemTable WHERE key='cursorAuth/openAIKey'",
            [],
            |r| r.get(0),
        )
        .optional()
        .unwrap();
    assert!(key.is_none());
    let login: String = conn
        .query_row(
            "SELECT value FROM ItemTable WHERE key='cursorAuth/accessToken'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(login, "fresh-login");
}

#[cfg(unix)]
#[test]
#[serial]
fn restore_json_clients_preserves_preferences_and_refreshed_auth_across_reapply() {
    use std::os::unix::fs::PermissionsExt;
    let home = TestHome::new();
    let state = home.state();
    let executable = home.dir.path().join("native-probe");
    fs::write(&executable, "#!/bin/sh\nprintf '1.2.16\\n'\n").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    for client in ["claude", "opencode", "antigravity", "muse"] {
        let path = paths(client).unwrap()[0].clone();
        let original = json!({
            "model":"official-model", "auth":{"token":"old-login"},
            "env":{"USER_ENV":"original"}, "preferences":{"theme":"light"},
            "mcp":{"native":{"command":"keep"}}
        });
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        let mut profile = home.projection(client);
        profile.executable = executable.to_string_lossy().into();
        apply(client, &profile, None, &state, || Ok(())).unwrap();
        let mut current: Value = read_json_file(&path).unwrap();
        current["auth"]["token"] = json!("refreshed-login");
        current["env"]["USER_ENV"] = json!("changed");
        current["preferences"]["theme"] = json!("dark");
        fs::write(&path, serde_json::to_vec(&current).unwrap()).unwrap();
        // Reapplying must not claim these client-owned changes in its backup.
        apply(client, &profile, Some(&profile), &state, || Ok(())).unwrap();
        let mut current: Value = read_json_file(&path).unwrap();
        current["addedAfterReapply"] = json!(true);
        fs::write(&path, serde_json::to_vec_pretty(&current).unwrap()).unwrap();
        restore(client, || Ok(())).unwrap();
        let mut expected = original;
        expected["auth"]["token"] = json!("refreshed-login");
        expected["env"]["USER_ENV"] = json!("changed");
        expected["preferences"]["theme"] = json!("dark");
        expected["addedAfterReapply"] = json!(true);
        assert_eq!(
            read_json_file::<Value>(&path).unwrap(),
            expected,
            "{client}"
        );
        assert!(!backup_path(client).unwrap().exists());
        assert!(!get_app_config_dir().join("bin").join(client).exists());
    }
}

#[test]
#[serial]
fn restore_toml_clients_reverts_models_and_keeps_new_settings_and_comments() {
    let home = TestHome::new();
    let state = home.state();
    for client in ["codex", "grokbuild"] {
        let path = paths(client).unwrap()[0].clone();
        let original = if client == "codex" {
            "model_provider = \"openai\"\nmodel = \"official-model\"\napproval_policy = \"on-request\"\n"
        } else {
            "approval_policy = \"on-request\"\n[models]\ndefault = \"official\"\n[model.official]\nmodel = \"original\"\nbase_url = \"https://original.test/v1\"\n"
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, original).unwrap();
        apply(client, &home.projection(client), None, &state, || Ok(())).unwrap();
        let mut current: toml_edit::DocumentMut =
            fs::read_to_string(&path).unwrap().parse().unwrap();
        current["approval_policy"] = toml_edit::value("never");
        current["ui"]["theme"] = toml_edit::value("dark");
        fs::write(&path, format!("# added after apply\n{current}")).unwrap();
        restore(client, || Ok(())).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let restored: toml::Value = text.parse().unwrap();
        let mut expected: toml::Value = original.parse().unwrap();
        expected["approval_policy"] = toml::Value::String("never".into());
        expected.as_table_mut().unwrap().insert(
            "ui".into(),
            toml::Value::try_from(json!({"theme":"dark"})).unwrap(),
        );
        assert_eq!(restored, expected, "{client}");
        assert!(text.contains("# added after apply"));
        if client == "codex" {
            assert!(!crate::codex_config::get_codex_model_catalog_path().exists());
        }
    }
}

#[test]
#[serial]
fn restore_hermes_preserves_new_provider_and_preferences() {
    let home = TestHome::new();
    let state = home.state();
    let path = crate::hermes_config::get_hermes_config_path();
    let original = json!({"model":{"default":"official","provider":"personal"},
        "custom_providers":[{"name":"personal","base_url":"https://personal.test/v1"}],
        "memory":{"memory_enabled":true}});
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, serde_yaml::to_string(&original).unwrap()).unwrap();
    apply(
        "hermes",
        &home.projection("hermes"),
        None,
        &state,
        || Ok(()),
    )
    .unwrap();
    let mut current: Value = serde_yaml::from_slice(&fs::read(&path).unwrap()).unwrap();
    let later = json!({"name":"later","base_url":"https://later.test/v1"});
    current["custom_providers"]
        .as_array_mut()
        .unwrap()
        .push(later.clone());
    current["memory"]["memory_enabled"] = json!(false);
    current["model"]["temperature"] = json!(0.6);
    fs::write(&path, serde_yaml::to_string(&current).unwrap()).unwrap();
    restore("hermes", || Ok(())).unwrap();
    let restored: Value = serde_yaml::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut expected = original;
    expected["custom_providers"]
        .as_array_mut()
        .unwrap()
        .push(later);
    expected["memory"]["memory_enabled"] = json!(false);
    expected["model"]["temperature"] = json!(0.6);
    assert_eq!(restored, expected);
}

#[test]
#[serial]
fn restore_claude_desktop_preserves_new_preferences_and_restores_deployment_mode() {
    let home = TestHome::new();
    let state = home.state();
    let paths = paths("claude-desktop").unwrap();
    for path in &paths[..2] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, br#"{"deploymentMode":"1p","theme":"light"}"#).unwrap();
    }
    apply(
        "claude-desktop",
        &home.projection("claude-desktop"),
        None,
        &state,
        || Ok(()),
    )
    .unwrap();
    for path in &paths[..2] {
        let mut current: Value = read_json_file(path).unwrap();
        current["theme"] = json!("dark");
        current["oauth"] = json!({"token":"refreshed"});
        fs::write(path, serde_json::to_vec(&current).unwrap()).unwrap();
    }
    // A new preference in the generated profile also survives its removal.
    let mut profile: Value = read_json_file(&paths[2]).unwrap();
    profile["cowork"] = json!({"enabled":true});
    fs::write(&paths[2], serde_json::to_vec(&profile).unwrap()).unwrap();
    restore("claude-desktop", || Ok(())).unwrap();
    for path in &paths[..2] {
        let value: Value = read_json_file(path).unwrap();
        assert_eq!(value["deploymentMode"], "1p");
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["oauth"]["token"], "refreshed");
    }
    assert_eq!(
        read_json_file::<Value>(&paths[2]).unwrap(),
        json!({"cowork":{"enabled":true}})
    );
    assert!(!paths[3].exists());
}

#[test]
#[serial]
fn restore_new_settings_file_keeps_later_edits_and_removes_only_managed_values() {
    let home = TestHome::new();
    let state = home.state();
    let path = crate::opencode_config::get_opencode_config_path();
    apply(
        "opencode",
        &home.projection("opencode"),
        None,
        &state,
        || Ok(()),
    )
    .unwrap();
    let mut current: Value = read_json_file(&path).unwrap();
    current["theme"] = json!("dark");
    current["provider"]["later"] = json!({"name":"client-owned"});
    fs::write(&path, serde_json::to_vec(&current).unwrap()).unwrap();
    restore("opencode", || Ok(())).unwrap();
    assert_eq!(
        read_json_file::<Value>(&path).unwrap(),
        json!({"theme":"dark","provider":{"later":{"name":"client-owned"}}})
    );
}

#[test]
#[serial]
fn restore_conflict_preflights_all_files_and_failed_commit_is_retryable() {
    let home = TestHome::new();
    let state = home.state();
    let profile = home.projection("codex");
    apply("codex", &profile, None, &state, || Ok(())).unwrap();
    let files = paths("codex").unwrap();
    let config = fs::read(&files[0]).unwrap();
    let mut catalog: Value = read_json_file(&files[1]).unwrap();
    catalog["models"][0]["context_window"] = json!(123);
    fs::write(&files[1], serde_json::to_vec(&catalog).unwrap()).unwrap();
    let before = capture(&files).unwrap();
    let error = restore("codex", || panic!("must not commit on a conflict")).unwrap_err();
    assert!(error.contains("changed after"));
    assert_eq!(fs::read(&files[0]).unwrap(), config);
    assert_eq!(
        fs::read(&files[1]).unwrap(),
        before[1].bytes.as_ref().unwrap().as_slice()
    );
    assert!(backup_path("codex").unwrap().exists());
    // Repair the conflicting value, then exercise failure after native writes.
    let backup = read_backup("codex", &backup_path("codex").unwrap())
        .unwrap()
        .unwrap();
    restore_files(&backup.applied).unwrap();
    let before = capture(&files).unwrap();
    assert_eq!(
        restore("codex", || Err("store failed".into())).unwrap_err(),
        "store failed"
    );
    for (current, old) in capture(&files).unwrap().iter().zip(&before) {
        assert_eq!(current.bytes, old.bytes);
        assert_eq!(current.mode, old.mode);
    }
    assert!(backup_path("codex").unwrap().exists());
    restore("codex", || Ok(())).unwrap();
    assert!(!backup_path("codex").unwrap().exists());
}

#[test]
#[serial]
fn cursor_restore_merges_model_changes_without_reverting_database_auth_or_sessions() {
    use rusqlite::{params, Connection, OptionalExtension};
    let _home = TestHome::new();
    let files = paths("cursor").unwrap();
    fs::create_dir_all(files[0].parent().unwrap()).unwrap();
    let conn = Connection::open(&files[0]).unwrap();
    conn.execute(
        "CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value TEXT)",
        [],
    )
    .unwrap();
    let original = json!({"useOpenAIKey":false,"cursorCreds":{"accessToken":"old"},
        "aiSettings":{"userAddedModels":["personal"]},"theme":"light"});
    conn.execute(
        "INSERT INTO ItemTable VALUES (?1,?2)",
        params![adapters::CURSOR_STORAGE, original.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO ItemTable VALUES ('cursorAuth/accessToken','old-login')",
        [],
    )
    .unwrap();
    drop(conn);
    let original_snapshot = capture(&files).unwrap();
    // Exercise the native adapter against a fixture without probing any live
    // Cursor process or touching the user's database.
    let mut store = crate::deck::tests::fixture();
    store.endpoints.get_mut("entry").unwrap().public_url = "https://gateway.test/deck/entry".into();
    let profile = project_profile(
        &store,
        "cursor",
        &HarnessBinding {
            endpoint_id: "entry".into(),
            model: "coding".into(),
            ..Default::default()
        },
        "http://127.0.0.1:15721",
    )
    .unwrap();
    adapters::apply_deck(ModelClient::Cursor, &profile, None, || Ok(())).unwrap();
    let backup = Backup {
        original: original_snapshot,
        applied: capture(&files).unwrap(),
        original_missing: false,
    };
    let conn = Connection::open(&files[0]).unwrap();
    conn.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    let raw: String = conn
        .query_row(
            "SELECT value FROM ItemTable WHERE key=?1",
            [adapters::CURSOR_STORAGE],
            |r| r.get(0),
        )
        .unwrap();
    let mut storage: Value = serde_json::from_str(&raw).unwrap();
    storage["cursorCreds"]["accessToken"] = json!("refreshed");
    storage["theme"] = json!("dark");
    storage["aiSettings"]["userAddedModels"]
        .as_array_mut()
        .unwrap()
        .push(json!("later"));
    conn.execute(
        "UPDATE ItemTable SET value=?2 WHERE key=?1",
        params![adapters::CURSOR_STORAGE, storage.to_string()],
    )
    .unwrap();
    conn.execute(
        "UPDATE ItemTable SET value='refreshed-login' WHERE key='cursorAuth/accessToken'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO ItemTable VALUES ('session/new','keep-session')",
        [],
    )
    .unwrap();
    let before = capture(&files).unwrap();
    assert!(
        before[1].bytes.is_some(),
        "fixture must exercise WAL snapshots"
    );
    let restored = super::super::restoration::cursor(&backup, &before).unwrap();
    drop(conn);
    restore_files(&restored).unwrap();
    let conn = Connection::open(&files[0]).unwrap();
    let raw: String = conn
        .query_row(
            "SELECT value FROM ItemTable WHERE key=?1",
            [adapters::CURSOR_STORAGE],
            |r| r.get(0),
        )
        .unwrap();
    let storage: Value = serde_json::from_str(&raw).unwrap();
    let mut expected = original;
    expected["cursorCreds"]["accessToken"] = json!("refreshed");
    expected["theme"] = json!("dark");
    expected["aiSettings"]["userAddedModels"] = json!(["personal", "later"]);
    assert_eq!(storage, expected);
    let read = |key: &str| -> Option<String> {
        conn.query_row("SELECT value FROM ItemTable WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .unwrap()
    };
    assert_eq!(
        read("cursorAuth/accessToken").as_deref(),
        Some("refreshed-login")
    );
    assert_eq!(read("session/new").as_deref(), Some("keep-session"));
    assert_eq!(read("cursorAuth/openAIKey"), None);
}
