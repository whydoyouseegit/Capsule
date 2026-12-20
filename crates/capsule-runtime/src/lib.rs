mod infrastructure;
pub mod observe;
pub mod project_tests;
use anyhow::{Context, Result, bail, ensure};
use bollard::{
    API_DEFAULT_VERSION, Docker, errors::Error as DockerError, models::*, query_parameters::*,
};
use capsule_detect::{Plan, env::Values};
use capsule_security as policy;
use policy::{Limits, Policy};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, net::TcpListener, path::Path, process::Stdio, time::Duration};
use tokio::{
    process::Command,
    time::{Instant, sleep, timeout},
};

const OWNER: &str = "io.capsule.instance";
const OP: &str = "io.capsule.operation";
const RELAY: &str = "python:3.12-alpine";
const RELAY_SCRIPT: &str = include_str!("relay.py");
const DAEMON: &str =
    "Docker Engine is unavailable. Start a local Linux engine and run capsule doctor";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Deployment {
    #[serde(default)]
    pub services: Vec<capsule_services::Managed>,
    #[serde(default)]
    pub network_operation: Option<String>,
    #[serde(default)]
    pub healthcheck: Option<capsule_detect::config::Health>,
    #[serde(default)]
    pub migration: Option<capsule_services::migrations::Migration>,
    #[serde(default)]
    pub migration_status: Option<String>,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub temporary_env: bool,
    pub id: String,
    pub operation: String,
    pub container_id: String,
    pub relay_id: String,
    pub network_id: String,
    pub image_id: String,
    pub image_owned: bool,
    pub limits: Limits,
    pub internal_port: u16,
    pub external_port: u16,
}
impl Deployment {
    pub fn new(id: String, operation: String, plan: &Plan) -> Result<Self> {
        Ok(Self {
            services: vec![],
            network_operation: Some(operation.clone()),
            healthcheck: plan.healthcheck.clone(),
            migration: plan.migration.clone(),
            migration_status: None,
            fingerprint: String::new(),
            temporary_env: false,
            id,
            operation,
            container_id: String::new(),
            relay_id: String::new(),
            network_id: String::new(),
            image_id: String::new(),
            image_owned: plan.image.is_none(),
            limits: plan.limits.clone().context("Missing limits")?,
            internal_port: plan.internal_port.context("Missing start.port")?,
            external_port: plan.external_port.context("Missing local port")?,
        })
    }
    fn tag(&self) -> String {
        format!("capsule-local:{}", self.id)
    }
    fn handle(&self, kind: &str) -> String {
        format!("capsule-{}-{kind}", self.operation)
    }
    fn labels(&self) -> HashMap<String, String> {
        HashMap::from([
            (OWNER.into(), self.id.clone()),
            (OP.into(), self.operation.clone()),
        ])
    }
    fn check(&self, l: Option<&HashMap<String, String>>) -> Result<()> {
        ensure!(
            l.is_some_and(|m| m.get(OWNER) == Some(&self.id) && m.get(OP) == Some(&self.operation)),
            Policy("a resource without matching Capsule ownership labels".into())
        );
        Ok(())
    }
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.external_port)
    }
}

pub fn check_port(port: u16) -> Result<()> {
    policy::port(&port.to_string())?;
    TcpListener::bind(("127.0.0.1", port))
        .with_context(|| format!("Local port {port} is unavailable. Select another --port"))?;
    Ok(())
}

pub fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(std::env::temp_dir())
        .kill_on_drop(true)
        .stdin(Stdio::null());
    cmd
}

fn absent(e: &DockerError) -> bool {
    matches!(
        e,
        DockerError::DockerResponseServerError {
            status_code: 404,
            ..
        }
    )
}

#[derive(Clone)]
pub struct Engine {
    docker: Docker,
    endpoint: String,
    offline: bool,
}

