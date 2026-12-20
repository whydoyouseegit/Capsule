# Interactive sessions

Run `cap` or `capsule` in an interactive terminal. A new installation opens **Home** with a prompt at the bottom, your working directory, Docker and AI status, and up to five recent projects. An empty workspace shows three ways to get started. The directory is a starting point for local paths. Opening Home never sends it to a model.

```sh
cap
cap --classic
cap ui --screen home
cap ui --screen dashboard
cap ui shop --screen services
cap tui shop --screen logs --no-animation
cap ui --screen settings --no-mouse
```

`cap --classic` prints the compact guide. To make that permanent, open `/settings` and toggle **No-argument startup**. **Startup screen** controls which page the interactive interface opens. Existing preferences still apply. Use `cap ui` or its alias `cap tui` to open the interface explicitly.

Automatic startup requires a terminal on both input and output. CI, redirection and JSON mode skip it. Use explicit commands in scripts, particularly when a script inherits a terminal. Try `cap ls --json` and `cap status shop --json`.

## Try a local project

From the Capsule checkout, enter these commands one at a time in Home.

```text
/inspect ./examples/hello
/analyze ./examples/hello
/run ./examples/hello
```

Inspection and analysis use local rules. Analysis adds service evidence, environment requirements and network details. A launch shows the reviewed plan. Press `e` to configure services, variables or resources, `y` to launch, or `n` to cancel. A successful launch shows the local URL and actions for the application. Exit the session with `/exit`. Deployed applications continue to run.

Enter `/` to search commands. Type `/lo` and use the arrows and `Tab` to complete a command. Enter can select a target or submit a complete command. Use `Esc` to close suggestions. The prompt accepts Capsule commands and AI questions. It has no shell evaluation.

| Commands | Behavior |
| --- | --- |
| `/inspect SOURCE`, `/analyze SOURCE`, `/run SOURCE` | Analyze or review a launch. Append `--path SUBDIRECTORY` to target a subproject. Bare `/run` opens the wizard. |
| `/projects`, `/dashboard`, `/services`, `/monitor` | Open applications, the summary, managed services or resource graphs. |
| `/logs`, `/env`, `/patches` | Open the log viewer, environment editor or patch viewer. |
| `/start`, `/stop`, `/restart`, `/remove` | Request lifecycle actions on an existing instance. Removal retains persistent volumes. |
| `/open`, `/shell`, `/test`, `/diagnose` | Open a running app, enter its shell, review available tests or run diagnostics. |
| `/doctor`, `/cache` | Check system health or review cached repositories. |
| `/ai`, `/provider`, `/model`, `/usage` | Inspect settings, switch a session provider or model, or view recorded usage. |
| `/chat NAME`, `/context`, `/fix NAME` | Select a project for questions, inspect the last context summary or request a patch proposal. |
| `/theme`, `/settings`, `/menu` | Preview a palette, change preferences or open the command palette. |
| `/history`, `/clear`, `/help`, `/exit` | Review session inputs, clear the visible transcript, view commands or leave the session. |

Use explicit names such as `/logs shop` or `/stop shop` to avoid acting on a previous selection. Use the normal CLI for other launch flags. Scroll results with `PgUp` and `PgDn`, collapse or expand details with `Ctrl+O`, and copy the last result with `Ctrl+Y`. When available, `Ctrl+T` retries the last repeatable command. Review the plan again before a launch.

## Ask about a project

Run `/ai setup` if you want to enable inference. Type `@` to choose a saved project. A question with several mentions asks for a comparison in one request. For example, with two instances named `shop` and `api`, enter `@shop @api Which services do these apps share?` Repeat both mentions on follow-up comparisons. A question without mentions uses the selected project, if any.

The review shows the destination, context size, file names and excerpts. Press `r` for the full filtered context, then `y` to send or `n` to cancel. Check all projects before approving a comparison. The shared budget covers at most eight projects. Evidence can include recent logs when asked. `/fix` targets a single project and can record a proposal for separate review in Patches. It cannot apply changes.

The `/model` picker can contact the selected model service to retrieve IDs. For CLI providers use `/model ID` or the provider default. Session overrides leave saved provider settings intact. See [privacy](privacy.md) before sharing project context.

## Command Center

Use `Ctrl+P` for the command palette. From a management screen, press a number to switch screens or `0` to return to Home. On Home, digits enter text. With Docker offline you can still review saved applications, settings, diagnostics, AI history and patch metadata. Runtime actions require a reachable engine.

| Screen | What you can do |
| --- | --- |
| 1 Dashboard | Check host load and application status. Start a launch with `n`. |
| 2 Applications | Choose an instance, inspect its details, start or stop containers, open logs and discover project tests. |
| 3 Services | Inspect private endpoints and bindings. Connect to a client inside the service, manage a service or add one to a project. |
| 4 Resources | Browse available host, application and service samples. Change the time window with `+` or `-`. |
| 5 Logs | Follow Docker streams, filter by service, level or text, and send selected redacted lines to a draft question. |
| 6 Environment | Stage changes, validate and review the masked replacement plan. |
| 7 Intelligence | Ask a project question, investigate a saved launch failure or request configuration advice. |
| 8 Patches | Review changes and test an isolated copy. |
| 9 Settings | Adjust appearance, Docker defaults, cache policy, privacy and optional AI preferences. |

## Launch and manage an application

