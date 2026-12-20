# Automatic recovery

Review the source and build steps before running an unfamiliar application. Use a disposable Docker daemon and temporary credentials. Project scripts, builds and dependencies execute inside Docker and can have side effects.

```sh
cap run ./my-app --ai
cap run ./my-app --ai --auto-fix --max-attempts 3
cap diagnose my-app
cap patches my-app
```

1. Capsule validates the selected project, computes the local launch plan and attempts a build. A successful assisted launch does not need a model request. A dry run asks for a read-only review.
2. On eligible failures it records the stage, available exit code and diagnostic evidence. The tail of BuildKit output or recent runtime logs is redacted before context selection. Local signatures and provider interpretations are labeled separately. Policy failures, missing Docker, failed migrations and incomplete cleanup require operator action.
3. The provider can return an explanation or typed proposal. A separate [patch engine](patches.md) validates and replays each action, checks paths and records the reviewed diff. A diff that cannot be replayed is refused.
4. --auto-fix allows a narrow set of compatible runtime, inferred port, existing package script and in-project working directory changes. Other actions require separate interactive confirmation, even with --yes. --patch-only leaves the proposal available for review. Automatic recovery does not approve migrations.
5. The next attempt analyzes a new copy. Success requires a real launch and readiness probe. The final patch can be marked passed, earlier edits superseded. Apply exported changes in their original order. If verification fails, the isolated workspace is reverted and history remains available.

The default limit counts three total attempts including the original launch. --max-attempts accepts 1 through 6. Repeated failure evidence or an identical diff stops the loop. Each new attempt checks a 30-minute elapsed-time ceiling. Individual Docker operations have their own time limits. Provider timeouts, retries and session budgets are independent.

Diagnostics are stored under intelligence/failures inside the application data directory. They include a local origin reference for recovery. A stored patch is not a permanent source edit. For a live instance, verification uses a separate temporary deployment with fresh service credentials, no migrations and no transfer of the live instance's custom secrets. A missing required value can therefore prevent verification. When [project tests](project-tests.md) are detected, review their commands and isolation requirements. Failed checks block verification. An absent suite is reported separately from HTTP readiness. Capsule never runs an arbitrary test command from a model.
