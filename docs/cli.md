# CLI reference

Both executable names share a command tree. See the [complete command and flag tables](../README.md#cli-reference). Use `cap help run` or `cap service --help` for syntax.

## Session startup and testing

```sh
cap
capsule --classic
cap ui
cap ui --screen home
cap ui --screen dashboard
capsule ui shop --screen services
cap tui --screen resources --theme midnight --no-animation --no-mouse
cap run ./examples/hello --ui
cap run ./examples/hello --ai --auto-fix --ui
cap theme list
cap theme current
cap theme preview
cap theme set midnight
cap theme path
cap config icons
cap config icons unicode
cap test shop --list --json
cap test shop
cap test shop --watch
cap patch verify shop PATCH_ID
cap patch reject shop PATCH_ID
cap patch export shop FIRST_ID --sequence SECOND_ID --output-file series.patch
```

Both names open the [interactive session](tui.md) by default on a terminal. CI and redirected streams skip automatic startup. Use `--classic` without a subcommand for a compact guide, or `cap ls --json` in a pipeline. Slash commands belong in the Home prompt. Run `cap config icons` with `auto`, `nerd`, `unicode`, `ascii` or `none` to save a preference. See [themes](themes.md), [test isolation](project-tests.md) and [patch review](patches.md).

## Intelligence

[Provider setup and permissions](intelligence.md) cover --ai, --provider, --model, --context-limit, --local-only, --show-context, --no-history, --stream and --no-stream. The short and long binary names use the same settings. --allow-send requires an explicit provider. --yes cannot authorize disclosure or a manual patch.

```sh
cap ai providers
cap ai setup
cap ai status
cap analyze ./examples/hello --offline --json
cap explain-project ./examples/hello --output-file hello.md
cap ask preview "Which services does the application use?"
cap chat preview
cap diagnose preview
cap fix preview --patch-only
cap patches preview
cap patch show preview PATCH_ID
cap patch export preview PATCH_ID --output-file change.patch
cap patch apply preview PATCH_ID
cap patch revert preview PATCH_ID
```

See [recovery limits](automatic-recovery.md) before enabling --auto-fix and [patch verification](patches.md) before applying changes.

## Launch and manage

```sh
cap run github.com/user/project --add-env
cap run . --db postgres --db-version 17 --redis --no-migrations
cap run . --service postgres:17 --service redis:7 --dry-run
cap run ./examples/monorepo --all --auto-services -d
cap inspect ./examples/monorepo --path apps/api
cap run . --env-file .env --no-services
cap services
cap service list
cap env sources preview
cap explain E_READY
```

Compact mode shows the main decisions. Use --output detailed or --verbose for commands, sources and timings, --output minimal for short summaries, and --json for one structured document. JSON launches detach. Use --yes only after reviewing the plan. It cannot authorize migrations or data purge. NO_COLOR and CAPSULE_ASCII disable decorations as appropriate.

In a compatible attached terminal press L for the recent log tail, R to restart, S for current resource use or Q to stop. Ctrl+C also stops the app. A group runs with independent names and ports. Use Ctrl+C to stop the group. Explicit --path bypasses selection. Select one app for --name, --port or --ephemeral.

## Completions

```sh
cap completions bash > cap.bash
cap completions zsh > _cap
cap completions fish > cap.fish
cap completions powershell > cap.ps1
```

Use the selected shell's normal completion loader. Generate separate scripts with capsule for the long name. No profile is modified. Use `cap doctor` for PATH conflicts and [operations](operations.md) for exit codes.
