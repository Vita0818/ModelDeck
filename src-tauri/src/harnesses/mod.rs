//! Installation management is separate from model connections. Only explicit
//! lifecycle actions write software; listing and update checks are read-only.
mod catalog;
mod process;
mod runtime;

use catalog::{lookup, CATALOG};
use runtime::{Installation, Plan};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Write,
    path::Path,
    sync::{LazyLock, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Install,
    Update,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    id: String,
    action: Action,
    status: &'static str,
    command: String,
    log: String,
    error: Option<String>,
    before_version: Option<String>,
    after_version: Option<String>,
    started_at: i64,
    finished_at: Option<i64>,
}

static JOBS: LazyLock<Mutex<BTreeMap<String, Job>>> = LazyLock::new(|| Mutex::new(BTreeMap::new()));

fn selected_paths() -> BTreeMap<String, String> {
    crate::deck::read_store()
        .map(|s| {
            s.bindings
                .into_iter()
                .chain(s.active_bindings)
                .map(|(id, binding)| (id, binding.executable))
                .collect()
        })
        .unwrap_or_default()
}

/// Shared with connection launchers so newly installed clients resolve through
/// the same PATH and version-manager search as the management page.
pub(crate) fn find_executable(id: &str) -> Option<std::path::PathBuf> {
    find_installation(id, None)
}

pub(crate) fn find_installation(id: &str, selected: Option<&str>) -> Option<std::path::PathBuf> {
    runtime::detect(lookup(id).ok()?, selected)
}

#[tauri::command]
pub async fn list_harnesses() -> Result<Vec<Installation>, String> {
    let selected = selected_paths();
    let tasks = CATALOG.iter().map(|h| {
        let selected = selected.get(h.id).cloned();
        tokio::task::spawn_blocking(move || runtime::inspect(h, selected.as_deref()))
    });
    futures::future::join_all(tasks)
        .await
        .into_iter()
        .map(|r| r.map_err(|e| format!("Cannot inspect harness: {e}")))
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    id: String,
    latest_version: Option<String>,
    error: Option<String>,
}

fn http_client() -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .https_only(true)
        .user_agent(concat!("ModelDeck/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30));
    if let Some(proxy) = crate::proxy::http_client::get_current_proxy_url() {
        builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|_| "Invalid download proxy")?);
    }
    builder
        .build()
        .map_err(|_| "Cannot initialize downloads".into())
}

async fn latest(h: &catalog::Harness, http: &reqwest::Client) -> Result<Option<String>, String> {
    let (url, field) = if let Some(package) = h.npm {
        (
            format!(
                "https://registry.npmjs.org/{}/latest",
                package.replace('/', "%2F")
            ),
            "version",
        )
    } else if h.id == "hermes" {
        (
            "https://api.github.com/repos/NousResearch/hermes-agent/releases/latest".into(),
            "tag_name",
        )
    } else {
        return Ok(None);
    };
    let response = http
        .get(url)
        .send()
        .await
        .map_err(|_| "Cannot reach the release source")?
        .error_for_status()
        .map_err(|e| {
            format!(
                "Release source returned {}",
                e.status().map(|s| s.as_u16()).unwrap_or(0)
            )
        })?;
    let data: serde_json::Value = response
        .json()
        .await
        .map_err(|_| "Invalid release metadata")?;
    data[field]
        .as_str()
        .and_then(runtime::version)
        .map(Some)
        .ok_or_else(|| "No version in release metadata".into())
}

#[tauri::command]
pub async fn check_harness_updates() -> Result<Vec<UpdateCheck>, String> {
    let http = http_client()?;
    Ok(futures::future::join_all(CATALOG.iter().map(|h| async {
        let result = latest(h, &http).await;
        UpdateCheck {
            id: h.id.into(),
            latest_version: result.as_ref().ok().cloned().flatten(),
            error: result.err(),
        }
    }))
    .await)
}

#[tauri::command]
pub async fn get_harness_jobs() -> Result<Vec<Job>, String> {
    Ok(JOBS
        .lock()
        .map_err(|_| "Cannot read installation jobs")?
        .values()
        .cloned()
        .collect())
}

fn update_job(id: &str, update: impl FnOnce(&mut Job)) {
    if let Ok(mut jobs) = JOBS.lock() {
        if let Some(job) = jobs.get_mut(id) {
            update(job);
        }
    }
}

