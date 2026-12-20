use capsule_core::{Mode, Request, source};
use capsule_security as policy;
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name="capsule",version,about="From repository to running application. One command.",color=clap::ColorChoice::Never,after_help="Examples:\n  capsule inspect .\n  capsule run github.com/user/project --dry-run\n  capsule run . -d --port 8080")]
pub struct Cli {
    /// Print the compact command guide instead of opening a session.
    #[arg(long)]
    pub classic: bool,
    #[command(flatten)]
    pub intelligence: Intelligence,
    #[command(subcommand)]
    pub command: Option<Cmd>,
    #[arg(long, global = true, conflicts_with = "offline")]
    pub fresh: bool,
    #[arg(long, global = true, conflicts_with = "no_cache")]
    pub offline: bool,
    /// Rebuild without cached Docker layers and refresh base images.
    #[arg(long, global = true)]
    pub no_cache: bool,
    #[arg(long,global=true,default_value="compact",value_parser=["compact","detailed","minimal"])]
    pub output: String,
    /// Emit one JSON document. Successful launches detach.
    #[arg(long, global = true)]
    pub json: bool,
    /// Suppress decorative and progress output.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,
    /// Print additional stages and diagnostic timing.
    #[arg(short, long, global = true)]
    pub verbose: bool,
    /// Disable terminal colors.
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Approve a reviewed launch. Security rules still apply.
    #[arg(short, long, global = true)]
    pub yes: bool,
}
#[derive(Subcommand)]
pub enum Cmd {
    /// Open the interactive Command Center.
    #[command(visible_alias = "tui")]
    Ui {
        #[arg(value_parser=policy::name)]
        instance: Option<String>,
        #[arg(long)]
        theme: Option<String>,
        #[arg(long)]
        screen: Option<String>,
        #[arg(long)]
        no_animation: bool,
        #[arg(long)]
        no_mouse: bool,
    },
    /// Manage terminal palettes.
    Theme {
        #[command(subcommand)]
        action: Theme,
    },
    /// Discover or run tests in an isolated container.
    Test {
        #[arg(value_parser=policy::name)]
        instance: String,
        #[arg(long, conflicts_with = "watch")]
        list: bool,
        #[arg(long, conflicts_with = "json")]
        watch: bool,
    },
    /// Manage optional Capsule Intelligence.
    Ai {
        #[command(subcommand)]
        action: Option<AiAction>,
    },
    /// Analyze facts locally and include provider conclusions when configured.
    Analyze(Analysis),
    /// Explain an application's architecture and entry points.
    ExplainProject(Analysis),
    /// Ask about an existing instance.
    Ask {
        #[arg(value_parser=policy::name)]
        instance: String,
        question: String,
    },
    /// Open a read-only project conversation.
    Chat(Target),
    /// Check Docker state, app logs and service health.
    Diagnose(Target),
    /// Request a reviewed repair in an isolated copy.
    Fix(Target),
    /// List local patch records.
    Patches(Target),
    /// Review, apply, revert or export an isolated change.
    Patch {
        #[command(subcommand)]
        action: PatchAction,
    },
    /// Analyze, confirm, build and run a project.
    Run(Box<Run>),
    /// Analyze a snapshot without executing the project.
    Inspect(Selection),
    /// Show local instances and reconcile their status.
    #[command(visible_alias = "ls")]
    List,
    /// Start a stopped instance.
    Start(Target),
    /// Stop an instance without deleting it.
    Stop(Target),
    /// Stop and start an instance.
    Restart(Target),
    /// Print up to 200 recent application log lines.
    Logs(Target),
    /// Remove an instance and its owned resources, preserving volumes.
    #[command(visible_alias = "rm")]
    Remove {
        #[command(flatten)]
        target: Target,
        #[arg(long)]
        purge_data: bool,
    },
    /// List managed services and their storage.
    Services { instance: Option<String> },
    /// Manage a database or cache.
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
    /// Run pending migrations or show the last outcome with migrate status NAME.
    Migrate {
        instance: String,
        name: Option<String>,
    },
    /// Inspect or maintain cached source snapshots and analysis.
    Cache {
        #[command(subcommand)]
        action: Option<Cache>,
    },
    /// Generate shell completions.
    Completions { shell: clap_complete::Shell },
    /// Look up a Capsule error code.
    Explain { code: String },
    /// Show the current state of an instance.
    Status(Target),
    /// Show current resource use of running applications.
    Stats,
    /// Check local tools, storage, Docker and credentials.
    Doctor,
    /// Open /bin/sh in the running application.
    Shell(Target),
    /// Manage runtime variables without printing their values.
    Env {
        #[command(subcommand)]
        action: Env,
    },
    /// Show local settings and paths.
    Config {
        #[command(subcommand)]
        action: Option<Config>,
    },
    /// Generate capsule.yaml in the current project.
    Init {
        #[arg(long)]
        path: Option<PathBuf>,
    },
}
#[derive(Subcommand)]
pub enum Theme {
    List,
    Current,
    Set { name: String },
    Preview { theme: Option<String> },
    Path,
}
#[derive(Subcommand)]
pub enum Cache {
    List,
    Info,
    Size,
    Clean,
    Prune,
}
#[derive(Subcommand)]
pub enum Config {
    /// Show the application data directory.
    Path,
    /// Show or change session icons. Nerd glyphs require a compatible font.
    Icons {
        #[arg(value_parser = ["auto","nerd","unicode","ascii","none"])]
        mode: Option<String>,
    },
}
#[derive(Subcommand)]
pub enum ServiceAction {
    List { instance: Option<String> },
    Status(ServiceTarget),
    Start(ServiceTarget),
    Stop(ServiceTarget),
    Restart(ServiceTarget),
    Logs(ServiceTarget),
    Shell(ServiceTarget),
    Connect(ServiceTarget),
    Add(ServiceTarget),
    Remove(ServiceTarget),
}
#[derive(Args)]
pub struct ServiceTarget {
    #[arg(value_parser=policy::name)]
    pub name: String,
    pub service: String,
}
#[derive(Args)]
pub struct Target {
    #[arg(value_parser=policy::name)]
    pub name: String,
}
#[derive(Subcommand)]
pub enum Env {
    /// Show names, sources, classification and presence.
    List(Target),
    /// Add one variable with hidden input.
    Add {
        #[arg(value_parser=policy::name)]
        name: String,
        #[arg(value_parser=policy::key)]
        key: String,
    },
    /// Open the interactive environment editor.
    Edit(Target),
    /// Remove a variable and recreate the application container.
    Remove {
        #[arg(value_parser=policy::name)]
        name: String,
        #[arg(value_parser=policy::key)]
        key: String,
    },
    /// Verify required variables.
    #[command(visible_alias = "validate")]
    Check(Target),
    Sources(Target),
    Generate {
        #[arg(value_parser=policy::name)]
        name: String,
        #[arg(value_parser=policy::key)]
        key: String,
        #[arg(long)]
        hex_bytes: Option<u8>,
    },
}
#[derive(Args)]
pub struct Selection {
    /// Local directory or public GitHub repository.
    pub source: String,
    /// Application directory relative to the source root.
    #[arg(long)]
    pub path: Option<PathBuf>,
    /// Check out a GitHub branch.
    #[arg(long,value_parser=source::branch,conflicts_with="commit")]
    pub branch: Option<String>,
    /// Check out a specific GitHub commit.
    #[arg(long,value_parser=source::sha)]
    pub commit: Option<String>,
}
impl Selection {
    pub fn request(self) -> Request {
        Request {
            source: self.source,
            path: self.path,
            branch: self.branch,
            commit: self.commit,
            ..Request::default()
        }
    }
}
#[derive(Args)]
pub struct Analysis {
    #[command(flatten)]
    pub selection: Selection,
    /// Write a new Markdown file. Existing files are preserved.
    #[arg(long)]
    pub output_file: Option<PathBuf>,
}
#[derive(Subcommand)]
pub enum PatchAction {
    Show(PatchTarget),
    Apply(PatchTarget),
    Revert(PatchTarget),
    Reject(PatchTarget),
    Verify(PatchTarget),
    Export {
        #[command(flatten)]
        patch: PatchTarget,
        /// Additional patch IDs in application order.
        #[arg(long, value_delimiter = ',')]
        sequence: Vec<String>,
        #[arg(long)]
        output_file: Option<PathBuf>,
    },
}
#[derive(Args)]
pub struct PatchTarget {
    #[arg(value_parser=policy::name)]
    pub instance: String,
    pub id: String,
}
#[derive(Args, Default, Clone)]
pub struct Intelligence {
    /// Request provider analysis in addition to deterministic checks.
    #[arg(long, global = true)]
    pub ai: bool,
    #[arg(long, global = true)]
    pub provider: Option<capsule_ai::Kind>,
    #[arg(long, global = true)]
    pub model: Option<String>,
    /// Restrict repairs to validated, reversible actions in a private copy.
    #[arg(long, global = true, requires = "ai", conflicts_with = "patch_only")]
    pub auto_fix: bool,
    #[arg(long,global=true,requires="auto_fix",value_parser=clap::value_parser!(u32).range(1..=6))]
    pub max_attempts: Option<u32>,
    #[arg(long, global = true)]
    pub context_limit: Option<usize>,
    /// Permit only supported loopback inference.
    #[arg(long, global = true)]
    pub local_only: bool,
    /// Display the exact sanitized project payload before inference.
    #[arg(long, global = true)]
    pub show_context: bool,
    /// Authorize disclosure to the explicitly selected provider in non-interactive use.
    #[arg(long, global = true, requires = "provider")]
    pub allow_send: bool,
    #[arg(long, global = true)]
    pub no_history: bool,
    #[arg(long, global = true)]
    pub patch_only: bool,
    /// Also preview an optional Dockerfile, .dockerignore and .env.example during init --ai.
    #[arg(long, global = true, requires = "ai")]
    pub scaffold: bool,
    #[arg(long, global = true, conflicts_with = "no_stream")]
    pub stream: bool,
    #[arg(long, global = true)]
    pub no_stream: bool,
}
#[derive(Subcommand)]
pub enum AiAction {
    /// Select a provider and configure limits. API credentials use hidden input.
    Setup(Setup),
    Status,
    Providers,
    Models,
    /// Send a small synthetic request without project files.
    Test,
    Usage,
    Config,
    Disable,
    History {
        #[command(subcommand)]
        action: Option<History>,
    },
}
#[derive(Subcommand)]
pub enum History {
    Clear,
}
#[derive(Args, Default)]
pub struct Setup {
    /// API base URL without credentials.
    #[arg(long)]
    pub endpoint: Option<String>,
    #[arg(long,value_parser=["cli","keyring","none"])]
    pub auth: Option<String>,
    /// Prompt securely for a new key.
    #[arg(long)]
    pub set_key: bool,
    #[arg(long)]
    pub timeout: Option<u64>,
    #[arg(long)]
    pub max_requests: Option<u32>,
    #[arg(long)]
    pub max_output: Option<u32>,
    #[arg(long)]
    pub max_retries: Option<u32>,
    #[arg(long)]
    pub session_budget: Option<u64>,
    /// User price per million input tokens.
    #[arg(long)]
    pub input_rate: Option<f64>,
    /// User price per million output tokens.
    #[arg(long)]
    pub output_rate: Option<f64>,
}

