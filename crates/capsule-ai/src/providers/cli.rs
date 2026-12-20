use super::{Delta, MAX_RESPONSE};
use crate::{Config, Kind, Reply, Status, Usage};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    env,
    path::{Path, PathBuf},
    process::{Output, Stdio},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};

async fn limited(stream: impl AsyncRead + Unpin, limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    stream
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .await
        .context("AI CLI transport closed")?;
    ensure!(
        out.len() <= limit,
        "AI CLI response exceeded the size limit"
    );
    Ok(out)
}

fn resolve(kind: Kind, path: &std::ffi::OsStr) -> Option<PathBuf> {
    // Resolve only direct executables on absolute PATH entries. Never execute shell shims.
    let cwd = env::current_dir().ok()?.canonicalize().ok()?;
    for dir in env::split_paths(path).filter(|p| p.is_absolute()) {
        let direct = dir.join(format!("{}{}", kind.id(), env::consts::EXE_SUFFIX));
        let mut candidates = vec![direct];
        if cfg!(windows) && kind == Kind::Codex {
            let arch = match env::consts::ARCH {
                "aarch64" => "arm64",
                _ => "x64",
            };
            let triple = format!("{}-pc-windows-msvc", env::consts::ARCH);
            let npm = dir.join("node_modules/@openai/codex");
            for root in [
                npm.join(format!("node_modules/@openai/codex-win32-{arch}")),
                npm,
            ] {
                for sub in ["bin", "codex"] {
                    candidates.push(
                        root.join("vendor")
                            .join(&triple)
                            .join(sub)
                            .join("codex.exe"),
                    );
                }
            }
        }
        for file in candidates {
            if let Ok(p) = file.canonicalize()
                && p.is_file()
                && !(cwd.parent().is_some() && p.starts_with(&cwd))
            {
                return Some(p);
            }
        }
    }
    None
}

struct Install {
    binary: PathBuf,
    dir: tempfile::TempDir,
}
impl Install {
    fn new(kind: Kind) -> Result<Self> {
        let path = env::var_os("PATH").unwrap_or_default();
        let binary = resolve(kind, &path).with_context(|| {
            format!(
                "{} is unavailable. Install its native executable on PATH outside this project",
                kind.title()
            )
        })?;
        Ok(Self {
            binary,
            dir: tempfile::tempdir()?,
        })
    }
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.binary);
        cmd.kill_on_drop(true)
            .current_dir(self.dir.path())
            .env_clear()
            .stdin(Stdio::null());
        // Keep OS login discovery, drop API keys, proxy settings, Docker, SSH and project variables.
        for var in [
            "PATH",
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "TMPDIR",
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "LANG",
            "LC_ALL",
            "CODEX_HOME",
            "CLAUDE_CONFIG_DIR",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
        ] {
            if let Some(value) = env::var_os(var) {
                cmd.env(var, value);
            }
        }
        cmd
    }
    async fn probe(&self, args: &[&str]) -> Result<Output> {
        let mut child = self
            .command()
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Cannot start installed AI CLI")?;
        let (stdout, stderr) = tokio::try_join!(
            limited(
                child.stdout.take().context("AI CLI stdout unavailable")?,
                256 * 1024
            ),
            limited(
                child.stderr.take().context("AI CLI stderr unavailable")?,
                256 * 1024
            )
        )?;
        Ok(Output {
            status: child.wait().await?,
            stdout,
            stderr,
        })
    }
    async fn help(&self, args: &[&str], required: &[&str]) -> Result<()> {
        let output = self.probe(args).await?;
        let text = String::from_utf8_lossy(&output.stdout);
        ensure!(
            output.status.success() && required.iter().all(|arg| text.contains(arg)),
            "Installed CLI lacks required isolation or JSON options. Update it or select another provider"
        );
        Ok(())
    }
    async fn check(&self, kind: Kind) -> Result<Status> {
        let version = self.probe(&["--version"]).await?;
        let v = String::from_utf8_lossy(&version.stdout);
        let release = v
            .split_whitespace()
            .find(|word| {
                word.contains('.') && word.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            })
            .context("Cannot identify the CLI version")?;
        ensure!(version.status.success(), "CLI version check failed");
        let logged_in = if kind == Kind::Codex {
            self.help(
                &["--help"],
                &["exec", "--no-daemon", "--ask-for-approval", "login"],
            )
            .await?;
            self.help(
                &["exec", "--help"],
                &[
                    "--json",
                    "--output-schema",
                    "--sandbox",
                    "read-only",
                    "stdin",
                    "--ignore-user-config",
                    "--ignore-rules",
                    "--skip-git-repo-check",
                    "--ephemeral",
                    "--no-subagents",
                    "--disable",
                ],
            )
            .await?;
            let auth = self.probe(&["login", "status"]).await?;
            auth.status.success()
        } else {
            self.help(
                &["--help"],
                &[
                    "--print",
                    "--safe-mode",
                    "--tools",
                    "--no-session-persistence",
                    "--strict-mcp-config",
                    "--json-schema",
                    "--output-format",
                    "--permission-mode",
                    "dontAsk",
                ],
            )
            .await?;
            let auth = self.probe(&["auth", "status", "--json"]).await?;
            auth.status.success()
                && serde_json::from_slice::<Value>(&auth.stdout)
                    .ok()
                    .is_some_and(|s| s["loggedIn"] == true)
        };
        let message = if logged_in {
            "signed in"
        } else if kind == Kind::Codex {
            "run codex login"
        } else {
            "run claude auth login"
        };
        Ok(Status {
            available: logged_in,
            authenticated: Some(logged_in),
            detail: format!("{release}, {message}"),
        })
    }
}

