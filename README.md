<p align="center">
  <img src="assets/banner.webp" width="100%" alt="Capsule — From repository to running app in one command. cap run ." />
</p>

<p align="center">
  <strong>Rust CLI &nbsp;·&nbsp; Docker &nbsp;·&nbsp; Optional AI</strong>
  <br><br>
  <a href="#try-a-repository">Example</a> &nbsp; / &nbsp;
  <a href="#command-center">Command Center</a> &nbsp; / &nbsp;
  <a href="#ai-assisted-debugging">AI diagnostics</a> &nbsp; / &nbsp;
  <a href="LICENSE">MIT license</a>
</p>

Capsule turns a local folder or a public GitHub repository into a Docker environment. It reads the project files, detects the runtime and services, and shows you the build and startup commands before running them.

> **Development preview · 0.4.0**  
> The CLI is in local testing. The commands below illustrate the development build. Source and installation packages are pending publication.

## Try a repository

Suppose you want to run [WebGuard](https://github.com/whydoyouseegit/WEBGUARD), a Next.js app backed by PostgreSQL. Start by checking what it needs.

```sh
cap inspect whydoyouseegit/WEBGUARD
cap run whydoyouseegit/WEBGUARD --dry-run --auto-services
```

At commit `148b17f`, Capsule detected Node.js 24, npm, PostgreSQL and three required secrets. Two are database connection strings. The third is a session secret.

With a Linux Docker Engine running, request a local database and configure missing values interactively.

```sh
cap run whydoyouseegit/WEBGUARD --db postgres --add-env --ui
```

Review the plan and the migration target before approving them. For a project already on disk, use `cap run .`.

## Command Center

Open `cap ui` to manage applications, databases, logs and environment variables in the terminal. Press **Ctrl+P** for the command palette or **?** for shortcuts.

| Task | Command |
| --- | --- |
| Check Docker, Git and local storage | `cap doctor` |
| List applications | `cap ls` |
| Inspect managed services | `cap services webguard` |
| Follow application logs | `cap logs webguard -f` |
| Check environment variables | `cap env validate webguard` |
| Restart the application | `cap restart webguard` |
| Stop the application and its services | `cap stop webguard` |

## AI-assisted debugging

Project detection and container management work without a model. For help with a failed build, configure a provider such as Codex CLI or Ollama and review the context before sharing it.

```sh
cap ai setup
cap analyze . --show-context
cap ask webguard "Which files configure the database connection?"
cap patches webguard
```

Capsule stages proposed changes in a separate working copy. Review the diff and verify the build before bringing changes back to your repository. End-to-end recovery is still under test.

## Scope and safeguards

- **Applications** — Node.js, Python, static sites, Dockerfiles and a limited subset of Compose. Detection alone does not guarantee a successful build.
- **Services** — PostgreSQL, Redis, MySQL, MariaDB and Valkey have been exercised in earlier builds. MongoDB support is experimental.
- **Isolation** — Review unfamiliar repositories before running them. Build steps can use the network, and applications can read the credentials you supply. Use disposable local credentials.
- **Privacy** — Inspect the context before sending it to a provider. Automatic redaction can miss sensitive data.

<p align="center">
  <img src="assets/capsule.webp" width="92" alt="" /><br>
  Built by <a href="https://github.com/whydoyouseegit">@whydoyouseegit</a>
</p>