#[derive(Args)]
pub struct Run {
    /// Open the Command Center after readiness and leave the instance running on exit.
    #[arg(long,conflicts_with_all=["json","ephemeral","dry_run","detach","all","patch_only"])]
    pub ui: bool,
    /// Launch every independently runnable application in this workspace.
    #[arg(long,conflicts_with_all=["path","name","port","ephemeral"])]
    pub all: bool,
    #[command(flatten)]
    pub selection: Selection,
    /// Configure environment variables interactively.
    #[arg(long, conflicts_with = "json")]
    pub add_env: bool,
    /// Read runtime values from a local KEY=value file.
    #[arg(long)]
    pub env_file: Option<PathBuf>,
    /// Set the host loopback port.
    #[arg(long,value_parser=policy::port)]
    pub port: Option<u16>,
    /// Override the instance name.
    #[arg(long,value_parser=policy::name)]
    pub name: Option<String>,
    /// Set the memory limit, for example 512M or 2G.
    #[arg(long,value_parser=policy::memory)]
    pub memory: Option<u64>,
    /// Set the CPU limit from 0.1 to 8.
    #[arg(long,value_parser=policy::cpu)]
    pub cpu: Option<f64>,
    /// Open the local URL after readiness succeeds.
    #[arg(long, conflicts_with_all = ["dry_run","offline"])]
    pub open: bool,
    /// Return after startup. Leave the app running.
    #[arg(short,long,conflicts_with_all=["ephemeral","dry_run"])]
    pub detach: bool,
    /// Remove the foreground instance on exit.
    #[arg(long,conflicts_with_all=["dry_run","json"])]
    pub ephemeral: bool,
    /// Show a plan without Docker, installation or execution.
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long,value_parser=["postgres","postgresql","mysql","mariadb","mongodb"])]
    pub db: Option<String>,
    #[arg(long, requires = "db")]
    pub db_version: Option<String>,
    #[arg(long)]
    pub redis: bool,
    #[arg(long, requires = "redis")]
    pub redis_version: Option<String>,
    #[arg(long)]
    pub service: Vec<String>,
    #[arg(long)]
    pub auto_services: bool,
    #[arg(long,conflicts_with_all=["auto_services","service","db","redis","migrate"])]
    pub no_services: bool,
    #[arg(long, conflicts_with = "no_migrations")]
    pub migrate: bool,
    #[arg(long)]
    pub no_migrations: bool,
    /// Skip OS credential persistence. Docker still stores container environment.
    #[arg(long)]
    pub temporary_env: bool,
}
impl Run {
    pub fn request(self) -> Request {
        let mut explicit = self.service;
        if let Some(db) = self.db {
            explicit.push(self.db_version.map_or(db.clone(), |v| format!("{db}:{v}")));
        }
        if self.redis {
            explicit.push(
                self.redis_version
                    .map_or("redis".into(), |v| format!("redis:{v}")),
            );
        }
        Request {
            overrides: capsule_detect::Overrides {
                name: self.name,
                port: self.port,
                memory: self.memory,
                cpu: self.cpu,
            },
            add_env: self.add_env,
            all: self.all,
            env_file: self.env_file,
            services: capsule_core::services::Options {
                explicit,
                auto: self.auto_services,
                disabled: self.no_services,
                migrate: self.migrate,
                no_migrations: self.no_migrations,
            },
            temporary: self.temporary_env || self.ephemeral,
            mode: if self.dry_run {
                Mode::DryRun
            } else {
                Mode::Launch
            },
            ..self.selection.request()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supported_combinations() {
        for cmd in [
            "run . --port 8080 --memory 2G --cpu 2 --name preview --open -d -y",
            "run owner/project --branch feature/a --dry-run --json",
            "run . --env-file .env --add-env",
            "inspect . --path frontend",
            "ls",
            "rm test",
            "env add app NAME",
            "config path",
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("capsule").chain(cmd.split_whitespace()))
                    .is_ok(),
                "{cmd}"
            );
        }
    }
    #[test]
    fn rejects_conflicts() {
        for cmd in [
            "run . -d --ephemeral",
            "run . --open --dry-run",
            "run . --branch main --commit 1234567",
            "run . --memory 90T",
            "run . --port 0",
            "run . --cpu NaN",
            "run . -vq",
            "run . --add-env --json",
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("capsule").chain(cmd.split_whitespace()))
                    .is_err(),
                "{cmd}"
            );
        }
    }
}
