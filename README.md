<p align="center">
  <img src="assets/capsule-intro.gif" width="100%" alt="Capsule — From repository to running app in one command. cap run ." />
</p>

<p align="center">
  <a href="https://github.com/whydoyouseegit/Capsule/actions/workflows/ci.yml"><img src="https://github.com/whydoyouseegit/Capsule/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/whydoyouseegit/Capsule?color=d5fa45" alt="MIT license" /></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-2024-ffab62?logo=rust" alt="Rust 2024" /></a>
  <a href="https://github.com/whydoyouseegit/Capsule/stargazers"><img src="https://img.shields.io/github/stars/whydoyouseegit/Capsule?style=flat" alt="GitHub stars" /></a>
  <a href="https://github.com/whydoyouseegit/Capsule/commits"><img src="https://img.shields.io/github/last-commit/whydoyouseegit/Capsule" alt="Last commit" /></a>
</p>

<p align="center">
  <strong>Rust CLI &nbsp;·&nbsp; Docker &nbsp;·&nbsp; Optional AI</strong>
  <br><br>
  <a href="https://capsule.daxynpao.com/?lang=ru#docs/install">Русская инструкция</a> &nbsp; / &nbsp;
  <a href="#quick-start">Quick Start</a> &nbsp; / &nbsp;
  <a href="#installation">Installation</a> &nbsp; / &nbsp;
  <a href="#interface">Screenshots</a> &nbsp; / &nbsp;
  <a href="#capsule-intelligence">Intelligence</a> &nbsp; / &nbsp;
  <a href="#interactive-terminal">Terminal</a> &nbsp; / &nbsp;
  <a href="#cli-reference">CLI</a> &nbsp; / &nbsp;
  <a href="#documentation">Docs</a>
</p>

Capsule turns a local folder or a public GitHub repository into a Docker environment. It reads the project files, detects the runtime and services, and shows you the build and startup commands before running them.

**0.4.1 · Interactive Experience** brings project commands, launch progress and optional AI chat into one terminal session. You can inspect a local project without Docker, an account or an internet connection.

## Installation

