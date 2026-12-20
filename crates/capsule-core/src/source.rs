use anyhow::{Context, Result, bail, ensure};
use capsule_security as policy;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub enum Source {
    Local(PathBuf),
    GitHub(String),
}

pub fn parse(input: &str) -> Result<Source> {
    let path = Path::new(input);
    if !input.starts_with("https://") && path.try_exists()? {
        ensure!(path.is_dir(), "Local source must be a directory");
        ensure!(
            !policy::is_link(&fs::symlink_metadata(path)?),
            policy::Policy("a linked source directory".into())
        );
        return Ok(Source::Local(path.canonicalize()?));
    }
    let raw = input
        .strip_prefix("https://github.com/")
        .or_else(|| input.strip_prefix("github.com/"))
        .unwrap_or(input);
    let raw = raw.strip_suffix('/').unwrap_or(raw);
    let raw = raw.strip_suffix(".git").unwrap_or(raw);
    let (owner, repo) = raw
        .split_once('/')
        .context("Source does not exist. Use ./path or github.com/owner/repository")?;
    ensure!(
        (1..=39).contains(&owner.len())
            && owner
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            && !owner.starts_with('-')
            && !owner.ends_with('-')
            && (1..=100).contains(&repo.len())
            && repo
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && !matches!(repo, "." | "..")
            && !repo.ends_with('.'),
        "Invalid repository. Use a local directory or public github.com/owner/repository"
    );
    Ok(Source::GitHub(format!(
        "https://github.com/{owner}/{repo}.git"
    )))
}

pub fn branch(raw: &str) -> Result<String> {
    ensure!(
        raw.len() <= 255
            && !raw.is_empty()
            && !raw.starts_with('-')
            && !raw.contains("..")
            && !raw.ends_with('.')
            && raw
                .split('/')
                .all(|c| !c.is_empty() && !c.starts_with('.') && !c.ends_with(".lock"))
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b)),
        "Use a valid branch name"
    );
    Ok(raw.into())
}
pub fn sha(raw: &str) -> Result<String> {
    ensure!(
        (7..=40).contains(&raw.len()) && raw.bytes().all(|c| c.is_ascii_hexdigit()),
        "Commit must be a 7 to 40 digit hexadecimal SHA"
    );
    Ok(raw.to_ascii_lowercase())
}

#[derive(Clone, Debug, Serialize, serde::Deserialize)]
pub struct Origin {
    pub source: String,
    pub repository_url: Option<String>,
    pub commit: Option<String>,
    pub path: String,
}
pub struct Snapshot {
    pub temp: TempDir,
    pub root: PathBuf,
    pub origin: Origin,
    pub fallback: String,
}

pub(crate) fn head(root: &Path) -> Option<String> {
    let git = root.join(".git");
    let read = |file: &str| -> Option<String> {
        let file = git.join(file);
        if !file.is_file()
            || fs::metadata(&file).ok()?.len() > 1024
            || !file.canonicalize().ok()?.starts_with(root)
        {
            return None;
        }
        fs::read_to_string(file).ok().map(|s| s.trim().into())
    };
    let head = read("HEAD")?;
    let value = if let Some(r) = head.strip_prefix("ref: ") {
        branch(r).ok()?;
        read(r)?
    } else {
        head
    };
    sha(&value).ok().filter(|v| v.len() == 40)
}

pub(crate) fn git(temp: &Path) -> Command {
    let mut c = capsule_runtime::command("git");
    c.env_clear();
    for var in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
    ] {
        if let Some(value) = std::env::var_os(var) {
            c.env(var, value);
        }
    }
    c.env("HOME", temp)
        .env("XDG_CONFIG_HOME", temp)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", temp.join("empty.conf"))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env(
            "GIT_ALLOW_PROTOCOL",
            if cfg!(test) { "https:file" } else { "https" },
        )
        .env("LC_ALL", "C")
        .args([
            "-c",
            "credential.helper=",
            "-c",
            "http.lowSpeedLimit=128",
            "-c",
            "http.lowSpeedTime=45",
            "-c",
            "submodule.recurse=false",
            "-c",
            "http.followRedirects=false",
            "-c",
            &format!("core.hooksPath={}", temp.join("no-hooks").display()),
        ])
        .current_dir(temp);
    c
}

