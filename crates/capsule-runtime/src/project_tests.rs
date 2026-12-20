//! Test jobs always use a fresh writable container, never the application's
//! container, filesystem, network or credentials.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Npm,
    Pnpm,
    Yarn,
    Vitest,
    Jest,
    Pytest,
    Unittest,
    Cargo,
    Go,
}

impl Runner {
    pub fn command(self) -> &'static str {
        match self {
            Self::Npm => "npm test",
            Self::Pnpm => "pnpm test",
            Self::Yarn => "yarn test",
            Self::Vitest => "./node_modules/.bin/vitest run",
            Self::Jest => "./node_modules/.bin/jest --runInBand",
            Self::Pytest => "python -m pytest",
            Self::Unittest => "python -m unittest discover",
            Self::Cargo => "cargo test --offline",
            Self::Go => "go test ./...",
        }
    }
}

// Docker cp copies files as root. Work from a user-owned copy so tools can
// write caches. The runner is passed as a fixed argv after the literal script.
// No host shell, repository text, model output or user expression is evaluated.
const BOOTSTRAP: &str = r#"
work="$(mktemp -d)"
cp -R "$1/." "$work/"
shift
if [ -d node_modules ]; then ln -s "$PWD/node_modules" "$work/node_modules"; fi
cd "$work"
exec "$@"
"#;

fn test_body(
    d: &Deployment,
    image: &ImageInspect,
    runner: Runner,
    values: &Values,
) -> Result<ContainerCreateBody> {
    let cfg = image
        .config
        .as_ref()
        .context("Missing test image configuration")?;
    ensure!(
        cfg.volumes.as_ref().is_none_or(|v| v.is_empty()),
        Policy("test image volumes".into())
    );
    let mut vars = Values::new();
    for raw in cfg.env.iter().flatten() {
        if let Some((key, _)) = raw.split_once('=')
            && !matches!(
                key,
                "PATH"
                    | "LANG"
                    | "LC_ALL"
                    | "COREPACK_HOME"
                    | "GOPATH"
                    | "CARGO_HOME"
                    | "RUSTUP_HOME"
                    | "PYTHONPATH"
                    | "VIRTUAL_ENV"
            )
        {
            vars.insert(key.into(), String::new());
        }
    }
    vars.extend(values.clone());
    for (key, value) in [
        ("CI", "1"),
        ("HOME", "/tmp"),
        ("NODE_ENV", "test"),
        ("NO_COLOR", "1"),
        ("COREPACK_ENABLE_NETWORK", "0"),
        ("npm_config_offline", "true"),
        ("PIP_NO_INDEX", "1"),
        ("GOPROXY", "off"),
        ("GOTOOLCHAIN", "local"),
        ("CARGO_NET_OFFLINE", "true"),
        ("CARGO_TARGET_DIR", "/tmp/target"),
    ] {
        vars.insert(key.into(), value.into());
    }
    let mut host = restricted(&d.limits);
    host.network_mode = Some(if d.network_id.is_empty() {
        "none".into()
    } else {
        d.network_id.clone()
    });
    let mut argv = vec![
        "/bin/sh".into(),
        "-ec".into(),
        BOOTSTRAP.into(),
        "capsule-tests".into(),
        format!("/tmp/{}", d.operation),
    ];
    argv.extend(policy::argv(runner.command())?);
    Ok(ContainerCreateBody {
        image: Some(d.image_id.clone()),
        user: Some("1000:1000".into()),
        labels: Some(d.labels()),
        env: Some(vars.into_iter().map(|(k, v)| format!("{k}={v}")).collect()),
        host_config: Some(host),
        healthcheck: Some(HealthConfig {
            test: Some(vec!["NONE".into()]),
            ..Default::default()
        }),
        entrypoint: Some(argv),
        cmd: Some(Vec::new()),
        ..Default::default()
    })
}

impl Engine {
    pub async fn test_network(&self, d: &mut Deployment) -> Result<()> {
        ensure!(d.network_id.is_empty(), "Test network must be new");
        d.network_id = self
            .docker
            .create_network(NetworkCreateRequest {
                name: d.handle("net"),
                driver: Some("bridge".into()),
                internal: Some(true),
                labels: Some(d.labels()),
                ..Default::default()
            })
            .await?
            .id;
        self.verify_network(d).await
    }