pub(super) async fn status(kind: Kind) -> Result<Status> {
    Install::new(kind)?.check(kind).await
}

fn codex(cmd: &mut Command, dir: &Path, schema: &Value) -> Result<()> {
    std::fs::write(
        dir.join("proposal.schema.json"),
        serde_json::to_vec(schema)?,
    )?;
    cmd.args([
        "--no-daemon",
        "--ask-for-approval",
        "never",
        "exec",
        "--ignore-user-config",
        "--ignore-rules",
        "--no-subagents",
        "--sandbox",
        "read-only",
        "--ephemeral",
        "--skip-git-repo-check",
        "--json",
        "--color",
        "never",
        "--output-schema",
        "proposal.schema.json",
        "-c",
        "web_search=\"disabled\"",
    ]);
    // These are enumerated by codex features list. Unknown flags must fail closed.
    for feature in [
        "shell_tool",
        "shell_snapshot",
        "unified_exec",
        "view_image",
        "hooks",
        "plugins",
        "apps",
        "memories",
        "browser_use",
        "computer_use",
        "image_generation",
        "code_mode",
        "code_mode_host",
        "skill_mcp_dependency_install",
        "multi_agent_v2",
        "unbounded_connection_retries",
    ] {
        cmd.arg("--disable").arg(feature);
    }
    cmd.args(["--enable", "skip_host_skill_discovery"]);
    Ok(())
}

