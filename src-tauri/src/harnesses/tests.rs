use super::*;

#[test]
fn catalog_covers_exactly_the_supported_clients() {
    let ids: std::collections::BTreeSet<_> = CATALOG.iter().map(|h| h.id).collect();
    assert_eq!(ids.len(), CATALOG.len());
    assert_eq!(ids, crate::deck::CLIENTS.into_iter().collect());
    for h in CATALOG {
        assert!(h.website.starts_with("https://"));
        assert!(h.app.is_some() || h.installer.is_some() || h.npm.is_some());
        if let Some(url) = h.installer {
            assert!(url.starts_with("https://"));
        }
    }
    for id in [
        "",
        "gemini",
        "dsh",
        "openclaw",
        "copilot",
        "copilot-desktop",
        "codex; touch /tmp/injected",
        "../claude",
    ] {
        assert!(lookup(id).is_err());
    }
}

#[test]
fn recognizes_native_version_formats_without_treating_errors_as_versions() {
    assert_eq!(
        runtime::version("codex-cli 0.123.4\n").as_deref(),
        Some("0.123.4")
    );
    assert_eq!(
        runtime::version("0.1.0-R708.1").as_deref(),
        Some("0.1.0-R708.1")
    );
    assert_eq!(
        runtime::version("cursor 2026.06.12-19-59-36-f6aba9a").as_deref(),
        Some("2026.06.12-19-59-36-f6aba9a")
    );
    assert!(runtime::version("command not found (127)").is_none());
}

#[test]
fn desktop_actions_use_the_official_download_flow() {
    for h in CATALOG.iter().filter(|h| h.app.is_some()) {
        assert!(matches!(runtime::plan(h, None), Err(ref reason) if reason == "desktopDownload"));
    }
}

#[test]
fn a_missing_selected_executable_does_not_manage_a_different_installation() {
    let h = lookup("claude").unwrap();
    let missing = tempfile::tempdir().unwrap().path().join("missing-claude");
    let status = runtime::inspect(h, missing.to_str());
    assert!(!status.installed);
    assert!(!status.can_install);
    assert!(!status.can_update);
    assert_eq!(status.issue.as_deref(), Some("selectedMissing"));
}

#[cfg(unix)]
fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
#[test]
fn npm_ownership_is_anchored_to_the_actual_package_and_prefix() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("lib/node_modules/@openai/codex");
    std::fs::create_dir_all(package.join("bin")).unwrap();
    std::fs::create_dir_all(root.path().join("bin")).unwrap();
    std::fs::write(package.join("package.json"), r#"{"name":"@openai/codex"}"#).unwrap();
    script(&package.join("bin/codex.js"), "echo 'codex-cli 1.2.3'");
    let bin = root.path().join("bin/codex");
    symlink(package.join("bin/codex.js"), &bin).unwrap();
    assert_eq!(
        runtime::npm_prefix(&bin, "@openai/codex"),
        Some(root.path().canonicalize().unwrap())
    );
    assert!(runtime::npm_prefix(&bin, "@github/copilot").is_none());
}

#[cfg(unix)]
#[test]
fn unknown_custom_installs_are_not_replaced_with_a_second_global_install() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("codex");
    script(&bin, "echo 'codex-cli 1.2.3'");
    let status = runtime::inspect(lookup("codex").unwrap(), bin.to_str());
    assert!(status.installed);
    assert_eq!(status.version.as_deref(), Some("1.2.3"));
    assert!(!status.can_update);
    assert_eq!(status.issue.as_deref(), Some("customInstall"));
}

#[cfg(unix)]
#[test]
fn local_cursor_is_never_upgraded_to_the_cloud_distribution() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("cursor-agent-local");
    script(&bin, "echo '2026.06.12-local'");
    assert!(
        matches!(runtime::plan(lookup("cursor-agent").unwrap(), Some(&bin)), Err(ref reason) if reason == "cursorLocal")
    );
    let nested = root
        .path()
        .join("runtime/cursor-agent-local/versions/1.0.0/cursor-agent");
    std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
    script(&nested, "echo '1.0.0'");
    assert!(
        matches!(runtime::plan(lookup("cursor-agent").unwrap(), Some(&nested)), Err(ref reason) if reason == "cursorLocal")
    );
}

#[cfg(unix)]
#[test]
fn processes_drain_large_output_and_report_failure_and_timeout() {
    let sh = Path::new("/bin/sh");
    let output = process::run(process::command(sh, &["-c".into(),
        "i=0; while [ $i -lt 8000 ]; do printf '01234567890123456789\\n'; i=$((i + 1)); done; echo output-finished; echo stderr-finished >&2".into()]),
        Duration::from_secs(5), |_| {}).unwrap();
    assert!(output.len() <= process::LOG_LIMIT);
    assert!(output.contains("output-finished"));
    assert!(output.contains("stderr-finished"));
    let error = process::run(
        process::command(
            sh,
            &["-c".into(), "echo permission-denied >&2; exit 17".into()],
        ),
        Duration::from_secs(2),
        |_| {},
    )
    .unwrap_err();
    assert!(error.contains("17"));
    assert!(error.contains("permission-denied"));
    let start = std::time::Instant::now();
    let error = process::run(
        process::command(sh, &["-c".into(), "sleep 30 & wait".into()]),
        Duration::from_millis(100),
        |_| {},
    )
    .unwrap_err();
    assert!(error.contains("timed out"));
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn rejects_unknown_ids_before_starting_a_job() {
    for id in [
        "not-a-harness",
        "dsh",
        "openclaw",
        "copilot",
        "copilot-desktop",
    ] {
        for action in [Action::Install, Action::Update] {
            assert!(
                start_harness_action(id.into(), action).await.is_err(),
                "{id}"
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_desktop_cli_symlink_resolves_to_its_application_bundle() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("Cursor.app");
    let bin = app.join("Contents/Resources/app/bin/cursor");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(app.join("Contents/Info.plist"), "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>CFBundleShortVersionString</key><string>3.9.16</string></dict></plist>").unwrap();
    script(&bin, "echo should-not-launch-the-gui; exit 1");
    let cli = root.path().join("cursor");
    symlink(&bin, &cli).unwrap();
    let status = runtime::inspect(lookup("cursor").unwrap(), cli.to_str());
    assert!(status.installed);
    assert_eq!(
        status.path,
        Some(app.canonicalize().unwrap().to_string_lossy().into_owned())
    );
    assert_eq!(status.version.as_deref(), Some("3.9.16"));
}

#[tokio::test]
#[ignore = "Read-only probe of installed harnesses; never runs installers"]
async fn installed_harness_inventory() {
    let inventory = list_harnesses().await.unwrap();
    assert_eq!(inventory.len(), CATALOG.len());
    if let Ok(path) = std::env::var("MODELDECK_HARNESS_INVENTORY_OUTPUT") {
        std::fs::write(path, serde_json::to_vec_pretty(&inventory).unwrap()).unwrap();
    }
    for entry in inventory {
        println!(
            "{}: installed={}, version={:?}, update={}, method={}, issue={:?}",
            entry.id, entry.installed, entry.version, entry.can_update, entry.method, entry.issue
        );
    }
}