1. On Dashboard or Applications press `n`. Enter a local path or GitHub source, or choose a recent source. A cached revision may be opened offline.
2. Select a subproject if asked. Review the name, ports and limits. Leave AI off for a deterministic launch. If the OS vault is unavailable, you may opt into Temporary credentials. Docker retains the container environment and Capsule cannot recover these credentials from the vault.
3. Press `Tab` to review services. Check versions and storage before moving to Environment. Edit or import missing values. Capsule can generate only supported local secrets.
4. Continue to Review and inspect the source, project commands, network, files and warnings. Confirm with `y`. Use `Esc` to go back.
5. If launch fails, review the recorded stages, edit settings or retry. A saved Intelligence failure may be available via `f` in Intelligence or Patches.

Services shows a **None** row for each application without managed services. Press Enter or `n` on that row to add its first service. The confirmation names the parent. If another process replaces the deployment during editing, start again with the updated application.

Shell and service client sessions temporarily use the normal terminal. Exit the client to return. Assisted launch also hands control to the existing CLI recovery flow for review and consent. The interface returns after that flow ends. Keep the terminal open during cleanup after cancellation.

Environment edits are staged. Moving to another screen discards unapplied edits. Writing the reviewed changes replaces the application container, resets its writable layer and retains persistent volumes. Changes to managed service topology can also replace the application container. Removing an application normally retains volumes. Purging data lists the volumes and requires a separate name confirmation. Exiting Command Center leaves deployed applications under Capsule management.

## From logs to advice

Press `v` in Logs, move the cursor, then press `Shift+A`. Intelligence opens an editable question with a log attachment. Press `Enter` to build a disclosure preview. Check the destination, previous conversation, project excerpts and filtered log lines. The context budget may shorten or omit entries. Press `y` to authorize that request or `n` to decline. To discard an attachment, leave the editor with `Esc` and press `x`.

Use `a` for guided questions about architecture, startup failures, services, improvements or the latest patch. Generating configuration can record a proposal. You must review and apply it separately. The model cannot execute actions directly. Streaming may display a complete sanitized draft summary while the structured reply is validated. Providers using a stored API key wait for the final filtered reply. Missing token counts appear as N/A.

Use `p` and `m` to change provider or model for this conversation. Model discovery with `l` contacts the selected service. Use `cap ai setup` for credentials or a custom endpoint. Offline and local-only settings restrict provider selection. Without an instance the panel shows local history across projects and the configured provider. Select an application or a saved failure before asking a question. History disabled in Settings keeps new turns in memory and leaves stored history untouched. Clear a selected conversation with `x` and confirmation, or use `cap ai history clear` for the whole ledger's chat history. Usage records and patches are separate.

Redaction reduces accidental disclosure but cannot detect every secret. Check excerpts before approving. See [Privacy](privacy.md) and [Context](context.md).

## Review a proposal

Choose the matching project in Patches. Press `f` for saved failures without a corresponding registered application. Browse patches with `[` and `]` and files with `,` and `.`. A wide view aligns old and new lines. Use `u` to switch layouts and `i` to inspect the reason and checks.

1. Review the proposed diff and original content. Applying with `a` writes to a private workspace. It does not update the deployed application or the original project.
2. Press `v` and review the verification plan. Confirmation permits a Docker build, HTTP readiness check and detected tests. Builds may use the network. Missing checks remain N/A. A saved or applied patch alone is not evidence that the project works.
3. Export with `e` or use `Shift+E` for a chain of applied patches through this revision. Capsule checks source fingerprints and reconstructs the changes before writing a new patch under its private Intelligence directory. Review before applying to your own checkout.
4. Reject a pending proposal with `x` or revert an applied private workspace with `r`. Reverting the workspace leaves running containers unchanged.

If a snapshot is unavailable, restore the matching source or cached revision before replay. See [Patch safety](patches.md), [Keyboard shortcuts](keyboard-shortcuts.md) and [Terminal compatibility](terminal-compatibility.md).

## Screen gallery

See the [current interface gallery](../README.md#interface) for Home, the composer and management screens.

### Archived 0.4.0 captures

The images below reproduce rendered cells from the Windows ConPTY session in the [validation record](validation-0.4.md). The initial data directory had no saved projects. Docker and inference were unavailable or disabled for the main gallery. Opening the launch wizard only analyzed the local example.

| Screen | Additional captures |
| --- | --- |
| [Dashboard](screenshots/dashboard.svg) | [80-column layout](screenshots/resize-80.svg), [command palette](screenshots/palette.svg) |
| [Applications](screenshots/applications.svg) | [FastAPI detection](screenshots/detected.svg), [service selection](screenshots/choose-services.svg), [managed variable](screenshots/launch-env.svg) |
| [Services](screenshots/services.svg) | [Resources](screenshots/resources.svg) |
| [Logs](screenshots/logs.svg) | [Environment](screenshots/environment.svg) |
| [Intelligence](screenshots/intelligence.svg) | [Patches](screenshots/patches.svg) |
| [Settings](screenshots/settings.svg) | [Live theme preview](screenshots/theme-preview.svg) |

### Local model session

In a separate test session, the running Windows binary used Ollama with the synthetic unsupported Node fixture. The app could not proceed to Docker. See [the recorded outcome](validation-0.4.md#local-model-and-rollback), [the context review](screenshots/ai-preview.svg), [the answer](screenshots/ai-reply.svg) and [the reverted patch](screenshots/ai-patch.svg).
