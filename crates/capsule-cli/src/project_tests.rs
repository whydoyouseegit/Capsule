use super::*;
use capsule_patches::project_tests::{self as suite, TestCommand, TestResult};

pub(crate) fn preview(ui: &Ui, tests: &[TestCommand]) {
    if tests.is_empty() {
        ui.message("No tests detected");
        return;
    }
    for t in tests {
        ui.field(&t.tool, &t.command);
        if let Some(script) = &t.script {
            ui.field("Test script", script);
        }
        ui.field(
            "Limits",
            &format!("{} CPU, {} MiB, {} PIDs", t.cpu, t.memory >> 20, t.pids),
        );
        if !t.services.is_empty() {
            ui.field("Temporary", &t.services.join(", "));
        }
    }
    ui.message(
        "Fresh containers. No application credentials, data volumes, or outbound test network.",
    );
}

pub(crate) fn approve(ui: &Ui, tests: &[TestCommand]) -> Result<()> {
    preview(ui, tests);
    ensure!(
        tests.is_empty()
            || ui.yes
            || (ui.interactive
                && !ui.quiet
                && ui.confirm("Execute these project tests in isolation?")?),
        "Tests require approval. Review cap test <instance> --list before using --yes"
    );
    Ok(())
}

pub(crate) fn display(ui: &Ui, results: &[TestResult]) {
    for r in results {
        let status = if r.passed { "Passed" } else { "Failed" };
        ui.field(
            status,
            &format!(
                "{} (exit {}, {} ms)",
                r.test.command, r.exit_code, r.duration_ms
            ),
        );
        if !r.output.is_empty() {
            ui.message(&r.output);
        }
    }
}

pub(crate) async fn run(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    name: &str,
    list: bool,
    watch: bool,
    offline: bool,
) -> Result<(Value, bool)> {
    pipe.current = "Detect project tests";
    // Global options can precede the subcommand. Clap only detects some
    // conflicts when both switches occur in the same argument scope.
    ensure!(
        !(watch && ui.json),
        "--watch cannot be combined with --json"
    );
    if watch {
        ensure!(
            Store::open()?.get(name)?.origin.repository_url.is_none(),
            "Watch a local project. GitHub snapshots are pinned to a commit"
        );
        ui.message("Watching local source. Press Ctrl+C to stop.");
    }
    let mut previous: Option<Vec<TestCommand>> = None;
    let mut results = vec![];
    loop {
        let tests = suite::discover(name, offline).await?;
        if list {
            preview(ui, &tests);
            return ok(json!({"instance":name,"tests":tests}));
        }
        if previous.as_ref() != Some(&tests) {
            let changed = previous.as_ref().is_none_or(|old| {
                old.len() != tests.len()
                    || old.iter().zip(&tests).any(|(before, after)| {
                        let mut old = before.clone();
                        old.fingerprint = after.fingerprint.clone();
                        old != *after
                    })
            });
            if changed {
                approve(ui, &tests)?;
            }
            results = if tests.is_empty() {
                vec![]
            } else {
                pipe.current = "Run isolated project tests";
                let completed = suite::execute(name, &tests, offline).await?;
                display(ui, &completed);
                completed
            };
            previous = Some(tests);
        }
        if !watch {
            break;
        }
        tokio::select! {
            _=tokio::signal::ctrl_c()=>break,
            _=tokio::time::sleep(Duration::from_secs(1))=>{}
        }
        pipe.current = "Detect project tests";
    }
    let passed = results.iter().all(|r| r.passed);
    let status = if results.is_empty() {
        "No tests detected"
    } else if passed {
        "Passed"
    } else {
        "Failed"
    };
    Ok((
        json!({"instance":name,"status":status,"tests":previous,"results":results}),
        passed,
    ))
}
