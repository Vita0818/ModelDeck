use super::{catalog::Harness, process};
use serde::Serialize;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub id: String,
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub website: String,
    pub kind: &'static str,
    pub method: &'static str,
    pub can_install: bool,
    pub can_update: bool,
    pub command: Option<String>,
    pub issue: Option<String>,
    pub version_error: Option<String>,
}

#[derive(Debug)]
pub enum Plan {
    Command {
        program: PathBuf,
        args: Vec<OsString>,
        method: &'static str,
    },
    Script {
        url: &'static str,
        args: &'static [&'static str],
    },
}

impl Plan {
    pub fn method(&self) -> &'static str {
        match self {
            Self::Command { method, .. } => method,
            Self::Script { .. } => "official",
        }
    }
    pub fn display(&self) -> String {
        fn quote(value: &str) -> String {
            format!("'{}'", value.replace('\'', "'\"'\"'"))
        }
        match self {
            Self::Script { url, args } => format!("{url} → bash {}", args.join(" "))
                .trim()
                .to_string(),
            Self::Command { program, args, .. } => std::iter::once(program.as_os_str())
                .chain(args.iter().map(|s| s.as_os_str()))
                .map(|s| quote(&s.to_string_lossy()))
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

fn native_path(path: &Path) -> bool {
    let managed = crate::config::get_app_config_dir().join("bin");
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    process::executable(path) && !canonical.starts_with(managed.canonicalize().unwrap_or(managed))
}

fn app_bundle(path: &Path) -> Option<PathBuf> {
    let real = path.canonicalize().ok()?;
    real.ancestors()
        .find(|p| {
            p.extension().is_some_and(|s| s == "app") && p.join("Contents/Info.plist").is_file()
        })
        .map(Path::to_path_buf)
}

pub fn detect(h: &Harness, selected: Option<&str>) -> Option<PathBuf> {
    if let Some(selected) = selected.filter(|s| !s.is_empty()) {
        // An explicit binding wins. Do not silently manage another installation
        // if the configured executable is missing or not executable.
        let path = PathBuf::from(selected);
        if h.app.is_some() {
            return app_bundle(&path);
        }
        return native_path(&path).then_some(path);
    }
    let home = crate::config::get_home_dir();
    if let Some(app) = h.app {
        for root in [PathBuf::from("/Applications"), home.join("Applications")] {
            let path = root.join(format!("{app}.app"));
            if path.join("Contents/Info.plist").is_file() {
                return Some(path);
            }
        }
        // Do not execute an Electron app with --version (it can open a window).
        return h
            .binaries
            .iter()
            .filter_map(|name| process::find_program(name))
            .filter(|p| native_path(p))
            .find_map(|p| app_bundle(&p));
    }
    if h.id == "muse" {
        // The muse entrypoint can auto-update even on --version. Probe the
        // versioned native binary, as the connection adapter does.
        if let Ok(version) = std::fs::read_to_string(home.join(".local/bin/.muse-version")) {
            let version = version.trim();
            if !version.is_empty()
                && version
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
            {
                let path = home.join(format!(".local/bin/muse-bin-{version}"));
                if native_path(&path) {
                    return Some(path);
                }
            }
        }
    }
    let dirs = process::search_dirs();
    for name in h.binaries {
        for dir in &dirs {
            if let Some(path) =
                process::find_in(name, std::slice::from_ref(dir)).filter(|p| native_path(p))
            {
                // "agent" is a generic name; only accept Cursor's installation.
                if *name == "agent"
                    && !path
                        .canonicalize()
                        .unwrap_or(path.clone())
                        .to_string_lossy()
                        .contains("cursor")
                {
                    continue;
                }
                return Some(path);
            }
        }
    }
    None
}

pub fn version(raw: &str) -> Option<String> {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?m)\b[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?\b").unwrap()
    });
    PATTERN.find(raw).map(|m| m.as_str().to_string())
}

pub fn probe(h: &Harness, path: &Path) -> Result<String, String> {
    if h.app.is_some() {
        let args = [
            OsString::from("-extract"),
            "CFBundleShortVersionString".into(),
            "raw".into(),
            "-o".into(),
            "-".into(),
            path.join("Contents/Info.plist").into_os_string(),
        ];
        let output = process::run(
            process::command(Path::new("/usr/bin/plutil"), &args),
            Duration::from_secs(4),
            |_| {},
        )?;
        return version(&output).ok_or_else(|| "Cannot read application version".into());
    }
    let output = process::run(
        process::command(path, &["--version".into()]),
        Duration::from_secs(6),
        |_| {},
    )?;
    if h.id == "muse" {
        if let Some(build) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("muse-bin-"))
        {
            if version(build).as_deref() == Some(build) {
                return Ok(build.into());
            }
        }
    }
    version(&output).ok_or_else(|| "The executable did not report a version".into())
}

/// Match the installed npm package, not a substring in a wrapper filename.
pub(super) fn npm_prefix(path: &Path, package: &str) -> Option<PathBuf> {
    let canonical = path.canonicalize().ok()?;
    for parent in canonical.ancestors().take(9) {
        let manifest = parent.join("package.json");
        if let Ok(bytes) = std::fs::read(&manifest) {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if value["name"].as_str() == Some(package) {
                    let modules = if package.starts_with('@') {
                        parent.parent()?.parent()?
                    } else {
                        parent.parent()?
                    };
                    if modules.file_name()? != "node_modules" {
                        return None;
                    }
                    let prefix = modules.parent()?;
                    return Some(
                        if prefix.file_name().is_some_and(|n| n == "lib") {
                            prefix.parent()?
                        } else {
                            prefix
                        }
                        .to_path_buf(),
                    );
                }
            }
        }
    }
    None
}