/// In-memory only. Display deliberately omits untrusted build output.
pub struct BuildFailure {
    pub exit_code: Option<i32>,
    pub tail: String,
    pub message: String,
}
impl std::fmt::Display for BuildFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::fmt::Debug for BuildFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for BuildFailure {}
impl Engine {
    pub async fn connect() -> Result<Self> {
        timeout(Duration::from_secs(8), Self::open())
            .await
            .context(DAEMON)?
    }
    async fn open() -> Result<Self> {
        let endpoint = match std::env::var("DOCKER_HOST") {
            Ok(v) if !v.is_empty() => v,
            _ => {
                let out = command("docker")
                    .args([
                        "context",
                        "inspect",
                        "--format",
                        "{{.Endpoints.docker.Host}}",
                    ])
                    .output()
                    .await
                    .context("Install the Docker CLI and start Docker Desktop")?;
                ensure!(out.status.success(), "{DAEMON}");
                String::from_utf8_lossy(&out.stdout).trim().to_owned()
            }
        };
        ensure!(
            endpoint.starts_with("unix:///") || endpoint.starts_with("npipe:////./pipe/"),
            Policy("a remote Docker endpoint. Select a local socket or named pipe".into())
        );
        let docker = Docker::connect_with_local(&endpoint, 30, API_DEFAULT_VERSION)
            .context(DAEMON)?
            .negotiate_version()
            .await
            .context(DAEMON)?;
        let version = docker.version().await.context(DAEMON)?;
        ensure!(
            version.os.as_deref() == Some("linux"),
            "Switch Docker to Linux containers"
        );
        ensure!(
            version
                .version
                .and_then(|s| s.split('.').next()?.parse::<u32>().ok())
                .is_some_and(|m| m >= 28),
            "Use Docker Engine 28 or newer for loopback port isolation"
        );
        Ok(Self {
            docker,
            endpoint,
            offline: false,
        })
    }
    fn cli(&self) -> Command {
        let mut cmd = command("docker");
        cmd.env_remove("DOCKER_CONTEXT")
            .env_remove("BUILDX_BUILDER")
            .env_remove("BUILDKIT_HOST")
            .args(["--host", &self.endpoint]);
        cmd
    }
    pub fn offline(mut self, flag: bool) -> Self {
        self.offline = flag;
        self
    }
    async fn local_image(&self, image: &str, config: &Path, refresh: bool) -> Result<ImageInspect> {
        if refresh
            || self
                .docker
                .inspect_image(image, None::<InspectImageOptions>)
                .await
                .is_err()
        {
            ensure!(
                !self.offline,
                "Offline image {image} is missing. Populate Docker's local store first"
            );
            let status = timeout(
                Duration::from_secs(600),
                self.cli()
                    .env("DOCKER_CONFIG", config)
                    .args(["pull", image])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status(),
            )
            .await
            .context("Docker pull timed out. Check registry access and retry")??;
            ensure!(
                status.success(),
                "Could not pull {image}. Check registry access and the image tag"
            );
        }
        Ok(self
            .docker
            .inspect_image(image, None::<InspectImageOptions>)
            .await?)
    }
    async fn ensure_image(&self, image: &str, config: &Path, refresh: bool) -> Result<String> {
        let info = self.local_image(image, config, refresh).await?;
        ensure!(
            info.config
                .and_then(|v| v.volumes)
                .is_none_or(|v| v.is_empty()),
            Policy("an image declaring volumes".into())
        );
        info.id.context("Docker returned no image ID")
    }
    pub async fn build(
        &self,
        d: &mut Deployment,
        plan: &Plan,
        context: &Path,
        config: &Path,
        no_cache: bool,
    ) -> Result<()> {
        if let Some(image) = &plan.image {
            d.image_id = self.ensure_image(image, config, no_cache).await?;
        } else {
            if self.offline {
                let images = self
                    .docker
                    .list_images(Some(
                        ListImagesOptionsBuilder::default()
                            .filters(&HashMap::from([(
                                "label",
                                vec![format!("io.capsule.fingerprint={}", d.fingerprint)],
                            )]))
                            .build(),
                    ))
                    .await?;
                let image=images.iter().find(|i|i.labels.contains_key(OWNER)).context("Offline build unavailable. Run this exact project online first and retain its image")?;
                d.image_id = image.id.clone();
                d.image_owned = false;
                return Ok(());
            }
            let tag = d.tag();
            let mut cmd = self.cli();
            cmd.env("DOCKER_CONFIG", config)
                .env("DOCKER_BUILDKIT", "1")
                .args([
                    "build",
                    "--load",
                    "--tag",
                    &tag,
                    "--label",
                    &format!("{OWNER}={}", d.id),
                    "--label",
                    &format!("io.capsule.fingerprint={}", d.fingerprint),
                ]);
            if no_cache {
                cmd.args(["--no-cache", "--pull"]);
            }
            let output = timeout(
                Duration::from_secs(1200),
                cmd.arg(context)
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .output(),
            )
            .await
            .context(
                "Build timed out after 20 minutes. Check registry access and install commands",
            )??;
            if !output.status.success() {
                let reason = String::from_utf8_lossy(&output.stderr);
                let cause =
                    if reason.contains("failed to resolve") || reason.contains("failed to fetch") {
                        "Could not fetch build dependencies or a base image"
                    } else if reason.contains("exit code") {
                        "An image build step returned a non-zero exit code"
                    } else {
                        "Check Docker BuildKit, registry access and the project build instructions"
                    };
                let start = reason.ceil_char_boundary(reason.len().saturating_sub(65536));
                return Err(BuildFailure{exit_code:output.status.code(),tail:reason[start..].to_string(),
                message:format!("Image build failed. {cause}. Build output is withheld because it may contain private data")}.into());
            }
            let info = self
                .docker
                .inspect_image(&tag, None::<InspectImageOptions>)
                .await?;
            ensure!(
                info.config
                    .as_ref()
                    .and_then(|c| c.labels.as_ref())
                    .and_then(|l| l.get(OWNER))
                    == Some(&d.id),
                Policy("an unlabeled build result".into())
            );
            ensure!(
                info.config
                    .and_then(|v| v.volumes)
                    .is_none_or(|v| v.is_empty()),
                Policy("an image declaring volumes".into())
            );
            d.image_id = info.id.context("Missing built image ID")?;
        }
        Ok(())
    }