// Git for Windows launches a second git.exe and a transport helper.
// Keep the original child handle until the transfer has ended so cancellation
// can stop that operation without matching unrelated Git processes by name.
struct Transfer(tokio::process::Child);
#[cfg(windows)]
impl Drop for Transfer {
    fn drop(&mut self) {
        use std::os::windows::process::CommandExt;
        if matches!(self.0.try_wait(), Ok(None))
            && let Some(id) = self.0.id()
            && let Some(system) = std::env::var_os("SystemRoot")
        {
            let _ = std::process::Command::new(
                PathBuf::from(system).join("System32").join("taskkill.exe"),
            )
            .args(["/T", "/F", "/PID", &id.to_string()])
            .creation_flags(0x08000000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        }
    }
}

#[derive(Debug)]
pub(crate) struct Transient(pub &'static str);
impl std::fmt::Display for Transient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Transient {}

fn transfer_failure(status: Option<i32>, stderr: &[u8]) -> anyhow::Error {
    let msg = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let any = |items: &[&str]| items.iter().any(|needle| msg.contains(needle));
    if status == Some(2) || any(&["remote branch", "not our ref", "invalid reference:"]) {
        anyhow::anyhow!("GitHub revision unavailable. Check the branch or commit")
    } else if any(&[
        "could not resolve host",
        "could not resolve proxy",
        "getaddrinfo",
    ]) {
        Transient("Git could not resolve the GitHub host. Check DNS connectivity").into()
    } else if any(&["timed out", "timeout", "operation too slow"]) {
        Transient("GitHub stopped responding. Check network connectivity").into()
    } else if any(&["429", "too many requests", "rate limit"]) {
        Transient("GitHub rate limit reached. Wait before retrying").into()
    } else if any(&["certificate", "ssl peer", "issuer certificate"]) {
        anyhow::anyhow!(
            "Git could not verify the GitHub TLS certificate. Check the system clock and trusted certificates"
        )
    } else if any(&[
        "repository not found",
        "could not read username",
        "authentication failed",
        "403",
        "404",
        "401",
        "terminal prompts disabled",
    ]) {
        anyhow::anyhow!("GitHub repository unavailable. Verify the URL and confirm public access")
    } else if any(&[
        "unable to access",
        "failed to connect",
        "connection reset",
        "early eof",
        "rpc failed",
        "remote end hung up",
        "network is unreachable",
        "502",
        "503",
        "504",
        "could not fetch",
        "connection refused",
        "remote hangup",
        "unexpected disconnect",
    ]) {
        Transient("GitHub transfer interrupted. Check the network and HTTPS access").into()
    } else {
        anyhow::anyhow!(
            "Git transfer failed. Check the public URL, Git installation and free disk space"
        )
    }
}

// Bound retained diagnostics even when a remote emits excessive errors.
// Classify stderr locally and never include raw transport messages in reports.
async fn capture(mut pipe: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut buffer = [0; 4096];
    let mut bytes = Vec::new();
    loop {
        let n = pipe.read(&mut buffer).await?;
        if n == 0 {
            return Ok(bytes);
        }
        bytes.extend_from_slice(&buffer[..n.min(65_536 - bytes.len())]);
    }
}

pub(crate) async fn transfer(cmd: &mut Command, connect: Duration) -> Result<Vec<u8>> {
    use std::process::Stdio;
    cmd.env("GIT_HTTP_LOW_SPEED_TIME", connect.as_secs().to_string());
    let mut child = Transfer(
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Install Git and make it available in PATH")?,
    );
    let stdout = child.0.stdout.take().context("Git output unavailable")?;
    let stderr = child
        .0
        .stderr
        .take()
        .context("Git diagnostics unavailable")?;
    let (status, out, err) = tokio::try_join!(child.0.wait(), capture(stdout), capture(stderr))?;
    if !status.success() {
        return Err(transfer_failure(status.code(), &err));
    }
    Ok(out)
}

pub(crate) async fn clone_repo(
    temp: &Path,
    url: &str,
    branch: Option<&str>,
    commit: Option<&str>,
    previous: Option<&Path>,
    connect: Duration,
) -> Result<PathBuf> {
    let mut cmd = git(temp);
    cmd.args([
        "clone",
        "--quiet",
        "--no-recurse-submodules",
        "--no-checkout",
        "--no-tags",
    ]);
    if previous.is_some() {
        cmd.arg("--filter=blob:none");
    }
    if commit.is_none() {
        cmd.args(["--depth", "1"]);
    }
    if let Some(b) = branch {
        cmd.args(["--branch", &self::branch(b)?]);
    }
    transfer(cmd.args(["--", url, "repo"]), connect).await?;
    if let Some(old) = previous {
        // Seed a temporary partial clone with known blobs, never retain a Git object database.
        use tokio::io::AsyncWriteExt;
        let paths = capsule_detect::files(old)?
            .into_iter()
            .map(|p| old.join(p).to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let mut child = git(temp)
            .args([
                "-C",
                "repo",
                "hash-object",
                "-w",
                "--no-filters",
                "--stdin-paths",
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        if let Some(mut input) = child.stdin.take() {
            input.write_all(paths.as_bytes()).await?;
        }
        ensure!(
            child.wait().await?.success(),
            "Cannot seed Git object cache. Retry --fresh"
        );
    }
    let mut rev = "HEAD".to_owned();
    if let Some(c) = commit {
        let hash = sha(c)?;
        let out = git(temp)
            .args([
                "-C",
                "repo",
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{hash}^{{commit}}"),
            ])
            .output()
            .await?;
        ensure!(
            out.status.success(),
            "Commit is missing or ambiguous. Use a reachable full SHA"
        );
        rev = sha(String::from_utf8_lossy(&out.stdout).trim())?;
        ensure!(rev.starts_with(&hash), "Git resolved a different commit");
    }
    transfer(
        git(temp).args(["-C", "repo", "checkout", "--quiet", "--detach", &rev, "--"]),
        connect,
    )
    .await?;
    Ok(temp.join("repo"))
}

impl Snapshot {
    pub async fn make(
        src: Source,
        branch: Option<&str>,
        commit: Option<&str>,
        exclude: Option<&Path>,
    ) -> Result<Self> {
        let path = match src {
            Source::Local(path) => {
                ensure!(
                    branch.is_none() && commit.is_none(),
                    "--branch and --commit apply to GitHub sources. Local runs snapshot the working tree"
                );
                path
            }
            Source::GitHub(url) => {
                let request = crate::Request {
                    branch: branch.map(str::to_owned),
                    commit: commit.map(str::to_owned),
                    ..Default::default()
                };
                return Ok(crate::cache::remote_snapshot(url, &request).await?.0);
            }
        };
        let fallback = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "app".into());
        let temp = tempfile::Builder::new().prefix("capsule-").tempdir()?;
        let root = temp.path().join("source");
        ensure!(
            !temp.path().canonicalize()?.starts_with(&path),
            policy::Policy(
                "copying the temporary directory into itself. Select a smaller source folder"
                    .into()
            )
        );
        copy_tree(&path, &root, exclude, false)?;
        Ok(Self {
            origin: Origin {
                source: path.display().to_string(),
                repository_url: None,
                commit: head(&path),
                path: ".".into(),
            },
            temp,
            root,
            fallback,
        })
    }
    pub fn select(&mut self, sub: &Path) -> Result<()> {
        policy::relative(sub)?;
        if sub != Path::new(".") {
            let dir = self
                .root
                .join(sub)
                .canonicalize()
                .context("Application directory does not exist in the snapshot")?;
            ensure!(
                dir.is_dir() && dir.starts_with(self.root.canonicalize()?),
                policy::Policy("an application outside the snapshot".into())
            );
            self.origin.path = sub.to_string_lossy().replace('\\', "/");
            self.fallback = sub
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "app".into());
            self.root = dir;
        }
        Ok(())
    }
    pub fn context(&self, plan: &capsule_detect::Plan) -> Result<PathBuf> {
        let root = self.temp.path().join("build");
        copy_tree(&self.root, &root, None, true)?;
        fs::write(root.join(".dockerignore"), policy::IGNORE)?;
        if plan.language != "Docker" {
            fs::write(
                root.join("Dockerfile"),
                capsule_detect::docker::generate(plan, &root)?,
            )?;
        }
        Ok(root)
    }
}

pub fn copy_tree(src: &Path, dst: &Path, exclude: Option<&Path>, build: bool) -> Result<()> {
    fs::create_dir(dst)?;
    let mut stack = vec![(src.to_owned(), dst.to_owned(), 0)];
    let (mut count, mut bytes) = (0u32, 0u64);
    while let Some((dir, out, depth)) = stack.pop() {
        ensure!(
            depth <= 48,
            "Source tree too deep. Select a smaller project"
        );
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name();
            let file = name.to_str().context("Use UTF-8 filenames in the source")?;
            ensure!(
                policy::clean(file) == file && !file.contains(['\\', ':']),
                policy::Policy("a non-portable filename".into())
            );
            if policy::excluded(file, build) {
                continue;
            }
            let meta = fs::symlink_metadata(&path)?;
            ensure!(
                !policy::is_link(&meta),
                policy::Policy(format!(
                    "a symbolic link or junction at {file}. Remove the link or narrow the source"
                ))
            );
            if exclude.is_some_and(|p| p == path) {
                continue;
            }
            count += 1;
            ensure!(
                count <= 30000,
                "Source exceeds 30,000 entries. Select a smaller source"
            );
            let to = out.join(&name);
            if meta.is_dir() {
                fs::create_dir(&to)?;
                stack.push((path, to, depth + 1));
            } else if meta.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    ensure!(
                        meta.nlink() == 1,
                        policy::Policy("hard-linked files".into())
                    );
                }
                bytes = bytes.saturating_add(meta.len());
                ensure!(
                    bytes <= 512 << 20 && meta.len() <= 100 << 20,
                    "Source exceeds the 512 MiB snapshot or 100 MiB file limit"
                );
                fs::copy(&path, &to)
                    .context("Could not copy a source file to the private snapshot")?;
            } else {
                bail!(policy::Policy("a device or special file".into()));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn git_transport_errors_are_safe_and_selective() {
        let dns = transfer_failure(
            Some(128),
            b"Could not resolve host: example github.com?token=hidden-value",
        );
        assert!(dns.is::<Transient>());
        assert!(!dns.to_string().contains("hidden-value"));
        assert!(!transfer_failure(Some(128), b"repository not found").is::<Transient>());
        assert!(!transfer_failure(Some(128), b"SSL certificate problem").is::<Transient>());
        assert!(!transfer_failure(Some(2), b"").is::<Transient>());
        assert!(transfer_failure(Some(128), b"HTTP 503").is::<Transient>());
    }

    #[test]
    fn github_and_local() -> Result<()> {
        for src in [
            "github.com/team/app",
            "team/app",
            "https://github.com/team/app.git",
        ] {
            assert!(
                matches!(parse(src)?, Source::GitHub(s) if s=="https://github.com/team/app.git")
            );
        }
        assert!(matches!(parse(".")?, Source::Local(_)));
        assert!(parse("file:///var/tmp/src").is_err());
        assert!(branch("--upload-pack=x").is_err());
        assert!(sha("HEAD~1").is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlink_refused() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("src");
        fs::create_dir(&root)?;
        std::os::unix::fs::symlink(dir.path(), root.join("escape"))?;
        assert!(copy_tree(&root, &dir.path().join("out"), None, false).is_err());
        Ok(())
    }
}