pub(super) async fn generate(
    c: &Config,
    prompt: &str,
    schema: &Value,
    on_delta: Delta<'_>,
) -> Result<Reply> {
    let app = Install::new(c.provider)?;
    let status = app.check(c.provider).await?;
    ensure!(status.available, "{}", status.detail);
    let mut cmd = app.command();
    if c.provider == Kind::Codex {
        codex(&mut cmd, app.dir.path(), schema)?;
    } else {
        cmd.args([
            "--safe-mode",
            "--print",
            "--permission-mode",
            "dontAsk",
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--output-format",
            "json",
            "--json-schema",
        ])
        .arg(serde_json::to_string(schema)?);
    }
    if !c.model.is_empty() {
        cmd.arg("--model").arg(&c.model);
    }
    if c.provider == Kind::Codex {
        cmd.arg("-");
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Failed to start isolated AI CLI")?;
    let mut stdin = child.stdin.take().context("AI CLI stdin unavailable")?;
    let stdout = child.stdout.take().context("AI CLI stdout unavailable")?;
    let (_, out) = tokio::try_join!(
        async {
            stdin
                .write_all(prompt.as_bytes())
                .await
                .context("AI CLI input closed")?;
            drop(stdin);
            Ok::<(), anyhow::Error>(())
        },
        limited(stdout, MAX_RESPONSE)
    )?;
    ensure!(
        child.wait().await?.success(),
        "{} failed. Check CLI login, model, quota and isolation flag support",
        c.provider.title()
    );
    let reply = parse(c.provider, &out)?;
    if c.stream {
        on_delta(&reply.text);
    }
    Ok(reply)
}

fn parse(kind: Kind, raw: &[u8]) -> Result<Reply> {
    let mut result = Reply {
        text: String::new(),
        model: None,
        usage: Usage::default(),
    };
    let mut done = false;
    for line in raw
        .split(|b| *b == b'\n')
        .map(<[u8]>::trim_ascii)
        .filter(|l| !l.is_empty())
    {
        ensure!(!done, "Unexpected data after the CLI result");
        let v = serde_json::from_slice::<Value>(line)
            .map_err(|_| anyhow::anyhow!("AI CLI returned invalid JSON"))?;
        match v["type"].as_str() {
            Some("item.completed" | "item.started" | "item.updated") if kind == Kind::Codex => {
                match v["item"]["type"].as_str() {
                    Some("agent_message") if v["type"] == "item.completed" => {
                        result.text = v["item"]["text"]
                            .as_str()
                            .context("Invalid Codex message")?
                            .into();
                    }
                    // Exec's ErrorItem is a nonfatal notification. Discard its untrusted
                    // text. A valid final message and turn.completed are still mandatory.
                    Some("agent_message" | "reasoning" | "todo_list" | "error") => {}
                    unexpected => {
                        // Never echo dynamic arguments, paths, error messages or tool names.
                        let label = match unexpected {
                            Some("tool_call") => "tool_call",
                            Some("command_execution") => "command_execution",
                            Some("file_change") => "file_change",
                            Some("mcp_tool_call") => "mcp_tool_call",
                            Some("function_call_output") => "function_call_output",
                            Some("hook_prompt") => "hook_prompt",
                            Some("sub_agent_activity") => "sub_agent_activity",
                            Some("collab_tool_call") => "collab_tool_call",
                            Some("web_search") => "web_search",
                            _ => "unknown",
                        };
                        bail!("Unexpected operation in Codex reply ({label})")
                    }
                }
            }
            Some("turn.completed") if kind == Kind::Codex => done = true,
            Some("result") if kind == Kind::Claude => {
                ensure!(
                    v["is_error"] == false && v["structured_output"].is_object(),
                    "Claude Code returned no valid structured result"
                );
                result.text = serde_json::to_string(&v["structured_output"])?;
                done = true;
            }
            Some("turn.failed") => bail!("AI CLI generation failed"),
            _ => {}
        }
        if done {
            result.usage = super::response::usage(kind, &v["usage"])?;
        }
    }
    ensure!(
        done && !result.text.is_empty(),
        "AI CLI did not return a completed structured message"
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "Requires explicit permission to send a synthetic prompt to an existing Codex ChatGPT login"]
    async fn codex_chatgpt_structured_probe() -> Result<()> {
        let install = Install::new(Kind::Codex)?;
        let auth = install.probe(&["login", "status"]).await?;
        ensure!(
            auth.status.success()
                && [auth.stderr, auth.stdout]
                    .iter()
                    .any(|out| String::from_utf8_lossy(out)
                        .lines()
                        .any(|line| line.trim() == "Logged in using ChatGPT")),
            "Test requires existing ChatGPT login, without an API key"
        );
        let schema = serde_json::json!({"type":"object","properties":{"answer":{"type":"integer"}},"required":["answer"],"additionalProperties":false});
        let c = Config::default();
        let reply=crate::bounded(c.timeout,generate(&c,"Return the sum of two and three in the answer field as JSON. Do not use any tools.",&schema,&|_|{})).await?;
        let parsed: Value = serde_json::from_str(&reply.text)?;
        assert_eq!(parsed, serde_json::json!({"answer":5}));
        ensure!(
            reply.usage.input.is_some_and(|n| n > 0) && reply.usage.output.is_some_and(|n| n > 0),
            "Missing Codex usage"
        );
        println!("Verified answer = 5, usage = {:?}", reply.usage);
        Ok(())
    }

    #[test]
    fn rejects_missing_or_relative_cli() -> Result<()> {
        let d = tempfile::tempdir()?;
        assert!(resolve(Kind::Codex, d.path().as_os_str()).is_none());
        assert!(resolve(Kind::Claude, Path::new(".").as_os_str()).is_none());
        Ok(())
    }
    #[tokio::test]
    async fn ignores_oversized_and_untrusted_cli_output() -> Result<()> {
        let oversized = limited(b"oversized private data".as_slice(), 4).await;
        assert!(oversized.is_err());
        let mixed = br#"{"type":"item.completed","item":{"type":"agent_message","text":"{}"}}
{"type":"turn.completed"}
{"type":"item.completed","item":{"type":"agent_message","text":"overwritten"}}"#;
        assert!(parse(Kind::Codex, mixed).is_err());
        let malicious = br#"{"type":"result","is_error":true,"result":"private data"}"#;
        let err = parse(Kind::Claude, malicious)
            .err()
            .context("Expected rejection")?;
        assert!(!err.to_string().contains("private"));
        Ok(())
    }
    #[test]
    fn codex_notification_is_not_a_tool_or_a_completed_turn() -> Result<()> {
        let notification =
            r#"{"type":"item.completed","item":{"type":"error","message":"sensitive"}}"#;
        let answer = r#"{"type":"item.completed","item":{"type":"agent_message","text":"{}"}}"#;
        let complete = r#"{"type":"turn.completed"}"#;
        let failed = r#"{"type":"turn.failed"}"#;
        let tool = r#"{"type":"item.started","item":{"type":"tool_call","tool":"sensitive"}}"#;
        let read = |rows: &[&str]| parse(Kind::Codex, rows.join("\n").as_bytes());
        assert_eq!(read(&[notification, answer, complete])?.text, "{}");
        assert!(read(&[notification, complete]).is_err());
        assert!(read(&[notification, answer, failed]).is_err());
        assert!(read(&[notification, answer]).is_err());
        let err = read(&[notification, tool, answer, complete])
            .err()
            .context("Expected tool refusal")?;
        assert_eq!(
            err.to_string(),
            "Unexpected operation in Codex reply (tool_call)"
        );
        Ok(())
    }

    #[test]
    fn codex_transcript_requires_completion_and_ignores_reasoning() -> Result<()> {
        let raw = br#"{"type":"item.completed","item":{"type":"reasoning","text":"ignored"}}
{"type":"item.completed","item":{"type":"agent_message","text":"{}"}}
{"type":"turn.completed","usage":{"input_tokens":27,"cached_input_tokens":9,"output_tokens":5}}"#;
        let r = parse(Kind::Codex, raw)?;
        assert_eq!(r.text, "{}");
        assert_eq!(r.usage.cached, Some(9));
        assert_eq!(r.usage.total, Some(32));
        assert!(
            parse(
                Kind::Codex,
                br#"{"type":"item.completed","item":{"type":"command_execution"}}"#
            )
            .is_err()
        );
        assert!(parse(Kind::Codex, b"not JSON").is_err());
        Ok(())
    }
}