    pub async fn prepare(&self, d: &mut Deployment, config: &Path) -> Result<String> {
        let relay = self.ensure_image(RELAY, config, false).await?;
        if !d.network_id.is_empty() {
            self.verify_network(d).await?;
            return Ok(relay);
        }
        let network = self
            .docker
            .create_network(NetworkCreateRequest {
                name: d.handle("net"),
                driver: Some("bridge".into()),
                internal: Some(true),
                labels: Some(d.labels()),
                ..Default::default()
            })
            .await?;
        d.network_id = network.id;
        Ok(relay)
    }

    pub async fn create(
        &self,
        d: &mut Deployment,
        cmd: Option<Vec<String>>,
        env: &Values,
        relay: &str,
    ) -> Result<()> {
        let mut host = restricted(&d.limits);
        host.network_mode = Some(d.network_id.clone());
        let app_name = d.handle("app");
        let body = ContainerCreateBody {
            image: Some(d.image_id.clone()),
            user: Some("1000:1000".into()),
            labels: Some(d.labels()),
            env: Some(env.iter().map(|(k, v)| format!("{k}={v}")).collect()),
            cmd,
            host_config: Some(host),
            ..Default::default()
        };
        d.container_id=self.docker.create_container(Some(CreateContainerOptionsBuilder::default().name(&app_name).build()),body).await.map_err(|_|anyhow::anyhow!("Docker refused the application container. Check image, limits and Linux container support"))?.id;
        let mut host = restricted(&Limits {
            memory: 64 << 20,
            cpu: 0.75,
            pids: 32,
        });
        host.network_mode = Some("bridge".into());
        host.readonly_rootfs = Some(true);
        host.port_bindings = Some(HashMap::from([(
            "8080/tcp".into(),
            Some(vec![PortBinding {
                host_ip: Some("127.0.0.1".into()),
                host_port: Some(d.external_port.to_string()),
            }]),
        )]));
        let body = ContainerCreateBody {
            image: Some(relay.into()),
            user: Some("1000:1000".into()),
            labels: Some(d.labels()),
            exposed_ports: Some(vec!["8080/tcp".into()]),
            entrypoint: Some(vec![
                "python".into(),
                "-IB".into(),
                "-c".into(),
                RELAY_SCRIPT.into(),
            ]),
            cmd: Some(vec![app_name, d.internal_port.to_string()]),
            host_config: Some(host),
            ..Default::default()
        };
        d.relay_id = self
            .docker
            .create_container(
                Some(
                    CreateContainerOptionsBuilder::default()
                        .name(&d.handle("relay"))
                        .build(),
                ),
                body,
            )
            .await?
            .id;
        self.docker
            .connect_network(
                &d.network_id,
                NetworkConnectRequest {
                    container: d.relay_id.clone(),
                    endpoint_config: None,
                },
            )
            .await?;
        Ok(())
    }

