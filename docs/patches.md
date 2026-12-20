# Reviewing a fix

A model can propose a small set of typed actions. Capsule parses a single JSON object and validates its fields, paths and command forms. A response containing Markdown, additional fields, credentials in edited files, unknown actions or attempts to run a host command fails validation. Secret detection is heuristic. Review the diff before sharing it.

## Review and export

Use a real instance name and substitute an ID printed by `cap patches`.

```sh
cap fix myapp --patch-only
cap patches myapp
cap patch show myapp PATCH_ID
cap patch export myapp PATCH_ID --output-file change.patch
cap patch export myapp FIRST_ID --sequence SECOND_ID,THIRD_ID --output-file combined.patch
cap patch reject myapp UNAPPLIED_ID
```

Export writes a new unified diff. The default filename is the patch ID with a `.patch` suffix. Validate a downloaded or generated diff with `git apply --check change.patch` from the intended project root. Check the target paths, dependency sources, scripts, missing lockfile updates and any exposed values before applying edits yourself. In a monorepo the paths are relative to the selected application.

Sequence export requires applied patches in order for one instance. Capsule replays each change in a private copy and checks its before and after fingerprints and exact reviewed diff. Repeated edits to one file collapse into a single diff against the initial source. Rejection preserves a pending proposal for audit and blocks future application.

## Apply and verify

```sh
cap patch apply myapp PATCH_ID
cap patch verify myapp PATCH_ID
cap patch show myapp PATCH_ID
cap patch revert myapp PATCH_ID
```

Manual application requires a terminal and a separate confirmation. The original source stays unchanged. Capsule stages edits in a private snapshot with common credential paths excluded, checks the configuration and deployment policy, and computes fingerprints for both trees. Applying a proposal replays the typed edits against a fresh snapshot. File changes anywhere in the snapshot invalidate the review. The operation must reproduce the reviewed file list, exact diff and both fingerprints. Only then can a directory rename publish the new workspace.

Each record stores the patch ID, instance identity, timestamp, source, proposal and rationale, paths, fingerprints, diff, policy result, application state and verification outcome. Verification begins as `unverified`. A clean build, any [detected project tests](project-tests.md) and HTTP readiness are reported separately. Patch history omits test logs. A successful probe covers that endpoint and environment only. Review [automatic recovery](automatic-recovery.md) for retry limits.

Revert discards the matching private workspace while retaining the record. It does not roll back a running container, undo manual changes in the original repository, reverse migrations or remove service data. Capsule refuses to discard a workspace containing later edits. Back those edits up before attempting recovery. An instance lock and journal protect publication and rollback. A forced termination can leave temporary staging files. Treat the application data directory as private.

## Allowed changes

| Change | Restrictions |
| --- | --- |
| Runtime | Supported Node.js major or Python minor version with the corresponding manifest. Conflicting or unrecognized requirements need review |
| Start or build command | Existing npm, pnpm or Yarn scripts. Selected application entry files and Python web modules are available for manually approved starts |
| Port | A valid internal port. Explicit mappings need review |
| Managed service | A supported provider and version with no replacement of existing service settings |
| Generated Dockerfile | Final working directory under `/app` matching an existing directory inside the project |
| Capsule configuration | Specific runtime, package manager, port or command fields. Generated YAML is checked against the bundled schema and the existing security policy |
| Environment | A variable name and requirement. Values remain in the environment manager |
| Dependency | Pinned runtime versions in ordinary package.json or requirements.txt projects. Maintain lockfiles separately with the package manager |
| Text edit | One unique literal match in an existing UTF-8 application source file. Configuration, credentials, migrations, hidden paths and traversal are excluded |

At most twelve actions, 256 KiB per target and 256 KiB of unified diff are accepted per proposal. Changes to source, dependencies, services, environment rules or package managers require separate review. A service, script or source file can itself execute arbitrary code inside the build or runtime container. Use a disposable environment for unfamiliar applications. The patch engine never executes a diff or passes model-authored shell fragments to a host shell.
