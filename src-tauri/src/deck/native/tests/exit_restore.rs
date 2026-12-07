use super::*;
use crate::model_clients::ClientStore;

fn binding() -> HarnessBinding {
    HarnessBinding {
        endpoint_id: "entry".into(),
        model: "coding".into(),
        ..Default::default()
    }
}

fn active_store(clients: &[&str]) -> DeckStore {
    let mut store = crate::deck::tests::fixture();
    for client in clients {
        store.active_bindings.insert((*client).into(), binding());
        store.bindings.insert((*client).into(), binding());
    }
    crate::deck::write_store(&store).unwrap();
    store
}

async fn start_gateway(state: &AppState) -> String {
    let mut config = state.db.get_global_proxy_config().await.unwrap();
    config.listen_address = "127.0.0.1".into();
    config.listen_port = 0;
    state.db.update_global_proxy_config(config).await.unwrap();
    let info = state.proxy_service.start().await.unwrap();
    format!("http://127.0.0.1:{}/health", info.port)
}

#[tokio::test]
#[serial]
async fn graceful_exit_restores_all_clients_before_stopping_the_gateway() {
    let home = TestHome::new();
    let state = home.state();
    let clients = ["claude", "codex", "opencode"];
    let codex_config = crate::codex_config::get_codex_config_path();
    fs::create_dir_all(codex_config.parent().unwrap()).unwrap();
    fs::write(
        &codex_config,
        "model_provider = \"openai\"\nmodel = \"official-model\"\n",
    )
    .unwrap();
    let auth = crate::codex_config::get_codex_auth_path();
    fs::write(&auth, br#"{"tokens":{"access_token":"official-login"}}"#).unwrap();
    for client in clients {
        apply(client, &home.projection(client), None, &state, || Ok(())).unwrap();
    }
    let store = active_store(&clients);
    let settings = crate::config::get_claude_settings_path();
    let mut current: Value = read_json_file(&settings).unwrap();
    current["theme"] = json!("dark");
    fs::write(&settings, serde_json::to_vec(&current).unwrap()).unwrap();
    fs::write(
        &auth,
        br#"{"tokens":{"access_token":"refreshed-official-login"}}"#,
    )
    .unwrap();
    let health = start_gateway(&state).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    assert!(http
        .get(&health)
        .send()
        .await
        .unwrap()
        .status()
        .is_success());
    crate::restore_before_gateway_shutdown(&state)
        .await
        .unwrap();
    assert!(!state.proxy_service.is_running().await);
    assert!(http.get(&health).send().await.is_err());
    let restored = crate::deck::read_store().unwrap();
    assert!(restored.active_bindings.is_empty());
    assert_eq!(restored.bindings, store.bindings);
    assert_eq!(restored.providers, store.providers);
    assert_eq!(restored.models, store.models);
    assert_eq!(restored.endpoints, store.endpoints);
    assert_eq!(restored.revision, store.revision + 1);
    assert_eq!(
        fs::read_to_string(&codex_config).unwrap(),
        "model_provider = \"openai\"\nmodel = \"official-model\"\n"
    );
    assert!(fs::read_to_string(&auth)
        .unwrap()
        .contains("refreshed-official-login"));
    assert_eq!(
        read_json_file::<Value>(&settings).unwrap(),
        json!({"theme":"dark"})
    );
    for client in clients {
        assert!(!backup_path(client).unwrap().exists());
    }
    assert!(!crate::deck::needs_gateway());
}

#[tokio::test]
#[serial]
async fn restore_conflict_cancels_exit_keeps_every_client_unchanged_and_gateway_usable() {
    let home = TestHome::new();
    let state = home.state();
    let clients = ["claude", "codex", "opencode"];
    for client in clients {
        apply(client, &home.projection(client), None, &state, || Ok(())).unwrap();
    }
    active_store(&clients);
    let path = crate::opencode_config::get_opencode_config_path();
    let mut value: Value = read_json_file(&path).unwrap();
    value["model"] = json!("external/change");
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    let mut tracked: Vec<_> = clients
        .iter()
        .flat_map(|client| paths(client).unwrap())
        .collect();
    tracked.push(config_path());
    let before = capture(&tracked).unwrap();
    let health = start_gateway(&state).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let error = crate::restore_before_gateway_shutdown(&state)
        .await
        .unwrap_err();
    assert!(error.contains("opencode"));
    assert!(error.contains("changed after"));
    assert!(state.proxy_service.is_running().await);
    assert!(http
        .get(&health)
        .send()
        .await
        .unwrap()
        .status()
        .is_success());
    let catalog = http
        .get(format!(
            "{}/deck-clients/codex/v1/models",
            health.trim_end_matches("/health")
        ))
        .bearer_auth("gateway-only")
        .send()
        .await
        .unwrap();
    assert!(catalog.status().is_success());
    let catalog: Value = catalog.json().await.unwrap();
    assert!(catalog["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|model| model["id"] == "coding"));
    for (actual, expected) in capture(&tracked).unwrap().iter().zip(&before) {
        assert_eq!(actual.bytes, expected.bytes);
        assert_eq!(actual.mode, expected.mode);
    }
    for client in clients {
        assert!(backup_path(client).unwrap().exists());
    }
    assert_eq!(crate::deck::read_store().unwrap().active_bindings.len(), 3);
    state.proxy_service.stop_for_exit().await.unwrap();
}

#[test]
#[serial]
fn exit_recovers_missing_backups_and_clears_only_activation_records() {
    let home = TestHome::new();
    let state = home.state();
    let clients = ["codex", "opencode"];
    for client in clients {
        apply(client, &home.projection(client), None, &state, || Ok(())).unwrap();
        fs::remove_file(backup_path(client).unwrap()).unwrap();
    }
    let store = active_store(&clients);
    crate::deck::restore_active_for_exit().unwrap();
    let restored = crate::deck::read_store().unwrap();
    assert!(restored.active_bindings.is_empty());
    assert_eq!(restored.bindings, store.bindings);
    let config: toml::Value = fs::read_to_string(crate::codex_config::get_codex_config_path())
        .unwrap()
        .parse()
        .unwrap();
    assert!(config.get("model_provider").is_none());
    assert!(config.get("model").is_none());
    assert_eq!(
        fs::read_dir(get_app_config_dir().join("deck-recovery"))
            .unwrap()
            .count(),
        2
    );
}

#[test]
#[serial]
fn a_running_cursor_prevents_any_partial_restoration() {
    let home = TestHome::new();
    let state = home.state();
    apply("codex", &home.projection("codex"), None, &state, || Ok(())).unwrap();
    let store = active_store(&["codex"]);
    let mut legacy = ClientStore::default();
    legacy
        .active
        .insert(ModelClient::Cursor, home.projection("opencode"));
    let paths = paths("codex").unwrap();
    let before = capture(&paths).unwrap();
    let error =
        restore_all_for_exit_with_guard(
            Some(store),
            legacy,
            || Err("Quit Cursor IDE first".into()),
        )
        .unwrap_err();
    assert!(error.contains("Quit Cursor"));
    for (actual, expected) in capture(&paths).unwrap().iter().zip(before) {
        assert_eq!(actual.bytes, expected.bytes);
    }
    assert!(crate::deck::read_store()
        .unwrap()
        .active_bindings
        .contains_key("codex"));
}

#[cfg(unix)]
#[test]
#[serial]
fn exit_restores_legacy_clients_without_a_new_resource_store() {
    use std::os::unix::fs::PermissionsExt;
    let home = TestHome::new();
    let state = home.state();
    let mut profile = home.projection("muse");
    profile.executable = home.dir.path().join("native-muse").to_string_lossy().into();
    fs::write(&profile.executable, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&profile.executable, fs::Permissions::from_mode(0o700)).unwrap();
    apply("muse", &profile, None, &state, || Ok(())).unwrap();
    fs::remove_file(backup_path("muse").unwrap()).unwrap();
    let path = paths("muse").unwrap()[0].clone();
    let mut current: Value = read_json_file(&path).unwrap();
    current["endpoint_transport"]["base_url"] = json!("http://127.0.0.1:15721/model-clients/muse");
    current["auth"] = json!({"token":"existing-login"});
    fs::write(&path, serde_json::to_vec(&current).unwrap()).unwrap();
    let mut legacy = ClientStore::default();
    legacy.active.insert(ModelClient::Muse, profile.clone());
    legacy.profiles.insert(ModelClient::Muse, profile);
    atomic_write_private(
        &crate::model_clients::config_path(),
        &serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    assert!(!config_path().exists());
    crate::deck::restore_active_for_exit().unwrap();
    assert!(!config_path().exists());
    let restored = crate::model_clients::read_store().unwrap();
    assert!(restored.active.is_empty());
    assert_eq!(restored.profiles, legacy.profiles);
    let value: Value = read_json_file(&path).unwrap();
    assert!(value.get("endpoint_transport").is_none());
    assert!(value.get("model").is_none());
    assert_eq!(value["auth"]["token"], "existing-login");
    assert!(fs::read_to_string(get_app_config_dir().join("bin/muse"))
        .unwrap()
        .contains("no gateway required"));
}

#[cfg(unix)]
#[test]
#[serial]
fn exit_does_not_restore_a_pre_deck_snapshot_back_to_another_modeldeck_gateway_route() {
    use std::os::unix::fs::PermissionsExt;
    let home = TestHome::new();
    let state = home.state();
    let mut profile = home.projection("muse");
    profile.executable = home.dir.path().join("native-muse").to_string_lossy().into();
    fs::write(&profile.executable, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&profile.executable, fs::Permissions::from_mode(0o700)).unwrap();
    let files = paths("muse").unwrap();
    fs::create_dir_all(files[0].parent().unwrap()).unwrap();
    fs::write(&files[0], serde_json::to_vec(&json!({"model":"coding", "auth":{"token":"native-login"},
        "endpoint_transport":{"base_url":"http://127.0.0.1:15721/model-clients/muse","auth":"bearer"}})).unwrap()).unwrap();
    fs::create_dir_all(files[1].parent().unwrap()).unwrap();
    fs::write(
        &files[1],
        "#!/bin/sh\n# Managed by CC Switch: model connection only.\nexit 0\n",
    )
    .unwrap();
    apply("muse", &profile, None, &state, || Ok(())).unwrap();
    let mut store = active_store(&["muse"]);
    store.active_bindings.get_mut("muse").unwrap().executable = profile.executable.clone();
    store.bindings.get_mut("muse").unwrap().executable = profile.executable.clone();
    crate::deck::write_store(&store).unwrap();
    let mut legacy = ClientStore::default();
    legacy.active.insert(ModelClient::Muse, profile.clone());
    legacy.profiles.insert(ModelClient::Muse, profile);
    atomic_write_private(
        &crate::model_clients::config_path(),
        &serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    crate::deck::restore_active_for_exit().unwrap();
    assert!(crate::deck::read_store()
        .unwrap()
        .active_bindings
        .is_empty());
    assert!(crate::model_clients::read_store()
        .unwrap()
        .active
        .is_empty());
    let value: Value = read_json_file(&files[0]).unwrap();
    assert_eq!(value, json!({"auth":{"token":"native-login"}}));
    assert!(fs::read_to_string(&files[1])
        .unwrap()
        .contains("no gateway required"));
    assert!(get_app_config_dir().join("deck-recovery").exists());
}

#[test]
#[serial]
fn stale_legacy_cursor_record_without_native_files_is_cleared_without_recreating_database() {
    let home = TestHome::new();
    let mut legacy = ClientStore::default();
    legacy
        .active
        .insert(ModelClient::Cursor, home.projection("opencode"));
    atomic_write_private(
        &crate::model_clients::config_path(),
        &serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    restore_all_for_exit_with_guard(None, legacy, || Ok(())).unwrap();
    assert!(crate::model_clients::read_store()
        .unwrap()
        .active
        .is_empty());
    assert!(paths("cursor").unwrap().iter().all(|p| !p.exists()));
}

#[test]
#[serial]
fn late_file_change_aborts_the_batch_before_writing_other_files() {
    let home = TestHome::new();
    let files = [
        home.dir.path().join("first"),
        home.dir.path().join("second"),
    ];
    for path in &files {
        fs::write(path, "applied").unwrap();
    }
    let before = capture(&files).unwrap();
    let mut restored = before.clone();
    for snapshot in &mut restored {
        snapshot.bytes = Some(b"original".to_vec());
    }
    fs::write(&files[1], "external change").unwrap();
    assert!(apply_restoration(&before, &restored, || Ok(()))
        .unwrap_err()
        .contains("changed while preparing"));
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), "applied");
    assert_eq!(fs::read_to_string(&files[1]).unwrap(), "external change");
}

#[test]
#[serial]
fn batch_rollback_restores_native_files_and_activation_files_together() {
    let home = TestHome::new();
    let files = [home.dir.path().join("native.json"), config_path()];
    for path in &files {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "before").unwrap();
    }
    let before = capture(&files).unwrap();
    let mut restored = before.clone();
    for snapshot in &mut restored {
        snapshot.bytes = Some(b"after".to_vec());
    }
    assert_eq!(
        apply_restoration(&before, &restored, || Err("commit failed".into())).unwrap_err(),
        "commit failed"
    );
    for path in files {
        assert_eq!(fs::read_to_string(path).unwrap(), "before");
    }
}

#[cfg(unix)]
#[tokio::test]
#[serial]
async fn supplied_launch_command_runs_the_original_client_after_gateway_exit() {
    use std::os::unix::fs::PermissionsExt;
    let home = TestHome::new();
    let state = home.state();
    let native = home.dir.path().join("original clients'").join("muse");
    fs::create_dir_all(native.parent().unwrap()).unwrap();
    fs::write(
        &native,
        "#!/bin/sh\nprintf 'native-client\\n'\nprintf '%s\\n' \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(&native, fs::Permissions::from_mode(0o700)).unwrap();
    let mut profile = home.projection("muse");
    profile.executable = native.to_string_lossy().into();
    apply("muse", &profile, None, &state, || Ok(())).unwrap();
    let mut store = active_store(&["muse"]);
    store.active_bindings.get_mut("muse").unwrap().executable = profile.executable.clone();
    store.bindings.get_mut("muse").unwrap().executable = profile.executable.clone();
    crate::deck::write_store(&store).unwrap();
    let launcher = get_app_config_dir().join("bin/muse");
    start_gateway(&state).await;
    crate::restore_before_gateway_shutdown(&state)
        .await
        .unwrap();
    assert!(!state.proxy_service.is_running().await);
    let output = std::process::Command::new(&launcher)
        .args(["exec", "prompt with ' quotes and $ signs"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "native-client\nexec\nprompt with ' quotes and $ signs\n"
    );
    let script = fs::read_to_string(&launcher).unwrap();
    assert!(!script.contains("BASE_URL"));
    assert!(!script.contains(&profile.local_token));
    assert!(!script.contains("--reasoning-effort"));
    assert!(crate::deck::read_store()
        .unwrap()
        .active_bindings
        .is_empty());
    // A second activation restores the native-only launcher again.
    apply("muse", &profile, None, &state, || Ok(())).unwrap();
    restore("muse", || Ok(())).unwrap();
    assert_eq!(fs::read_to_string(launcher).unwrap(), script);
}