async fn execute(id: &'static str, plan: Plan) -> Result<(), String> {
    let mut script_file = None;
    let mut command = match plan {
        Plan::Command { program, args, .. } => process::command(&program, &args),
        Plan::Script { url, args } => {
            update_job(id, |job| job.log = format!("Downloading {url}\n"));
            let mut response = http_client()?
                .get(url)
                .send()
                .await
                .map_err(|_| "Installer download failed")?
                .error_for_status()
                .map_err(|e| {
                    format!(
                        "Installer download failed: {}",
                        e.status().map(|s| s.as_u16()).unwrap_or(0)
                    )
                })?;
            let mut script = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
            let mut size = 0;
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| "Installer download interrupted")?
            {
                size += chunk.len();
                if size > 2 * 1024 * 1024 {
                    return Err("Installer script exceeds 2 MiB".into());
                }
                script.write_all(&chunk).map_err(|e| e.to_string())?;
            }
            if size == 0 {
                return Err("Installer script is empty".into());
            }
            script.flush().map_err(|e| e.to_string())?;
            let mut script_args = vec![script.path().as_os_str().to_owned()];
            script_args.extend(args.iter().map(std::ffi::OsString::from));
            let command = process::command(Path::new("/bin/bash"), &script_args);
            script_file = Some(script);
            command
        }
    };
    if let Some(proxy) = crate::proxy::http_client::get_current_proxy_url() {
        command
            .env("HTTPS_PROXY", &proxy)
            .env("HTTP_PROXY", &proxy)
            .env("ALL_PROXY", &proxy);
    }
    command.env("CI", "1").env("GIT_TERMINAL_PROMPT", "0");
    tokio::task::spawn_blocking(move || {
        let _script = script_file; // Keep the downloaded file alive until exit.
        process::run(command, Duration::from_secs(15 * 60), |log| {
            update_job(id, |job| job.log = log);
        })
        .map(|_| ())
        .map_err(|error| {
            error
                .lines()
                .next()
                .unwrap_or("Installation failed")
                .to_string()
        })
    })
    .await
    .map_err(|e| format!("Installation worker failed: {e}"))?
}

#[tauri::command]
pub async fn start_harness_action(id: String, action: Action) -> Result<Job, String> {
    let h = lookup(&id)?;
    let selected = selected_paths().remove(&id).filter(|s| !s.is_empty());
    let selected_for_probe = selected.clone();
    let (before, plan) = tokio::task::spawn_blocking(move || {
        let path = runtime::detect(h, selected_for_probe.as_deref());
        if selected_for_probe.is_some() && path.is_none() { return Err("The configured executable is missing; fix its path in the connection settings first".to_string()); }
        if (action == Action::Install) == path.is_some() { return Err("Installation state changed; refresh the harness list".to_string()); }
        let before = path.as_deref().and_then(|p| runtime::probe(h, p).ok());
        Ok((before, runtime::plan(h, path.as_deref())?))
    }).await.map_err(|e| e.to_string())??;
    let job = Job {
        id: id.clone(),
        action,
        status: "running",
        command: plan.display(),
        log: String::new(),
        error: None,
        before_version: before,
        after_version: None,
        started_at: chrono::Utc::now().timestamp_millis(),
        finished_at: None,
    };
    {
        let mut jobs = JOBS.lock().map_err(|_| "Cannot start installation")?;
        // Package managers share locks and prefixes. Serialize lifecycle writes
        // across pages and windows, not just within a single React component.
        if jobs.values().any(|j| j.status == "running") {
            return Err("Another harness installation is running".into());
        }
        jobs.insert(id.clone(), job.clone());
    }
    tauri::async_runtime::spawn(async move {
        let result = execute(h.id, plan).await;
        let installed =
            tokio::task::spawn_blocking(move || runtime::inspect(h, selected.as_deref())).await;
        update_job(h.id, |job| {
            job.finished_at = Some(chrono::Utc::now().timestamp_millis());
            job.after_version = installed.ok().and_then(|i| i.version);
            match result {
                Err(error) => {
                    job.status = "failed";
                    job.error = Some(error);
                }
                Ok(()) if job.after_version.is_none() => {
                    job.status = "failed";
                    job.error = Some("The command completed but the harness could not be verified. Refresh the list and check the log and executable path.".into());
                }
                Ok(())
                    if job.action == Action::Update && job.before_version == job.after_version =>
                {
                    job.status = "unchanged";
                }
                Ok(()) => {
                    job.status = "succeeded";
                }
            }
        });
    });
    Ok(job)
}

#[cfg(test)]
mod tests;
