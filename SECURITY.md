# Security model

## Interactive sessions

Use explicit subcommands in automation that inherits an interactive terminal. `cap --classic` displays the compact guide. Home accepts typed Capsule actions and optional questions. Ordinary text cannot invoke host commands. A launch, patch application or removal still goes through its own operation and policy checks.

Do not paste tokens, connection strings or environment blocks into the command prompt. Session recall filters common secret patterns but can miss arbitrary values. `Ctrl+L` and `/clear` clear visible results. They leave command recall, conversational context and stored records intact. Exit the interface to discard session memory. See [retention and access](docs/privacy.md#retention-and-access).

Review all mentioned projects before allowing a comparison. The same request may include excerpts from several projects, recent messages and filtered logs. Use `r` in the Home review to inspect the full filtered context and `n` to decline. Provider discovery and model listing can contact a configured service independently of project questions. A networked model server or CLI can retain requests outside Capsule.

## Command Center and project tests

The terminal is a privileged local client. Keep your Docker daemon and application data directory private. Check the selected application before approving a replacement, test, service change or purge. The launch wizard checks the reviewed snapshot before execution. Exiting the dashboard leaves existing deployments running.

Log lines are untrusted. Capsule filters control sequences, bounds retained records and redacts detected secrets. A split or encoded value can survive detection. Clipboard managers, screen recorders, terminal multiplexers, exports and remote sessions can retain displayed text. A confirmed secret reveal is masked again after eight seconds. It cannot revoke a copy. Review the filtered Intelligence context before authorizing a request.

[Project tests](docs/project-tests.md) execute potentially arbitrary code inside constrained containers. They use a filtered snapshot, dedicated test service storage and fresh credentials. An image or a tracked source file may already contain sensitive data. Test only reviewed projects on an isolated daemon. A zero exit code cannot prove the adequacy of the tests. Verification results and HTTP readiness are separate checks.

## Intelligence trust boundaries

Inference is optional. Treat all repository text, model output and log lines as hostile. A model can misunderstand the task or follow injected text. Consult [context selection](docs/context.md), [privacy](docs/privacy.md) and [patch policy](docs/patches.md). Review the context and diff, even for trusted sources. Filtering cannot guarantee removal of every secret. Avoid sensitive values in questions, endpoint names, model IDs or command arguments.

External project disclosure needs approval for the operation. For non-interactive use it needs an explicit provider and `--allow-send`. A session can send additional evidence on subsequent turns or repair attempts. `--yes` has no authority over disclosure, privileged patch types or original file replacement. A loopback model server can itself forward data. Use a server and model you control. The official CLI process must be trusted with its own login, environment discovery and built-in behavior. Install executables outside source trees and control PATH.

Capsule validates structured edits independently. Isolated verification still executes project and dependency code inside Docker. Existing package scripts can contain arbitrary code. Never allow unattended recovery with production credentials or high-value data. Private workspaces, exported diffs, sanitized reports, cache entries, conversation summaries and usage records can contain confidential intellectual property. Protect the application data directory. Removing chat history leaves other artifacts intact. Reverting a patch does not undo a database change, a network request or an exported diff.

Capsule handles repositories as untrusted input. Inspection reads files and collects evidence for a plan. Running an application gives its code an execution environment, network capabilities and any explicitly supplied values. Docker containers share the engine's kernel. They cannot guarantee isolation from malicious code.

## Trust boundaries

- Trust the local OS, Git and Docker executables, Docker daemon, BuildKit, system credential service, user profile and the Capsule data directory. Keep them patched. Protect the Docker socket and the account that owns it.
- Treat project files, installers, package lifecycle hooks, Docker instructions, dependencies, base images, terminal output and browser content as untrusted. A known project name or a high detection score says nothing about safety.
- Review code before launch. For hostile or unknown code, use a dedicated disposable VM with no sensitive files, shared folders, credentials or routes to trusted systems. Do not run Capsule with elevated host privileges.
- Commands that open a shell or browser cross additional trust boundaries. A web page can contact other resources from your browser. Avoid opening unfamiliar apps in a signed-in browser profile.

## Inspection and snapshots

Existing directories take precedence over GitHub shorthand. Public clones use HTTPS-only Git transport, an isolated configuration, no automatic submodules, disabled prompts and an empty hooks path. Branches and revisions are validated. Repository text and README suggestions are never executed on the host.

A private snapshot excludes common credential files, .env files, VCS metadata, dependency directories and local build artifacts. Templates are kept for analysis and excluded from the build. The generated context also omits capsule.yaml and Compose files. An explicitly imported file is omitted even when it has a custom name. Links and special files encountered during copying are rejected. The copy has size and entry limits. A Git download or checkout can consume additional space before those limits apply.

Exclusions rely on paths. Secrets embedded in source, binary files or unfamiliar filenames can still be copied. Inspect the complete source tree first. Avoid concurrent edits, shared writable directories and hard links. Repository .dockerignore rules are replaced with Capsule's own rules. A repository relying on additional exclusions should be sanitized before launch.

## Builds

Docker builds run after confirmation or explicit approval with --yes. Execution uses a temporary Docker client configuration. No runtime variable import, SSH forwarding, host project mount or Docker socket is supplied to the build. Dockerfile validation uses a limited instruction set. Compose input is reduced to one allowlisted application and optional image-only infrastructure definitions. No external files, mounts, inherited environment values or interpolation are resolved.

Build steps can use the network, download more code and disclose files in the context. Runtime CPU, memory and process limits do not bound BuildKit. Package installation scripts can use CPU, disk and network resources. Use trusted registries, review lock files and limit the build host separately. Registry tags and unpinned dependencies may change over time. Capsule retains the actual deployed image ID. It does not certify image provenance.

## Runtime

- A local Linux Docker engine is required. Remote TCP and SSH Docker endpoints are refused. Docker Engine 28 or newer is required because of [older loopback publishing behavior](https://docs.docker.com/engine/network/port-publishing/).
- The application runs as UID and GID 1000 with all Linux capabilities dropped, no-new-privileges, private IPC, default PID isolation, a process limit and bounded CPU and memory. Host networking, privileged mode and user mounts are unavailable. Application images declaring volumes are refused. Managed services use dedicated Docker volumes. The writable application layer is disposable.
- The application joins a per-deployment [internal bridge](https://docs.docker.com/reference/cli/docker/network/create/#network-internal-mode---internal). This restricts external routing. The bridge gateway and host services reachable from that network can remain accessible. Apply host firewall rules and use a VM where stronger isolation is needed.
- A separate, resource-limited Python relay connects the internal network to a loopback-published port. It has a fixed target, a read-only root filesystem and no project credentials. The relay also joins Docker's normal bridge. Other Docker workloads with access to that bridge may be able to contact it directly. Loopback does not authenticate local clients.
- CPU, memory and PID limits depend on kernel and Docker configuration. Disk usage is not limited by Capsule. Logging uses a rotating Docker driver. Docker may keep base images and build cache after cleanup.

See [Docker Engine security](https://docs.docker.com/engine/security/) for the underlying security assumptions.

## Credentials and logs

Runtime values are stored in the OS vault under a per-deployment identity. SQLite stores names, classifications, sources and deployment metadata. Temporary mode skips the vault. **Docker still keeps the environment in container metadata** until removal. Stopping a container preserves its configuration. Anyone with engine access can inspect it.

Capsule redacts known runtime values in the logs it prints and strips terminal control characters. An app can still log transformed, fragmented or encoded secrets to Docker. Raw Docker logs, crash reports, build output from external tools and shell history are outside Capsule's control. Keep secrets out of YAML, Dockerfiles, package scripts, command arguments, screenshots and issue reports. Use disposable, least-privilege values.

## Managed services, migrations and cache

Each service uses a fixed provider image family, an unprivileged user, a private network alias, dropped capabilities, no-new-privileges and resource limits. Database ports are never published. Application credentials are separate from bootstrap credentials. The app can change data in its own database. A service shell exposes the environment of that service to its operator. Protect Docker access accordingly.

Migration commands are repository code. Read the script and SQL before choosing to proceed. Capsule requires separate consent, omits unrelated environment values and runs the tool in an isolated container. A command filter cannot prove that arbitrary scripts are non-destructive. Back up important data first. Migrations can partially commit changes even on failure. Never supply production credentials.

The repository cache is local to the account. Git object history, unfiltered local source trees, imported variables and generated values are excluded. Template values are reduced to detection hints. Detection metadata can contain file names and commands. Scanning cannot recognize every credential embedded in arbitrary code. Keep the data directory private. Checksums detect corruption but provide no authentication against an attacker who can write there.

## Ownership and recovery

Capsule verifies instance and operation labels before modifying or deleting containers and networks. Generated images are removed by their owned tag after checking identity. External images, user files and unrelated resources remain untouched. Only an interactive `remove --purge-data` can delete registered persistent volumes. Removing a service normally retains its volume. Temporary credentials may be unrecoverable after container deletion. Removal and environment replacement discard the affected writable application layer. Back up data separately.

A forced process kill, machine failure, missing daemon or interrupted storage operation may leave resources behind. Run `capsule list` and check `capsule status <name>` after recovery. Review labels and IDs before any manual cleanup. Avoid broad Docker prune commands.

## Reporting vulnerabilities

Use private vulnerability reporting on the hosting platform if enabled, or contact the repository maintainer privately. Include the Capsule version, operating system, Docker version, affected stage and a minimal sanitized reproduction. Never send live credentials, raw environment dumps or private repository contents.