**[Download cap.exe for Windows x64](https://github.com/whydoyouseegit/Capsule/releases/latest/download/cap.exe)** · [All platforms](https://github.com/whydoyouseegit/Capsule/releases/latest) · [SHA256SUMS](https://github.com/whydoyouseegit/Capsule/releases/latest/download/SHA256SUMS)

For a manual download, compare the output of `Get-FileHash .\cap.exe -Algorithm SHA256` with the `cap.exe` entry in `SHA256SUMS`. Open PowerShell in the download folder and type `.\cap.exe` to open Capsule. To install both `cap` and `capsule` for your user account, choose the command for your shell. The installers verify the archive checksum before extracting the binaries. You can [review both scripts](scripts) first.

**Windows PowerShell** · Installs to `%LOCALAPPDATA%\Capsule\bin` and adds it to your user PATH.

```powershell
iex (New-Object Net.WebClient).DownloadString('https://github.com/whydoyouseegit/Capsule/releases/latest/download/install.ps1')
```

**Linux and macOS** · Installs to `~/.local/bin`. If needed, run `export PATH="$HOME/.local/bin:$PATH"` in your shell.

```sh
curl -fsSL https://github.com/whydoyouseegit/Capsule/releases/latest/download/install.sh | sh
```

Run the same installer to update. To install in a separate directory, set `CAPSULE_INSTALL_DIR` to its absolute path. Both commands use the same local registry and settings.

| Platform | x64 | ARM64 |
| --- | --- | --- |
| Windows | [ZIP](https://github.com/whydoyouseegit/Capsule/releases/latest/download/capsule-windows-x86_64.zip) | — |
| macOS | [Intel](https://github.com/whydoyouseegit/Capsule/releases/latest/download/capsule-macos-x86_64.tar.gz) | [Apple silicon](https://github.com/whydoyouseegit/Capsule/releases/latest/download/capsule-macos-aarch64.tar.gz) |
| Linux | [x86_64](https://github.com/whydoyouseegit/Capsule/releases/latest/download/capsule-linux-x86_64.tar.gz) | [aarch64](https://github.com/whydoyouseegit/Capsule/releases/latest/download/capsule-linux-aarch64.tar.gz) |

## Quick Start

Run `cap --version` to verify installation, then `cap` to open the interactive terminal. Type `/exit` to get back to your shell. In a project folder, review the detected settings and start the app.

```sh
cap inspect .
cap run . --dry-run
cap run .
```

The first two commands work without Docker. Starting an app requires a running local Linux Docker engine. Use `cap doctor` to check your setup. [Try a small example from scratch](https://capsule.daxynpao.com/#docs/start).

<details>
<summary>Build from source and try the bundled example</summary>

Build both binaries with stable Rust, Cargo and a native C toolchain for SQLite.

```sh
git clone https://github.com/whydoyouseegit/Capsule.git
cd Capsule
cargo install --locked --path crates/capsule-cli
cap inspect ./examples/hello
cap run ./examples/hello --port 8080 -d
```

Open [localhost:8080](http://127.0.0.1:8080/) after the readiness check, then check the logs, stop and remove the instance.

```sh
cap status hello
cap logs hello
cap stop hello
cap remove hello
```

</details>

<details>
<summary>System requirements and platform setup</summary>

| Operation | Requirements |
| --- | --- |
| Build from source | Stable Rust with Edition 2024, Cargo and a native C toolchain for bundled SQLite |
| Command Center | Interactive terminal, at least 80 columns and 20 rows. Use [Windows Docker diagnostics](docs/docker-windows.md) for Desktop startup issues |
| Inspect local projects | The Capsule binary |
| Inspect public repositories | Git with HTTPS support |
| Launch | Local Linux Docker Engine 28+ with the Docker CLI, BuildKit and Buildx, access to the selected images |
| Save runtime values | Windows Credential Manager, macOS Keychain or Linux Secret Service |

For source builds on Windows, install the Visual Studio C++ build tools. Use Linux containers in Docker Desktop. For source builds on macOS, install the Command Line Tools. Linux builds with vendored D-Bus may need a C compiler, make and pkg-config. Docker Compose is an optional diagnostic check. Capsule reads a narrow Compose subset directly.

</details>

<details>
<summary>Binary names, shell conflicts and building without installation</summary>

Windows installs `cap.exe` and `capsule.exe`. Before upgrading, check `Get-Command cap -All` in PowerShell, `where cap` in CMD or `type -a cap` in Bash or Zsh. Cargo refuses to replace an unrelated binary. If a name conflicts, use `cargo install --locked --path crates/capsule-cli --root ./target/local` and invoke the binaries under `target/local/bin`. Capsule does not edit shell profiles.

Cargo installs into the Cargo bin directory. Add that directory to your shell's search path if necessary. To build without installing, run `cargo build --release --locked` and use `target/release/capsule` or `target\release\capsule.exe`.

</details>

## Interface

The animation and screenshots were captured in a Windows pseudoterminal. Dashboard, Applications, Services, Environment and mentions use synthetic saved projects. Docker was unavailable, so their live states are unknown. The running example is a Ratatui rendering fixture. Intelligence shows a local Ollama response to a test failure and the patch viewer shows a reverted proposal. Model suggestions need independent verification.

![Capsule Interactive Experience terminal session](assets/demo/session.svg)

<details>
<summary>Home, slash commands, navigation and appearance</summary>

<table>
  <tr>
    <td width="50%"><strong>Home</strong><br><a href="assets/screenshots/home.svg"><img src="assets/screenshots/home.svg" alt="Home" width="100%" /></a></td>
    <td width="50%"><strong>Slash commands</strong><br><a href="assets/screenshots/slash.svg"><img src="assets/screenshots/slash.svg" alt="Slash commands" width="100%" /></a></td>
  </tr>
  <tr>
    <td width="50%"><strong>Command palette</strong><br><a href="assets/screenshots/palette.svg"><img src="assets/screenshots/palette.svg" alt="Command palette" width="100%" /></a></td>
    <td width="50%"><strong>Settings</strong><br><a href="assets/screenshots/settings.svg"><img src="assets/screenshots/settings.svg" alt="Settings" width="100%" /></a></td>
  </tr>
  <tr>
    <td width="50%"><strong>Theme selector</strong><br><a href="assets/screenshots/themes.svg"><img src="assets/screenshots/themes.svg" alt="Theme selector" width="100%" /></a></td>
    <td width="50%"><strong>Icon preview</strong><br><a href="assets/screenshots/icons.svg"><img src="assets/screenshots/icons.svg" alt="Icon preview" width="100%" /></a></td>
  </tr>
</table>

</details>

<details>
<summary>Command Center, services, logs and Intelligence</summary>

<table>
  <tr>
    <td width="50%"><strong>Dashboard</strong><br><a href="assets/screenshots/dashboard.svg"><img src="assets/screenshots/dashboard.svg" alt="Dashboard" width="100%" /></a></td>
    <td width="50%"><strong>Applications</strong><br><a href="assets/screenshots/applications.svg"><img src="assets/screenshots/applications.svg" alt="Applications" width="100%" /></a></td>
  </tr>
  <tr>
    <td width="50%"><strong>Managed services</strong><br><a href="assets/screenshots/services.svg"><img src="assets/screenshots/services.svg" alt="Managed services" width="100%" /></a></td>
    <td width="50%"><strong>Resource monitor</strong><br><a href="assets/screenshots/resources.svg"><img src="assets/screenshots/resources.svg" alt="Resource monitor" width="100%" /></a></td>
  </tr>
  <tr>
    <td width="50%"><strong>Log viewer</strong><br><a href="assets/screenshots/logs.svg"><img src="assets/screenshots/logs.svg" alt="Log viewer" width="100%" /></a></td>
    <td width="50%"><strong>Environment editor</strong><br><a href="assets/screenshots/environment.svg"><img src="assets/screenshots/environment.svg" alt="Environment editor" width="100%" /></a></td>
  </tr>
  <tr>
    <td width="50%"><strong>Capsule Intelligence</strong><br><a href="assets/screenshots/intelligence.svg"><img src="assets/screenshots/intelligence.svg" alt="Capsule Intelligence" width="100%" /></a></td>
    <td width="50%"><strong>Patch viewer</strong><br><a href="assets/screenshots/patches.svg"><img src="assets/screenshots/patches.svg" alt="Patch viewer" width="100%" /></a></td>
  </tr>
</table>

</details>

<details>
<summary>Project mentions and running state · test fixtures</summary>

These two views use synthetic projects to exercise the renderer. They do not represent live Docker workloads.

<table>
  <tr>
    <td width="50%"><strong>Project mentions</strong><br><a href="assets/screenshots/mentions.svg"><img src="assets/screenshots/mentions.svg" alt="Project mentions" width="100%" /></a></td>
    <td width="50%"><strong>Running application</strong><br><a href="assets/screenshots/running.svg"><img src="assets/screenshots/running.svg" alt="Running application" width="100%" /></a></td>
  </tr>
</table>

</details>

## Features

- **Review a launch plan.** Inspect the stack, commands, ports, service evidence and missing values before running project code.
- **Run a project in Docker.** Build from a private snapshot with a generated Dockerfile or review an existing Dockerfile or supported Compose file.
- **Manage an instance.** Watch logs and resource use, stage environment edits, connect to services and run [isolated project tests](docs/project-tests.md).
- **Repeat a run.** Pin a Git revision, reuse a [cached snapshot](docs/cache.md) or inspect an offline copy. Query the local instance registry with `cap ls --json`.
- **Investigate a failure.** Start with local diagnostics. Optionally ask a model to explain the evidence and propose a [reversible patch](docs/patches.md).

## Supported frameworks

Capsule can prepare Node.js, Python and static HTTP applications. Other runtimes can use a reviewed Dockerfile.

<details>
<summary>Frameworks, package managers and launch requirements</summary>

| Project | Automatic plan |
| --- | --- |
| Node.js | npm, pnpm or Yarn, detected lock files, Node version hints, Express, Next.js and Vite |
| Python | requirements.txt or installable pyproject.toml, FastAPI with Uvicorn, Flask |
| Static HTML, CSS and JavaScript | Serve index.html with Python's development HTTP server |
| Dockerfile | Inspect base images, build steps, environment declarations and EXPOSE |
| Compose | One application plus a restricted set of managed image-only services. See [the supported subset](docs/operations.md) |
| Rust, Go, Java, PHP, .NET and Ruby | Detection only. Supply a supported Dockerfile for launch |

A package without an unambiguous entry point needs an interactive choice or explicit settings. Installable subprojects must be self-contained. Shared workspace dependencies outside the chosen path, Pipfile-only environments and automatic Poetry lock installation are outside this version's launch support.

</details>

## Managed services

Capsule can attach one database and one cache to an application. Service ports stay inside its Docker network. Service credentials and named volumes survive a restart. `--auto-services` selects unambiguous detections with High or Confirmed confidence. A `DATABASE_URL` alone leaves the database type unknown.

Try the [FastAPI example](examples/fastapi-postgres) with a private PostgreSQL database.

```sh
cap inspect ./examples/fastapi-postgres
cap run ./examples/fastapi-postgres --db postgres -d
cap services fastapi-postgres
cap service connect fastapi-postgres postgres
cap restart fastapi-postgres
cap remove fastapi-postgres
```

The example queries the current database and role at `/`. Removal retains the database volume. Use `cap remove fastapi-postgres --purge-data` instead when discarding a test database and review the volume names in the confirmation.

<details>
<summary>Service versions, connection variables and storage</summary>

| Provider | Versions, default first | Internal port | Default variable | Persistent data path |
| --- | --- | --- | --- | --- |
| PostgreSQL | 17, 16, 15 | 5432 | DATABASE_URL | /var/lib/postgresql/data |
| Redis | 7, 7.4 | 6379 | REDIS_URL | /data |
| MySQL | 8.4, 8.0 | 3306 | MYSQL_URL | /var/lib/mysql |
| MariaDB | 11.4, 10.11 | 3306 | MARIADB_URL | /var/lib/mysql |
| MongoDB | 8.0, 7.0 | 27017 | MONGODB_URI | /data/db |
| Valkey | 8, 7.2 | 6379 | VALKEY_URL | /data |

[Earlier Docker checks](docs/validation.md#live-checks-during-development) exercised PostgreSQL, Redis, MySQL, MariaDB and Valkey. MongoDB remains experimental. See [managed services](docs/services.md) for role permissions, volume recovery and Compose restrictions. Retained volumes require manual recovery. A new deployment with the same name receives a fresh identity.

</details>

## Capsule Intelligence

Project detection and container management work without a model. Start with `cap diagnose webguard` or run `cap analyze .` before enabling AI. For AI-assisted debugging, configure a provider and review the filtered context before sharing it.

```sh
cap ai setup
cap analyze . --show-context
cap ask webguard "Which files configure the database connection?"
cap patches webguard
```

Capsule stages proposed changes in a separate working copy. Review the diff, test the build and verify readiness before exporting a patch. [End-to-end recovery](docs/automatic-recovery.md) is still under test.

<details>
<summary>Provider selection, context and recovery limits</summary>

Choose [Ollama](docs/ollama.md) or LM Studio for local-only inference. To use an existing [Codex CLI](docs/codex.md) login, run `cap ai setup --provider codex`. Inspect the context preview before sharing anything with an external provider. Credentials for direct API access use the OS vault. Review [context selection](docs/context.md) and [privacy](docs/privacy.md).

The [provider matrix](docs/ai-providers.md) also covers Claude Code, OpenAI-compatible endpoints and the OpenAI, Anthropic and Gemini APIs. Check your model's availability, permissions and billing terms before sending a request.

```sh
cap inspect . --ai --show-context
cap run . --ai --auto-fix --max-attempts 3
cap diagnose webguard
cap ask webguard "Why is the database unavailable?"
cap fix webguard --patch-only
cap patches webguard
cap ai disable
```

Only try automatic recovery on reviewed projects with disposable credentials. The [0.4.0 rollback record](docs/validation-0.4.md#local-model-and-rollback) documents a real local proposal and explains which checks were blocked by Docker.

</details>

## Interactive Terminal

Run `cap` or `capsule` in an interactive terminal. Type `/` to browse commands or `@` to mention a project. Try `/inspect ./examples/hello`, then `/run ./examples/hello` to review the launch plan. Ask a project question in the same input field once a provider is configured.

```sh
cap ui --screen dashboard
capsule tui --screen applications --theme midnight
cap run ./examples/hello --ui
cap --classic
```

Press **Ctrl+P** for the command palette, **Ctrl+R** for command history or **?** in an empty input for shortcuts. Use `/exit` to leave the session. Closing the terminal interface leaves deployed applications running. CI and redirected output skip automatic interactive startup.

<details>
<summary>Appearance, startup preferences and shortcuts</summary>

Use `/theme` to preview a palette. The default **Capsule Native** theme uses graphite surfaces, lime highlights and orange accents. In `/settings`, choose the startup screen, restore the classic guide for no-argument startup, change the density or hide the mascot.

```sh
cap theme list
cap theme preview
cap config icons
cap config icons unicode
```

Icon modes are `auto`, `nerd`, `unicode`, `ascii` and `none`. A Nerd Font is optional. For a simpler terminal, use `cap ui --no-animation --no-mouse`. See the [terminal guide](docs/tui.md), [shortcuts](docs/keyboard-shortcuts.md), [themes](docs/themes.md) and [compatibility notes](docs/terminal-compatibility.md).

</details>

## CLI Reference

Run `cap --help` to list commands and `cap run --help` to explore launch options. These examples assume an instance named `webguard`.

| Task | Command |
| --- | --- |
| Check Docker, Git and local storage | `cap doctor` |
| List applications | `cap ls` |
| Inspect managed services | `cap services webguard` |
| Follow application logs | `cap ui webguard --screen logs` |
| Check environment variables | `cap env validate webguard` |
| Restart the application | `cap restart webguard` |
| Stop the application and its services | `cap stop webguard` |

<details>
<summary>All command groups</summary>

| Command | Behavior |
| --- | --- |
| `cap`, `capsule` | Open the interactive session in a terminal, or show the quick guide in non-interactive use |
| `--classic`, `--help`, `--version` | Display the quick guide, full help or version |
| `ui [instance]`, `tui [instance]` | Open [Command Center](docs/tui.md) with optional `--screen`, `--theme`, `--no-animation` and `--no-mouse` |
| `theme list/current/set/preview/path` | Select a built-in or local TOML palette |
| `test <instance>` | Review with `--list`, run once or use `--watch` on a local project |
| `inspect <source>` | Report stack, commands, ports, services, variables, warnings and rule confidence |
| `run <source>` | Review a plan, launch and wait for Ctrl+C |
| `list`, `ls` | Show instances. Unreachable Docker produces an unknown state |
| `start <name>`, `stop <name>`, `restart <name>` | Operate on the stored container IDs |
| `status <name>`, `stats` | Inspect an instance or query live resource use |
| `logs <name>` | Read up to 200 recent application log lines with value redaction |
| `shell <name>` | Open an interactive /bin/sh as UID 1000, if present |
| `remove <name>`, `rm <name>` | Delete the named deployment, its generated image tag and saved variables. Volumes are preserved |
| `env list <name>`, `env check <name>` | Show metadata or verify values against the container |
| `env add <name> <key>`, `env edit <name>`, `env remove <name> <key>` | Update values by replacing the container |
| `config`, `config path` | Show built-in defaults and the application data directory |
| `config icons [mode]` | Check or select the icon set |
| `init [--path <dir>]` | Generate capsule.yaml in the local project. Existing files require interactive approval |
| `services [name]`, `service list [name]` | List live [managed services](docs/services.md) |
| `service <action> <name> <service>` | status, start, stop, restart, logs, shell, connect, add or remove |
| `env generate <name> <key>`, `env validate <name>`, `env sources <name>` | Generate a local secret, check the container or inspect sources |
| `migrate <name>`, `migrate status <name>` | Confirm a [migration](docs/migrations.md) or inspect the last attempt |
| `cache [info\|list\|size\|prune\|clean]` | Inspect and maintain the [repository cache](docs/cache.md) |
| `completions <shell>`, `explain <code>` | Generate PowerShell, Fish, Zsh or Bash completions and look up errors |
| `ai`, `ai setup/status/providers/models/test/config/usage/disable/history` | Select and inspect inference settings, usage and history |
| `analyze`, `explain-project`, `ask`, `chat`, `diagnose` | Review local facts, discuss an instance and investigate failures |
| `fix`, `patches`, `patch show/apply/verify/reject/revert/export` | Review and test isolated changes |
| `doctor` | Check system tools, disk, Docker, SQLite and OS credentials |

</details>

<details>
<summary>Source selection, launch flags and JSON output</summary>

Existing paths take precedence over GitHub shorthand. Use `./owner/name` to require a local directory. GitHub accepts `owner/name`, `github.com/owner/name` and HTTPS URLs with or without a trailing `.git`. Local snapshots include working-tree changes. The reported local SHA identifies HEAD when available. It excludes uncommitted changes.

| Options | Effect |
| --- | --- |
| `--ui` | Open Applications after readiness. Compatible with `--ai` and `--ai --auto-fix` |
| `--path <dir>` | Choose one self-contained project. Files outside it stay out of the build context |
| `--branch <ref>`, `--commit <sha>` | Select one GitHub revision. Also available on inspect, along with `--path` |
| `--name <name>`, `--port <port>` | Override the instance name and host port. Use `start.port` for the container port |
| `--memory <size>`, `--cpu <number>` | Override the application limits. Memory accepts 64M through 16G, CPU accepts 0.1 through 8 |
| `--add-env`, `--env-file <path>`, `--temporary-env` | Edit variables, import values, or skip saving to the OS vault |
| `--open` | Open the local URL after readiness succeeds |
| `--detach`, `-d` | Return after readiness. An attached launch stops on Ctrl+C |
| `--ephemeral` | Remove the foreground instance when it exits. Incompatible with detached and JSON launches |
| `--dry-run` | Analyze a temporary snapshot without Docker, installing dependencies or running project code |
| `--db TYPE`, `--db-version VERSION`, `--redis`, `--redis-version VERSION` | Request managed services |
| `--service TYPE:VERSION` | Repeat to request a database and a cache |
| `--auto-services`, `--no-services` | Provision unambiguous high-confidence dependencies or disable provisioning |
| `--migrate`, `--no-migrations` | Authorize migrations against a managed database or skip them |
| `--all` | Run independently buildable workspace applications with distinct names |
| `--fresh`, `--offline` | Refresh source and analysis or require cached sources and local images |
| `--output compact\|detailed\|minimal` | Set terminal detail. Compact is the default |
| `--no-cache` | Disable Docker layer reuse and refresh build bases |
| `--yes`, `-y` | Confirm a reviewed launch in automation. Policies and required inputs remain enforced |
| `--json` | Emit one JSON document, disable prompts and detach successful launches. Supply `--yes` for launch |
| `--verbose`, `-v`, `--quiet`, `-q` | Print all stage timings or suppress decorative output |
| `--no-color` | Disable ANSI styling. `NO_COLOR` and `CAPSULE_ASCII` are also supported |

Automations can read `ok`, `result`, `error` and `stages`. Inspection can succeed with `project.runnable=false`. A launch additionally checks required values and local resources. Stage durations are measured in milliseconds. Errors include a stable code, stage, message and suggested action. See [exit codes](docs/operations.md).

</details>

## Configuration

Run `cap init` in the project directory for a version 1 starter. [Version 2](docs/configuration.md) adds services, bindings, health checks and migrations. CLI values take precedence over `capsule.yaml`, then detection rules and defaults. Safety limits apply in every case. See the [editor schema](docs/capsule.schema.json).

<details>
<summary>Version 2 · Next.js with managed PostgreSQL</summary>

The [Next.js example](examples/nextjs-postgres) binds a variable to a managed service without putting its password in YAML.

```yaml
version: 2
name: nextjs-postgres
runtime:
  language: node
  version: "24"
services:
  postgres:
    version: "17"
    database: demo
    persistent: true
environment:
  DATABASE_URL:
    from: services.postgres.url
healthcheck:
  path: /
  timeout: 90
```

</details>

<details>
<summary>Version 1 · Node.js with a build step and runtime variables</summary>

```yaml
version: 1
name: example-app
runtime:
  language: node
  version: "22"
  packageManager: npm
build:
  install: npm ci
  command: npm run build
start:
  command: npm start
  port: 3000
environment:
  OPENAI_API_KEY:
    required: true
    secret: true
  JWT_SECRET:
    generate: true
    secret: true
  DEBUG:
    default: "false"
resources:
  memory: 1G
  cpu: 1
```

Commands use simple executable arguments. Put complex logic in a project script that runs inside the image. Never place credentials in these fields. The example assumes a package lock and matching scripts.

</details>

<details>
<summary>Environment discovery, imports and secret storage</summary>

Capsule scans `.env.example`, `.env.sample`, `.env.template`, JavaScript and Python access patterns, Dockerfile `ENV`, Compose environment entries and `capsule.yaml`. The scanner uses static rules. Dynamic lookups and application-specific defaults may need manual review. A bare `DATABASE_URL` leaves the database type open. Only a selected managed service can supply generated connection details. See [environment handling](docs/environment.md).

- Real `.env` files are never imported implicitly. Pass a UTF-8 file of `KEY=value` entries with `--env-file`. Single-line quoted values are supported. Duplicate keys fail. Shell expansion and command substitution are disabled.
- Use `--add-env` to review sources and edit values. Use the arrow keys, Enter, G for supported signing secrets, D to clear a value and Escape to cancel. Choose **Save and continue** to finish.
- Runtime values are visible to the application and Docker administrators. Capsule stores values in the OS vault and keeps only metadata in SQLite. `--temporary-env` skips the vault. The values still live in Docker until the container is removed.
- Environment edits recreate the application and reset its writable layer. Running instances undergo a new readiness check. Capsule attempts to restart the previous container if replacement fails.
- Browser bundlers may need build-time variables. Capsule does not inject runtime credentials into builds. Never put secrets in frontend variables.

</details>

## Security and Privacy

Read [SECURITY.md](SECURITY.md) before running unfamiliar code. The app uses an internal Docker bridge, a non-root identity, no added capabilities and bounded CPU, RAM and process counts. A separate TCP relay publishes a single IPv4 loopback port. Builds can use outbound networking. Docker isolation has limits. Review dependency scripts, base images, network needs and requested variables first.

Use disposable local credentials. The application and Docker administrators can read its runtime values. Review the [security model](docs/security-model.md) and [AI privacy controls](docs/privacy.md). Automatic redaction can miss sensitive data. Check every context preview before sharing project files or logs with a provider.

## Architecture

The Cargo workspace separates the terminal and command-line adapters from the reusable pipeline. Both interfaces call the same Rust libraries.

<details>
<summary>Workspace crates and responsibilities</summary>

| Crate | Responsibility |
| --- | --- |
| [capsule-cli](crates/capsule-cli) | Command parsing, process lifecycle, exit codes and JSON |
| [capsule-tui](crates/capsule-tui) | Ratatui screens, input, event loop and cancelable tasks over the workspace libraries |
| [capsule-terminal](crates/capsule-terminal) | Prompts, progress, tables and human-readable plans |
| [capsule-core](crates/capsule-core) | Pipeline, source snapshots, Git, instance registry, vault, doctor and lifecycle operations |
| [capsule-detect](crates/capsule-detect) | Manifest and environment analysis, configuration, policy-aware Dockerfile generation |
| [capsule-runtime](crates/capsule-runtime) | Bollard API, Docker CLI builds, restricted deployment and HTTP readiness |
| [capsule-services](crates/capsule-services) | Provider definitions, credentials mapping, dependency evidence and migration rules |
| [capsule-ai](crates/capsule-ai) | Provider transports, request budgets, diagnostic rules and local usage ledger |
| [capsule-context](crates/capsule-context) | Source selection, ignore rules, index and redaction |
| [capsule-patches](crates/capsule-patches) | Structured proposals, diff validation, private workspaces and rollback |
| [capsule-security](crates/capsule-security) | Input validation, limits, path policy, exclusions and redaction |

</details>

## Documentation

- **Getting started** · [Command guide](docs/cli.md) · [Interactive terminal](docs/tui.md) · [Keyboard shortcuts](docs/keyboard-shortcuts.md) · [Resource monitoring](docs/resource-monitoring.md)
- **Projects** · [Configuration](docs/configuration.md) · [Services](docs/services.md) · [Environment](docs/environment.md) · [Migrations](docs/migrations.md) · [Cache](docs/cache.md) · [Tests](docs/project-tests.md)
- **Intelligence** · [Overview](docs/intelligence.md) · [Providers](docs/ai-providers.md) · [Context](docs/context.md) · [Patches](docs/patches.md) · [Automatic recovery](docs/automatic-recovery.md)
- **Help** · [Troubleshooting](docs/troubleshooting.md) · [Docker on Windows](docs/docker-windows.md) · [AI troubleshooting](docs/ai-troubleshooting.md) · [Exit codes](docs/operations.md)
- **Validation records** · [0.4.0](docs/validation-0.4.md) · [0.3.0](docs/validation-0.3.md) · [0.2.0](docs/validation.md)

<details>
<summary>Troubleshooting common launch errors</summary>

| Symptom | Action |
| --- | --- |
| Docker is unavailable | Run `capsule doctor`, start a local Linux engine and check the active Docker context |
| Multiple applications | Inspect again with `--path` |
| Port unavailable | Pass a different `--port` or stop its current owner |
| Credentials unavailable | Unlock the credential store or use `--temporary-env` |
| HTTP readiness timeout | Bind to `0.0.0.0` inside the container on `start.port`. `GET /` must return a non-5xx HTTP response |
| Unsupported Compose field | Review the allowed options and provide a standalone service or Dockerfile |

</details>

## Roadmap

Further work includes stronger sandboxing, volume reattachment, service backups, shared workspace builds and private repository support. AI integrations remain optional.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for build checks, fixtures and the separate live Docker suite.

## License

[MIT](LICENSE)

<p align="center">
  <img src="assets/capsule.webp" width="92" alt="" /><br>
  Built by <a href="https://github.com/whydoyouseegit">@whydoyouseegit</a>
</p>