    /// The caller must own this ephemeral deployment and clean it on all paths.
    pub async fn run_test(
        &self,
        d: &mut Deployment,
        runner: Runner,
        values: &Values,
        source: &Path,
        config: &Path,
    ) -> Result<(i64, String)> {
        ensure!(
            d.container_id.is_empty()
                && d.relay_id.is_empty()
                && !d.image_owned
                && d.operation.len() == 36
                && d.operation
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b'-'),
            "Tests need a fresh private deployment"
        );
        if !d.network_id.is_empty() {
            self.verify_network(d).await?;
        }
        let image = self
            .docker
            .inspect_image(&d.image_id, None::<InspectImageOptions>)
            .await
            .context("Application image is unavailable. Rebuild before testing")?;
        ensure!(
            image.id.as_ref() == Some(&d.image_id),
            "Expected the immutable application image ID"
        );
        let body = test_body(d, &image, runner, values)?;
        d.container_id = self
            .docker
            .create_container(
                Some(
                    CreateContainerOptionsBuilder::default()
                        .name(&d.handle("app"))
                        .build(),
                ),
                body,
            )
            .await
            .map_err(|_| anyhow::anyhow!("Could not create an isolated test container"))?
            .id;
        let id = &d.container_id;
        let to = format!("{id}:/tmp/{}", d.operation);
        let copied = self
            .cli()
            .env("DOCKER_CONFIG", config)
            .arg("cp")
            .arg(source)
            .arg(&to)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await?;
        ensure!(
            copied.success(),
            "Could not copy the isolated test tree into the container"
        );
        self.docker.start_container(id, None).await.map_err(|_| {
            anyhow::anyhow!("Test image must include /bin/sh and the detected runner")
        })?;
        let code = loop {
            let state = self
                .owned(d, id)
                .await?
                .and_then(|c| c.state)
                .context("Test container disappeared")?;
            if state.running != Some(true) {
                break state.exit_code.context("Missing test exit code")?;
            }
            sleep(Duration::from_millis(220)).await;
        };
        let logs = self
            .cli()
            .env("DOCKER_CONFIG", config)
            .args(["logs", "--tail", "160", id])
            .output()
            .await?;
        ensure!(logs.status.success(), "Could not retrieve test output");
        let output = String::from_utf8_lossy(&logs.stdout).into_owned()
            + &String::from_utf8_lossy(&logs.stderr);
        Ok((code, output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_profile_drops_image_secrets_and_access() -> Result<()> {
        let plan = Plan {
            internal_port: Some(8080),
            external_port: Some(8080),
            limits: Some(Limits::new(None, None)?),
            ..Default::default()
        };
        let mut d = Deployment::new("temporary".into(), "test".into(), &plan)?;
        let image: ImageInspect = serde_json::from_value(
            serde_json::json!({"Config":{"Env":["PATH=/usr/bin","DATABASE_URL=production","PRIVATE_KEY=forbidden"]}}),
        )?;
        let body = test_body(&d, &image, Runner::Cargo, &Values::new())?;
        let env = body.env.context("env")?.join(" ");
        assert!(!env.contains("production") && !env.contains("forbidden"));
        let host = body.host_config.context("host")?;
        assert_eq!(host.network_mode.as_deref(), Some("none"));
        assert!(host.binds.is_none() && host.mounts.is_none() && host.port_bindings.is_none());
        assert_eq!(host.privileged, Some(false));
        assert!(host.nano_cpus.is_some() && host.pids_limit.is_some() && host.memory.is_some());
        assert_eq!(body.user.as_deref(), Some("1000:1000"));
        d.network_id = "temporary".into();
        let body = test_body(&d, &image, Runner::Npm, &Values::new())?;
        assert_eq!(
            body.host_config.context("host")?.network_mode.as_deref(),
            Some("temporary")
        );
        Ok(())
    }
}
