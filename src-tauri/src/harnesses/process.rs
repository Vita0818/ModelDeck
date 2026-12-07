use std::{
    ffi::OsString,
    fs::File,
    io::{Read, Seek, SeekFrom},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const LOG_LIMIT: usize = 32 * 1024;

pub fn search_dirs() -> Vec<PathBuf> {
    let home = crate::config::get_home_dir();
    let mut paths: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .filter(|p| p.is_absolute())
                .collect()
        })
        .unwrap_or_default();
    paths.extend([
        home.join(".local/bin"),
        home.join(".cargo/bin"),
        home.join(".npm-global/bin"),
        home.join(".opencode/bin"),
        home.join(".bun/bin"),
        home.join(".volta/bin"),
        home.join(".hermes/hermes-agent/venv/bin"),
        home.join(".hermes/hermes-agent/.venv/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ]);
    // Finder does not inherit shell startup files. Discover version-manager
    // runtimes without sourcing arbitrary interactive shell configuration.
    for root in [
        home.join(".nvm/versions/node"),
        home.join(".local/share/fnm/node-versions"),
    ] {
        if let Ok(entries) = std::fs::read_dir(root) {
            let mut versions: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            versions.sort();
            for version in versions.into_iter().rev() {
                paths.push(version.join("bin"));
                paths.push(version.join("installation/bin"));
            }
        }
    }
    paths
}

pub fn executable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    find_in(name, &search_dirs())
}

pub fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let path = dir.join(name);
        if executable(&path) {
            return Some(path);
        }
    }
    None
}

pub fn command(program: &Path, args: &[OsString]) -> Command {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    // An isolated cwd avoids loading a project's hooks or package-manager rc.
    command.current_dir(std::env::temp_dir());
    let mut paths = vec![program.parent().unwrap_or(Path::new("/")).to_path_buf()];
    paths.extend(search_dirs());
    if let Ok(path) = std::env::join_paths(paths) {
        command.env("PATH", path);
    }
    command.env("NO_COLOR", "1").env("TERM", "dumb");
    command.process_group(0);
    command
}

pub fn tail(file: &mut File) -> String {
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(len.saturating_sub(LOG_LIMIT as u64)));
    let mut bytes = Vec::new();
    let _ = file.take(LOG_LIMIT as u64).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes)
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// Drain both streams into one file to avoid pipe deadlocks. Only a bounded
/// tail crosses IPC. Kill the entire process group on timeout, then reap it.
pub fn run(
    mut command: Command,
    timeout: Duration,
    mut progress: impl FnMut(String),
) -> Result<String, String> {
    let output_file = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let mut output = output_file.reopen().map_err(|e| e.to_string())?;
    command.stdout(Stdio::from(
        output_file
            .as_file()
            .try_clone()
            .map_err(|e| e.to_string())?,
    ));
    command.stderr(Stdio::from(
        output_file
            .as_file()
            .try_clone()
            .map_err(|e| e.to_string())?,
    ));
    let mut child = command
        .spawn()
        .map_err(|e| format!("Cannot start process: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let log = tail(&mut output);
                progress(log.clone());
                return if status.success() {
                    Ok(log)
                } else {
                    Err(format!("Process exited with {status}\n{log}"))
                };
            }
            Ok(None) if start.elapsed() < timeout => {
                progress(tail(&mut output));
                std::thread::sleep(Duration::from_millis(200));
            }
            result => {
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                let log = tail(&mut output);
                progress(log.clone());
                return Err(match result {
                    Err(e) => format!("Cannot inspect process: {e}\n{log}"),
                    _ => format!(
                        "Process timed out after {} seconds\n{log}",
                        timeout.as_secs()
                    ),
                });
            }
        }
    }
}
