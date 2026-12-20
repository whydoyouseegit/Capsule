use crate::store;
use capsule_runtime::{Engine, command};
use serde::Serialize;
use std::time::Duration;

#[derive(Serialize)]
pub struct Check {
    pub check: &'static str,
    pub ok: bool,
    pub detail: String,
    pub required: bool,
}

async fn version(program: &str, args: &[&str]) -> Option<String> {
    let out = tokio::time::timeout(Duration::from_secs(8), command(program).args(args).output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    #[cfg(windows)]
    if program == "wsl.exe" && out.stdout.contains(&0) {
        return Some(capsule_security::clean(
            &String::from_utf16_lossy(
                &out.stdout
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect::<Vec<_>>(),
            )
            .trim()
            .replace(['\r', '\n'], " "),
        ));
    }
    Some(capsule_security::clean(
        String::from_utf8_lossy(&out.stdout).trim(),
    ))
}

pub async fn doctor() -> Vec<Check> {
    let mut checks = vec![];
    let mut record = |check, required, detail: Option<String>, fallback: &str| {
        checks.push(Check {
            check,
            required,
            ok: detail.is_some(),
            detail: detail.unwrap_or_else(|| fallback.to_owned()),
        })
    };
    record(
        "Operating system",
        true,
        Some(std::env::consts::OS.into()),
        "",
    );
    record(
        "Architecture",
        true,
        Some(std::env::consts::ARCH.into()),
        "",
    );
    let (docker, compose, git, daemon) = tokio::join!(
        version("docker", &["--version"]),
        version("docker", &["compose", "version"]),
        version("git", &["--version"]),
        Engine::connect()
    );
    let context = version("docker", &["context", "show"]).await;
    let valid = version("docker", &["context", "inspect", "--format", "{{.Name}}"])
        .await
        .is_some();
    let running = daemon.is_ok();
    let detail = daemon
        .as_ref()
        .err()
        .map(|e| format!("{e:#}").to_lowercase())
        .unwrap_or_default();
    #[cfg(windows)]
    let platform = version("powershell.exe",&["-NoProfile","-NonInteractive","-Command","(Get-CimInstance Win32_OptionalFeature -Filter \"Name='VirtualMachinePlatform'\").InstallState"]).await;
    #[cfg(windows)]
    let platform_missing = matches!(platform.as_deref(), Some("2" | "3"))
        && context.as_deref() == Some("desktop-linux")
        && std::env::var_os("DOCKER_HOST").is_none();
    #[cfg(not(windows))]
    let platform_missing = false;
    let reason = if docker.is_none() {
        "Docker CLI missing. Install Docker and run docker version"
    } else if !valid && std::env::var_os("DOCKER_HOST").is_none() {
        "Invalid Docker context. Check docker context ls"
    } else if detail.contains("permission denied")
        || detail.contains("access is denied")
        || detail.contains("os error 5)")
    {
        "Access denied. Check local socket permissions and docker info"
    } else if platform_missing {
        "Virtual Machine Platform is disabled or absent. WSL 2 requires it. Review wsl --status and docs/docker-windows.md"
    } else if detail.contains("timeout")
        || detail.contains("timed out")
        || detail.contains("deadline")
    {
        "Connection timed out. Check docker version and restart the engine manually if necessary"
    } else if detail.contains("switch docker") {
        "Linux engine unavailable. Check docker info --format '{{.OSType}}'"
    } else if detail.contains("28 or newer") {
        "Upgrade Docker Engine to 28 or newer"
    } else if detail.contains("not found")
        || detail.contains("os error 2)")
        || detail.contains("no such file")
        || detail.contains("refused")
    {
        "Docker daemon is not reachable on the selected socket. Start the engine and run docker info"
    } else {
        "Unknown or unsupported Docker endpoint. Check docker context inspect and DOCKER_HOST"
    };
    record("Docker CLI", true, docker, "Install Docker with BuildKit");
    record(
        "Docker context",
        false,
        context.filter(|_| valid),
        "Check docker context ls",
    );
    record(
        "Docker Engine",
        true,
        running.then(|| "Available".into()),
        reason,
    );
    record(
        "Linux containers",
        true,
        running.then(|| "Linux".into()),
        "Check docker info --format '{{.OSType}}'",
    );
    #[cfg(windows)]
    {
        let desktop = std::env::var_os("ProgramFiles")
            .map(std::path::PathBuf::from)
            .map(|p| p.join("Docker/Docker/Docker Desktop.exe"))
            .is_some_and(|p| p.is_file());
        record(
            "Docker Desktop",
            false,
            desktop.then(|| "Installed".into()),
            "Desktop not detected in Program Files. Check docker desktop status",
        );
        let wsl = version("wsl.exe", &["--status"]).await;
        record(
            "WSL",
            false,
            wsl.filter(|s| !s.is_empty() && !s.contains("http"))
                .map(|_| "Status available".into()),
            "WSL is unavailable or reported a configuration issue. Review wsl --status",
        );
        record(
            "Virtual Machine Platform",
            false,
            platform
                .as_deref()
                .filter(|v| *v == "1")
                .map(|_| "Enabled".into()),
            match platform.as_deref() {
                Some("2") => "Disabled. Required for WSL 2",
                Some("3") => "Absent. Required for WSL 2",
                _ => "Unknown. Check Windows optional features",
            },
        );
        let desktop = version("docker", &["desktop", "status", "--format", "json"])
            .await
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| {
                v.get("Status")
                    .or_else(|| v.get("status"))
                    .and_then(|s| s.as_str())
                    .map(str::to_owned)
            });
        record(
            "Desktop backend",
            false,
            desktop.filter(|s| s == "running"),
            "Stopped or unavailable. Check docker desktop status",
        );
        let distros = version("wsl.exe", &["--list", "--quiet"]).await;
        let active = version("wsl.exe", &["--list", "--running", "--quiet"]).await;
        record(
            "WSL distributions",
            false,
            distros.filter(|s| !s.is_empty()).map(|_| {
                if active.is_none() {
                    "Installed. Running state unknown"
                } else if active.is_some_and(|s| s.is_empty()) {
                    "Installed. None running"
                } else {
                    "Running distribution reported. Check wsl --list --verbose"
                }
                .into()
            }),
            "Run wsl --list --verbose",
        );
        let virt=version("powershell.exe",&["-NoProfile","-NonInteractive","-Command","if ((Get-CimInstance Win32_ComputerSystem).HypervisorPresent) { 'Hypervisor present' } elseif ((Get-CimInstance Win32_Processor).VirtualizationFirmwareEnabled -contains $true) { 'Firmware virtualization reported enabled' }"]).await;
        record(
            "Virtualization",
            false,
            virt.filter(|s| !s.is_empty()),
            "Unknown. Check Task Manager > Performance > CPU",
        );
    }
    let collisions = std::env::var_os("PATH")
        .map(|path| {
            std::env::split_paths(&path)
                .map(|p| p.join(if cfg!(windows) { "cap.exe" } else { "cap" }))
                .filter(|p| {
                    p.is_file()
                        && p.canonicalize().ok()
                            != std::env::current_exe()
                                .ok()
                                .map(|exe| {
                                    exe.with_file_name(if cfg!(windows) {
                                        "cap.exe"
                                    } else {
                                        "cap"
                                    })
                                })
                                .and_then(|p| p.canonicalize().ok())
                })
                .count()
        })
        .unwrap_or_default();
    record(
        "cap executable",
        false,
        (collisions == 0).then(|| "No other executable found on PATH".into()),
        "Another cap executable exists. Use Get-Command cap -All or type -a cap",
    );
    let cache = crate::cache::catalog(false, false).ok();
    record(
        "Repository cache",
        false,
        cache
            .filter(|c| c.corrupt == 0)
            .map(|c| format!("{} bytes", c.bytes)),
        "Damaged or inaccessible. Run cap cache prune",
    );
    if let Ok(e) = daemon.as_ref()
        && let Ok(store) = store::Store::open()
        && let Ok(list) = store.all()
    {
        let known = list.iter().map(|i| &i.deployment).collect::<Vec<_>>();
        if let Ok(ids) = e.orphans(&known).await {
            record(
                "Orphan containers",
                false,
                ids.is_empty().then(|| "None detected".into()),
                &format!(
                    "Untracked Capsule containers: {}. Inspect labels with docker ps -a",
                    ids.join(", ")
                ),
            );
        }
        if let Ok(retained) = store.retained() {
            record(
                "Retained volumes",
                false,
                Some(retained.len().to_string()),
                "",
            );
        }
    }
    record(
        "Docker Compose",
        false,
        compose,
        "Optional. Install the Docker Compose plugin",
    );
    record("Git", false, git, "Install Git for GitHub sources");
    let root = store::root()
        .ok()
        .filter(|p| std::fs::create_dir_all(p).is_ok() && tempfile::tempfile_in(p).is_ok());
    record(
        "Application directory",
        true,
        root.as_ref().map(|p| p.display().to_string()),
        "Set CAPSULE_HOME to a writable directory",
    );
    let space = root.as_ref().and_then(|p| fs2::available_space(p).ok());
    record(
        "Disk space",
        true,
        space
            .filter(|v| *v > 512 << 20)
            .map(|v| format!("{:.1} GiB available", v as f64 / 1073741824.0)),
        "Check free space for snapshots",
    );
    record(
        "SQLite database",
        true,
        store::Store::open()
            .and_then(|s| s.all())
            .ok()
            .map(|_| "Healthy".into()),
        "Check permissions on instances.sqlite3",
    );
    record(
        "Credential store",
        false,
        store::probe()
            .ok()
            .map(|_| "Read, write and delete succeeded".into()),
        "Unlock the OS credential store or use --temporary-env",
    );
    checks
}
