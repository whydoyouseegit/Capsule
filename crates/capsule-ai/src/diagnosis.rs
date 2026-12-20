//! Local signatures supply leads, never model-generated probabilities.
use serde::Serialize;
#[derive(Serialize, Debug)]
pub struct Finding {
    pub category: &'static str,
    pub evidence: String,
    pub suggestion: &'static str,
}
type Signature = (&'static str, &'static [&'static str], &'static str);
const RULES: &[Signature] = &[
    (
        "insufficient_memory",
        &["out of memory", "oomkilled", "memory limit", "heap limit"],
        "Check container memory use and build limits.",
    ),
    (
        "missing_dependency",
        &[
            "cannot find module",
            "modulenotfounderror",
            "no module named",
            "module not found",
            "cannot find package",
        ],
        "Check declared runtime dependencies and lock files.",
    ),
    (
        "dependency_conflict",
        &[
            "eresolve",
            "resolutionimpossible",
            "dependency conflict",
            "peer dependency",
        ],
        "Resolve conflicting versions and refresh the lock file.",
    ),
    (
        "runtime_mismatch",
        &[
            "ebadengine",
            "requires node",
            "incompatible with this module",
            "requires-python",
            "runtime version",
            "no matching runtime",
            "node version",
            "python version",
        ],
        "Compare the selected runtime with manifest requirements.",
    ),
    (
        "unsupported_runtime",
        &[
            "no supported launch",
            "unsupported runtime",
            "unsupported node",
            "unsupported python",
        ],
        "Select a supported runtime or supply a reviewed Dockerfile.",
    ),
    (
        "missing_environment",
        &[
            "missing required",
            "required variables",
            "environment variables",
            "missing variables",
        ],
        "Run cap env validate or review the --add-env wizard.",
    ),
    (
        "port_conflict",
        &[
            "address already in use",
            "local port",
            "eaddrinuse",
            "port is already allocated",
        ],
        "Choose a free loopback --port.",
    ),
    (
        "migration_failure",
        &["migration failed", "database migrations"],
        "Review the managed target and last recorded attempt before retrying.",
    ),
    (
        "database_connection",
        &[
            "econnrefused",
            "connection refused",
            "could not connect to server",
            "authentication failed",
            "connection to server",
            "p1001",
        ],
        "Check service health, internal DNS name and application credentials.",
    ),
    (
        "readiness_timeout",
        &[
            "readiness timed out",
            "did not accept",
            "health check",
            "in time",
        ],
        "Compare the internal listen address and port with the health check.",
    ),
    (
        "working_directory",
        &["workdir", "working directory", "chdir"],
        "Verify the Docker working directory and build context.",
    ),
    (
        "missing_file",
        &[
            "enoent",
            "no such file",
            "file not found",
            "not found in build context",
        ],
        "Check relative paths, case and excluded files.",
    ),
    (
        "permission",
        &["permission denied", "eacces", "operation not permitted"],
        "Check ownership and writable application directories without elevating privileges.",
    ),
    (
        "start_command",
        &[
            "missing script",
            "start command",
            "exited during startup",
            "executable file not found",
        ],
        "Select an existing package script or project entry point.",
    ),
    (
        "docker_configuration",
        &[
            "docker engine",
            "docker cli",
            "dockerfile",
            "docker refused",
            "unsupported compose",
        ],
        "Run cap doctor and review the project's Docker policy.",
    ),
    (
        "build_command",
        &[
            "failed to solve",
            "build failed",
            "non-zero exit",
            "exit code",
        ],
        "Inspect the failing build step and package scripts.",
    ),
];
pub fn identify(stage: &str, message: &str) -> Option<Finding> {
    for (category, patterns, suggestion) in RULES {
        if let Some(line) = message.lines().chain([stage]).find(|l| {
            let s = l.to_ascii_lowercase();
            patterns.iter().any(|p| s.contains(p))
        }) {
            return Some(Finding {
                category,
                suggestion,
                evidence: line.chars().take(240).collect(),
            });
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn specific_errors_precede_generic_build_failure() {
        assert_eq!(
            identify(
                "Build Docker image",
                "Build failed\nModuleNotFoundError: example"
            )
            .map(|v| v.category),
            Some("missing_dependency")
        );
        assert!(identify("inspection", "successful").is_none());
    }
}