    async fn owned(&self, d: &Deployment, id: &str) -> Result<Option<ContainerInspectResponse>> {
        let info = match self.docker.inspect_container(id, None).await {
            Ok(v) => v,
            Err(e) if absent(&e) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        d.check(info.config.as_ref().and_then(|c| c.labels.as_ref()))?;
        Ok(Some(info))
    }
    /// Whitelist operational fields. Never serialize the raw inspect response.
    pub async fn diagnostics(&self, d: &Deployment) -> Result<serde_json::Value> {
        let info = self
            .owned(d, &d.container_id)
            .await?
            .context("Application container missing")?;
        let state = info.state.unwrap_or_default();
        let private_network = info
            .network_settings
            .and_then(|n| n.networks)
            .is_some_and(|nets| {
                nets.values()
                    .any(|e| e.network_id.as_deref() == Some(&d.network_id))
            });
        let services = self.service_diagnostics(d).await;
        Ok(
            serde_json::json!({"state":state.status,"exit_code":state.exit_code,"running":state.running,"oom":state.oom_killed,"health":state.health.and_then(|v|v.status),"restart_count":info.restart_count,"attached_to_instance_network":private_network,"services":services,"internal_port":d.internal_port,"external_port":d.external_port}),
        )
    }
    pub async fn verify(&self, d: &Deployment) -> Result<()> {
        for id in [&d.container_id, &d.relay_id] {
            let c = self
                .owned(d, id)
                .await?
                .context("Container is missing. Remove the stale instance and run it again")?;
            ensure!(
                c.id.as_ref() == Some(id),
                Policy("a changed container ID".into())
            );
        }
        Ok(())
    }
    pub async fn running(&self, d: &Deployment) -> Result<bool> {
        for id in [&d.container_id, &d.relay_id] {
            let Some(info) = self.owned(d, id).await? else {
                bail!("Container is missing. Remove the instance and run it again");
            };
            if info.state.and_then(|s| s.status) != Some(ContainerStateStatusEnum::RUNNING) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub async fn start(&self, d: &Deployment) -> Result<()> {
        self.verify(d).await?;
        for id in [&d.container_id, &d.relay_id] {
            if let Err(error) = self.docker.start_container(id, None).await {
                let reason = error.to_string();
                if reason.contains("bind host port") || reason.contains("port is already allocated")
                {
                    bail!(
                        "Local port {} could not be published by Docker. Check the loopback interface and --port",
                        d.external_port
                    );
                }
                bail!(
                    "Docker could not start a container. Verify the image executable, Linux support and UID 1000 permissions"
                );
            }
        }
        Ok(())
    }
    pub async fn ready(&self, d: &Deployment) -> Result<()> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(2))
            .build()?;
        let now = Instant::now();
        let (path, secs) = d
            .healthcheck
            .as_ref()
            .map_or(("/", 60), |h| (h.path.as_str(), h.timeout));
        while now.elapsed() < Duration::from_secs(secs) {
            ensure!(
                self.running(d).await?,
                "Container exited during startup. Check dependencies, environment and the start command"
            );
            if let Ok(resp) = client.get(format!("{}{path}", d.url())).send().await
                && !resp.status().is_server_error()
                && (d.healthcheck.is_none() || resp.status().is_success())
            {
                return Ok(());
            }
            sleep(Duration::from_millis(350)).await;
        }
        bail!(
            "HTTP readiness timed out. Listen on 0.0.0.0:{} inside the container and check GET {path}",
            d.internal_port
        )
    }
    pub async fn stop(&self, d: &Deployment) -> Result<()> {
        self.verify(d).await?;
        for id in [&d.relay_id, &d.container_id] {
            self.docker
                .stop_container(
                    id,
                    Some(StopContainerOptionsBuilder::default().t(5).build()),
                )
                .await?;
        }
        Ok(())
    }
    pub async fn cleanup(&self, d: &Deployment, image: bool) -> Result<()> {
        let mut errors = Vec::new();
        for (id, kind) in [(&d.relay_id, "relay"), (&d.container_id, "app")] {
            let target = if id.is_empty() {
                d.handle(kind)
            } else {
                id.clone()
            };
            let result: Result<()> = async {
                if let Some(c) = self.owned(d, &target).await? {
                    let id = c.id.context("Missing container ID")?;
                    self.docker
                        .remove_container(
                            &id,
                            Some(
                                RemoveContainerOptionsBuilder::default()
                                    .force(true)
                                    .v(false)
                                    .build(),
                            ),
                        )
                        .await?;
                }
                Ok(())
            }
            .await;
            if let Err(e) = result {
                errors.push(e.to_string());
            }
        }
        if image {
            if let Err(e) = self.cleanup_migration(d).await {
                errors.push(e.to_string());
            }
            for service in &d.services {
                if let Err(e) = self.remove_service(d, service, false).await {
                    errors.push(e.to_string());
                }
            }
            let network = if d.network_id.is_empty() {
                d.handle("net")
            } else {
                d.network_id.clone()
            };
            match self.docker.inspect_network(&network, None).await {
                Ok(n) => {
                    self.check_network(d, &n)?;
                    if let Err(e) = self
                        .docker
                        .remove_network(&n.id.context("Missing network ID")?)
                        .await
                    {
                        errors.push(e.to_string());
                    }
                }
                Err(e) if absent(&e) => (),
                Err(e) => errors.push(e.to_string()),
            }
        }
        if image && d.image_owned {
            let tag = d.tag();
            match self
                .docker
                .inspect_image(&tag, None::<InspectImageOptions>)
                .await
            {
                Ok(info) => {
                    ensure!(
                        info.config
                            .and_then(|c| c.labels)
                            .and_then(|l| l.get(OWNER).cloned())
                            .as_ref()
                            == Some(&d.id)
                            && (d.image_id.is_empty() || info.id.as_ref() == Some(&d.image_id)),
                        Policy("an image without matching ownership".into())
                    );
                    if let Err(e) = self
                        .docker
                        .remove_image(
                            &tag,
                            Some(RemoveImageOptionsBuilder::default().noprune(true).build()),
                            None,
                        )
                        .await
                    {
                        errors.push(e.to_string());
                    }
                }
                Err(e) if absent(&e) => (),
                Err(e) => errors.push(e.to_string()),
            }
        }
        ensure!(
            errors.is_empty(),
            "Cleanup incomplete for {}. {}",
            d.id,
            errors.join(". ")
        );
        Ok(())
    }

    pub async fn existing_command(&self, d: &Deployment) -> Result<Option<Vec<String>>> {
        Ok(self
            .owned(d, &d.container_id)
            .await?
            .context("Container missing")?
            .config
            .and_then(|c| c.cmd))
    }
    pub async fn values(&self, d: &Deployment, keys: &[String]) -> Result<Values> {
        let info = self
            .owned(d, &d.container_id)
            .await?
            .context("Container missing")?;
        let mut values = Values::new();
        for item in info.config.and_then(|c| c.env).unwrap_or_default() {
            if let Some((k, v)) = item.split_once('=')
                && keys.iter().any(|key| key == k)
            {
                values.insert(k.into(), v.into());
            }
        }
        Ok(values)
    }
    pub async fn logs(&self, d: &Deployment, keys: &[String]) -> Result<String> {
        let mut vars = self.values(d, keys).await?;
        for (i, pw) in vars
            .values()
            .filter_map(|s| {
                s.split_once("://")?
                    .1
                    .split_once('@')?
                    .0
                    .split_once(':')
                    .map(|v| v.1.to_string())
            })
            .collect::<Vec<_>>()
            .into_iter()
            .enumerate()
        {
            vars.insert(format!(".password{i}"), pw);
        }
        let output = self
            .cli()
            .args(["logs", "--tail", "200", &d.container_id])
            .output()
            .await?;
        ensure!(output.status.success(), "Could not read Docker logs");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(policy::redact(&text, vars.values())
            .lines()
            .map(policy::clean)
            .collect::<Vec<_>>()
            .join("\n"))
    }
    pub async fn shell(&self, d: &Deployment) -> Result<()> {
        self.verify(d).await?;
        let status = self
            .cli()
            .args([
                "exec",
                "-it",
                "--user",
                "1000:1000",
                &d.container_id,
                "/bin/sh",
            ])
            .stdin(Stdio::inherit())
            .status()
            .await?;
        ensure!(
            status.success(),
            "The shell exited with an error. Verify that /bin/sh exists in the running image"
        );
        Ok(())
    }
    pub async fn stats(&self, d: &Deployment) -> Result<serde_json::Value> {
        self.verify(d).await?;
        let out = self
            .cli()
            .args([
                "stats",
                "--no-stream",
                "--format",
                "{{json .}}",
                &d.container_id,
            ])
            .output()
            .await?;
        ensure!(out.status.success(), "Could not retrieve Docker statistics");
        Ok(serde_json::from_slice(&out.stdout)?)
    }
}

fn restricted(limits: &Limits) -> HostConfig {
    HostConfig {
        privileged: Some(false),
        memory: Some(limits.memory as i64),
        memory_swap: Some(limits.memory as i64),
        nano_cpus: Some((limits.cpu * 1e9) as i64),
        pids_limit: Some(limits.pids),
        cap_drop: Some(vec!["ALL".into()]),
        security_opt: Some(vec!["no-new-privileges=true".into()]),
        init: Some(true),
        ipc_mode: Some("private".into()),
        log_config: Some(HostConfigLogConfig {
            typ: Some("local".into()),
            config: Some(HashMap::from([
                ("max-size".into(), "5m".into()),
                ("max-file".into(), "2".into()),
            ])),
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_config_is_restricted() -> Result<()> {
        let limits = Limits::new(None, None)?;
        let host = restricted(&limits);
        assert_eq!(host.privileged, Some(false));
        assert!(host.binds.is_none() && host.mounts.is_none() && host.cap_add.is_none());
        assert_eq!(host.cap_drop, Some(vec!["ALL".to_owned()]));
        assert_eq!(
            host.security_opt,
            Some(vec!["no-new-privileges=true".into()])
        );
        assert_eq!(host.memory, Some(1024 * 1024 * 1024));
        assert_eq!(host.pids_limit, Some(256));
        assert_eq!(host.nano_cpus, Some(1_000_000_000));
        assert_eq!(host.ipc_mode.as_deref(), Some("private"));
        assert!(host.pid_mode.is_none() && host.port_bindings.is_none());
        Ok(())
    }

    #[test]
    fn ownership_requires_both_labels() -> Result<()> {
        let plan = Plan {
            limits: Some(Limits::new(None, None)?),
            internal_port: Some(8080),
            external_port: Some(18080),
            ..Plan::default()
        };
        let d = Deployment::new("one".into(), "current".into(), &plan)?;
        let mut labels = d.labels();
        assert!(d.check(Some(&labels)).is_ok());
        labels.insert(OP.into(), "previous".into());
        assert!(d.check(Some(&labels)).is_err());
        assert!(d.check(None).is_err());
        Ok(())
    }
}