fn npm_plan(package: &str, prefix: Option<PathBuf>) -> Result<Plan, String> {
    let mut dirs = prefix
        .as_ref()
        .map(|p| vec![p.join("bin"), p.clone()])
        .unwrap_or_default();
    dirs.extend(process::search_dirs());
    let npm = process::find_in("npm", &dirs).ok_or("nodeRequired")?;
    let npm_real = npm.canonicalize().map_err(|_| "nodeRequired")?;
    let cli = if npm_real.extension().is_some_and(|e| e == "js") {
        npm_real
    } else {
        npm.parent()
            .ok_or("nodeRequired")?
            .join("node_modules/npm/bin/npm-cli.js")
    };
    if !cli.is_file() {
        return Err("nodeRequired".into());
    }
    // Pass the installation prefix directly to npm as an argument.
    let node = process::find_in("node", &dirs).ok_or("nodeRequired")?;
    let mut args = vec![
        cli.into_os_string(),
        "install".into(),
        "--global".into(),
        format!("{package}@latest").into(),
        "--registry=https://registry.npmjs.org".into(),
        "--no-audit".into(),
        "--no-fund".into(),
    ];
    if let Some(prefix) = prefix {
        args.extend(["--prefix".into(), prefix.into_os_string()]);
    }
    Ok(Plan::Command {
        program: node,
        args,
        method: "npm",
    })
}

pub fn plan(h: &Harness, path: Option<&Path>) -> Result<Plan, String> {
    if h.app.is_some() {
        return Err("desktopDownload".into());
    }
    if let Some(path) = path {
        let real = path.canonicalize().map_err(|_| "customInstall")?;
        let components: Vec<_> = real
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect();
        if let Some(i) = components
            .iter()
            .position(|c| c == "Cellar" || c == "Caskroom")
        {
            let formula = components.get(i + 1).ok_or("customInstall")?;
            if !h.brew.contains(&formula.as_ref()) {
                return Err("customInstall".into());
            }
            let brew = process::find_program("brew").ok_or("customInstall")?;
            let mut args = vec![OsString::from("upgrade")];
            if components[i] == "Caskroom" {
                args.push("--cask".into());
            }
            args.push(formula.as_ref().into());
            return Ok(Plan::Command {
                program: brew,
                args,
                method: "homebrew",
            });
        }
        if let Some(package) = h.npm {
            if let Some(prefix) = npm_prefix(path, package) {
                return npm_plan(package, Some(prefix));
            }
        }
        if h.id == "cursor-agent"
            && (path.file_name().is_some_and(|n| n == "cursor-agent-local")
                || real.to_string_lossy().contains("agent-cli-local")
                || real.to_string_lossy().contains("cursor-agent-local")
                || crate::model_clients::native::cursor_agent_is_local(&path.to_string_lossy()))
        {
            return Err("cursorLocal".into());
        }
        // Native self-updaters must own the discovered installation. Unknown
        // source checkouts / system packages get their official instructions.
        let home = crate::config::get_home_dir();
        let native = [
            ".local",
            ".claude",
            ".cursor",
            ".grok",
            ".opencode",
            ".hermes",
        ]
        .iter()
        .any(|dir| real.starts_with(home.join(dir)));
        if native {
            if let Some(update) = h.update {
                return Ok(Plan::Command {
                    program: path.to_path_buf(),
                    args: vec![update.into()],
                    method: "native",
                });
            }
            if h.id == "muse" && path.starts_with(home.join(".local/bin")) {
                return Ok(Plan::Script {
                    url: h.installer.unwrap(),
                    args: &[],
                });
            }
        }
        return Err("customInstall".into());
    }
    if let Some(url) = h
        .installer
        .filter(|_| process::executable(Path::new("/bin/bash")))
    {
        return Ok(Plan::Script {
            url,
            args: match h.id {
                "hermes" => &["--non-interactive"],
                "antigravity" => &["--skip-aliases"],
                _ => &[],
            },
        });
    }
    if let Some(package) = h.npm {
        return npm_plan(package, None);
    }
    Err("platformInstructions".into())
}

pub fn inspect(h: &Harness, selected: Option<&str>) -> Installation {
    let path = detect(h, selected);
    let (version, version_error) = match path.as_deref().map(|p| probe(h, p)) {
        Some(Ok(v)) => (Some(v), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    let selected_missing = selected.is_some_and(|s| !s.is_empty()) && path.is_none();
    let result = if selected_missing {
        Err("selectedMissing".into())
    } else {
        plan(h, path.as_deref())
    };
    Installation {
        id: h.id.into(),
        installed: path.is_some(),
        version,
        path: path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| selected.filter(|s| !s.is_empty()).map(str::to_owned)),
        website: h.website.into(),
        kind: if h.app.is_some() { "desktop" } else { "cli" },
        method: result.as_ref().map(|p| p.method()).unwrap_or("manual"),
        can_install: path.is_none() && result.is_ok(),
        can_update: path.is_some() && result.is_ok(),
        command: result.as_ref().ok().map(Plan::display),
        issue: result.err(),
        version_error,
    }
}
