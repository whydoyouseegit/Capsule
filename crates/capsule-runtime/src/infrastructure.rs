use super::*;
use capsule_services::Managed;

const KIND: &str = "io.capsule.service";
fn labels(d: &Deployment, s: &Managed) -> HashMap<String, String> {
    HashMap::from([
        (OWNER.into(), d.id.clone()),
        (OP.into(), s.operation.clone()),
        (KIND.into(), s.spec.kind.name().into()),
    ])
}
fn check(d: &Deployment, s: &Managed, l: Option<&HashMap<String, String>>) -> Result<()> {
    ensure!(
        l.is_some_and(|m| labels(d, s).iter().all(|(k, v)| m.get(k) == Some(v))),
        Policy("a service with mismatched ownership".into())
    );
    Ok(())
}
impl Engine {
    pub async fn orphans(&self, tracked: &[&Deployment]) -> Result<Vec<String>> {
        let list = self
            .docker
            .list_containers(Some(
                ListContainersOptionsBuilder::default()
                    .all(true)
                    .filters(&HashMap::from([("label", vec![OWNER])]))
                    .build(),
            ))
            .await?;
        let mut ids = vec![];
        for c in list {
            let Some(id) = c.id else { continue };
            if !tracked.iter().any(|d| {
                d.container_id == id
                    || d.relay_id == id
                    || d.services.iter().any(|s| s.container_id == id)
            }) {
                ids.push(id);
            }
        }
        Ok(ids)
    }
    pub(super) fn check_network(&self, d: &Deployment, n: &NetworkInspect) -> Result<()> {
        let op = d.network_operation.as_ref().unwrap_or(&d.operation);
        ensure!(
            n.internal == Some(true)
                && n.labels
                    .as_ref()
                    .is_some_and(|m| m.get(OWNER) == Some(&d.id) && m.get(OP) == Some(op)),
            Policy("an external or unowned network".into())
        );
        Ok(())
    }
    pub(super) async fn verify_network(&self, d: &Deployment) -> Result<()> {
        self.check_network(d, &self.docker.inspect_network(&d.network_id, None).await?)
    }
    async fn info(&self, d: &Deployment, s: &Managed) -> Result<Option<ContainerInspectResponse>> {
        let name = if s.container_id.is_empty() {
            s.handle()
        } else {
            s.container_id.clone()
        };
        match self.docker.inspect_container(&name, None).await {
            Ok(c) => {
                check(d, s, c.config.as_ref().and_then(|v| v.labels.as_ref()))?;
                ensure!(
                    s.container_id.is_empty() || c.id.as_ref() == Some(&s.container_id),
                    "Service ID changed"
                );
                Ok(Some(c))
            }
            Err(e) if absent(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    async fn id(&self, d: &Deployment, s: &Managed) -> Result<String> {
        self.info(d, s).await?.and_then(|v| v.id).context(
            "Service container missing. Inspect cap services and restore from the retained volume",
        )
    }
    pub async fn provision(
        &self,
        d: &Deployment,
        s: &mut Managed,
        env: Values,
        config: &Path,
    ) -> Result<()> {
        self.verify_network(d).await?;
        let p = s.spec.kind.provider();
        let image = self
            .local_image(&s.spec.image(), config, false)
            .await?
            .id
            .context("Missing service image")?;
        let mut host = restricted(&Limits {
            cpu: 1.0,
            memory: 1024 << 20,
            pids: 256,
        });
        host.network_mode = Some(d.network_id.clone());
        if let Some(name) = &s.volume {
            let vol = self
                .docker
                .create_volume(VolumeCreateRequest {
                    name: Some(name.clone()),
                    labels: Some(labels(d, s)),
                    ..Default::default()
                })
                .await?;
            check(d, s, Some(&vol.labels))?;
            ensure!(
                vol.driver == "local" && vol.options.is_empty(),
                Policy("an external service volume".into())
            );
            host.mounts = Some(vec![Mount {
                target: Some(p.volume.into()),
                source: Some(name.clone()),
                typ: Some(MountType::VOLUME),
                ..Default::default()
            }]);
        }
        let mut aliases = vec![p.name.to_owned()];
        if let Some(alias) = &s.spec.alias {
            aliases.push(alias.clone());
        }
        let endpoints = HashMap::from([(
            d.network_id.clone(),
            EndpointSettings {
                aliases: Some(aliases),
                ..Default::default()
            },
        )]);
        let body = ContainerCreateBody {
            image: Some(image),
            user: Some(p.user.into()),
            labels: Some(labels(d, s)),
            env: Some(env.iter().map(|(k, v)| format!("{k}={v}")).collect()),
            networking_config: Some(NetworkingConfig {
                endpoints_config: Some(endpoints),
            }),
            cmd: p
                .command
                .map(|script| vec!["sh".into(), "-ec".into(), script.into()]),
            healthcheck: Some(HealthConfig {
                test: Some(vec!["CMD-SHELL".into(), p.probe.into()]),
                interval: Some(15_000_000_000),
                timeout: Some(10_000_000_000),
                retries: Some(4),
                start_period: Some(60_000_000_000),
                ..Default::default()
            }),
            host_config: Some(host),
            ..Default::default()
        };
        s.container_id = self
            .docker
            .create_container(
                Some(
                    CreateContainerOptionsBuilder::default()
                        .name(&s.handle())
                        .build(),
                ),
                body,
            )
            .await
            .map_err(|_| {
                anyhow::anyhow!(
                    "Docker refused the {} service. Check the image and volume",
                    p.title
                )
            })?
            .id;
        self.service_start(d, s).await?;
        s.initialized = true;
        Ok(())
    }
    async fn execute(&self, id: &str, script: &str) -> Result<bool> {
        Ok(timeout(
            Duration::from_secs(30),
            self.cli()
                .args(["exec", id, "sh", "-ec", script])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
        )
        .await
        .context("Service probe timed out")??
        .success())
    }
    pub async fn service_start(&self, d: &Deployment, s: &Managed) -> Result<()> {
        self.verify_network(d).await?;
        let id = self.id(d, s).await?;
        let p = s.spec.kind.provider();
        if self.service_state(d, s).await? != "Running" {
            self.docker
                .start_container(&id, None)
                .await
                .map_err(|_| anyhow::anyhow!("Cannot start {}. Check cap service logs", p.title))?;
        }
        let start = Instant::now();
        let mut init = if s.initialized { None } else { p.init };
        loop {
            if self.execute(&id, p.probe).await? {
                return Ok(());
            }
            ensure!(
                self.service_state(d, s).await? == "Running",
                "{} exited before authenticated readiness. Verify image permissions and available memory",
                p.title
            );
            if let Some(script) = init
                && self.execute(&id, script).await?
            {
                init = None;
                continue;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(240),
                "{} did not accept the generated application credentials in time. Check service logs and storage",
                p.title
            );
            sleep(Duration::from_secs(1)).await;
        }
    }
    pub(super) async fn service_diagnostics(&self, d: &Deployment) -> Vec<serde_json::Value> {
        let mut states = Vec::new();
        for service in &d.services {
            let info = self
                .info(d, service)
                .await
                .ok()
                .flatten()
                .and_then(|i| i.state);
            states.push(serde_json::json!({"provider":service.spec.kind,"version":service.spec.version,"running":info.as_ref().and_then(|x|x.running),"health":info.and_then(|x|x.health).and_then(|h|h.status)}));
        }
        states
    }
    pub async fn service_state(&self, d: &Deployment, s: &Managed) -> Result<&'static str> {
        Ok(match self.info(d, s).await? {
            None => "Missing",
            Some(c) if c.state.as_ref().is_some_and(|v| v.running == Some(true)) => "Running",
            _ => "Stopped",
        })
    }
    pub async fn service_stop(&self, d: &Deployment, s: &Managed) -> Result<()> {
        if self.service_state(d, s).await? == "Running" {
            self.docker
                .stop_container(
                    &self.id(d, s).await?,
                    Some(StopContainerOptionsBuilder::default().t(30).build()),
                )
                .await?;
        }
        Ok(())
    }
    pub async fn remove_service(&self, d: &Deployment, s: &Managed, purge: bool) -> Result<()> {
        if let Some(id) = self.info(d, s).await?.and_then(|c| c.id) {
            self.service_stop(d, s).await?;
            self.docker
                .remove_container(
                    &id,
                    Some(RemoveContainerOptionsBuilder::default().v(true).build()),
                )
                .await?;
        }
        if purge && let Some(name) = &s.volume {
            let volume = match self.docker.inspect_volume(name).await {
                Err(e) if absent(&e) => return Ok(()),
                res => res?,
            };
            check(d, s, Some(&volume.labels))?;
            self.docker
                .remove_volume(name, None::<RemoveVolumeOptions>)
                .await?;
        }
        Ok(())
    }
    pub async fn storage_bytes(&self, d: &Deployment, s: &Managed) -> Result<u64> {
        let id = self.id(d, s).await?;
        let out = self
            .cli()
            .args(["exec", &id, "du", "-sk", s.spec.kind.provider().volume])
            .output()
            .await?;
        ensure!(out.status.success(), "Cannot measure storage");
        Ok(String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .context("Storage measurement missing")?
            .parse::<u64>()?
            * 1024)
    }
    pub async fn service_logs(&self, d: &Deployment, s: &Managed) -> Result<String> {
        let c = self.info(d, s).await?.context("Service missing")?;
        let env = c.config.and_then(|v| v.env).unwrap_or_default();
        let out = self
            .cli()
            .args(["logs", "--tail", "200", &c.id.context("Service missing")?])
            .output()
            .await?;
        ensure!(out.status.success(), "Cannot read service logs");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(policy::redact(
            &text,
            env.iter().filter_map(|s| s.split_once('=').map(|p| p.1)),
        )
        .lines()
        .map(policy::clean)
        .collect::<Vec<_>>()
        .join("\n"))
    }
    pub async fn service_console(&self, d: &Deployment, s: &Managed, connect: bool) -> Result<()> {
        let id = self.id(d, s).await?;
        let mut c = self.cli();
        c.args(["exec", "-it", &id, "sh"]);
        if connect {
            c.args(["-ec", s.spec.kind.provider().connect]);
        }
        ensure!(
            c.stdin(Stdio::inherit()).status().await?.success(),
            "Service console exited unsuccessfully"
        );
        Ok(())
    }

    pub(super) async fn cleanup_migration(&self, d: &Deployment) -> Result<()> {
        if d.migration.is_some()
            && let Some(id) = self
                .owned(d, &d.handle("migration"))
                .await?
                .and_then(|c| c.id)
        {
            self.docker
                .remove_container(
                    &id,
                    Some(RemoveContainerOptionsBuilder::default().force(true).build()),
                )
                .await?;
        }
        Ok(())
    }
    pub async fn migrate(&self, d: &Deployment, env: &Values) -> Result<()> {
        self.verify_network(d).await?;
        let m = d
            .migration
            .as_ref()
            .context("No supported migration command detected")?;
        let verified = capsule_services::migrations::Migration::new(&m.tool, &m.command)?;
        let mut dbs = d.services.iter().filter(|s| s.spec.kind.sql());
        let db = dbs
            .next()
            .context("Migrations require a managed SQL database. External targets are blocked")?;
        ensure!(
            dbs.next().is_none(),
            "Select a single managed migration target"
        );
        self.service_start(d, db).await?;
        let vars: Vec<_> = db
            .bindings
            .keys()
            .filter_map(|k| env.get(k).map(|v| format!("{k}={v}")))
            .collect();
        ensure!(!vars.is_empty(), "No managed database bindings available");
        let mut host = restricted(&d.limits);
        host.network_mode = Some(d.network_id.clone());
        let body = ContainerCreateBody {
            image: Some(d.image_id.clone()),
            user: Some("1000:1000".into()),
            labels: Some(d.labels()),
            env: Some(vars),
            entrypoint: Some(policy::argv(&verified.command)?),
            cmd: Some(vec![]),
            host_config: Some(host),
            ..Default::default()
        };
        let job = async {
            let id = self
                .docker
                .create_container(
                    Some(
                        CreateContainerOptionsBuilder::default()
                            .name(&d.handle("migration"))
                            .build(),
                    ),
                    body,
                )
                .await
                .map_err(|_| anyhow::anyhow!("Cannot create migration container"))?
                .id;
            self.docker.start_container(&id, None).await.map_err(|_| {
                anyhow::anyhow!("Migration tool unavailable. Include it in the application image")
            })?;
            loop {
                let state = self
                    .owned(d, &id)
                    .await?
                    .and_then(|c| c.state)
                    .context("Migration container is missing")?;
                if state.running != Some(true) {
                    ensure!(
                        state.exit_code == Some(0),
                        "{} migration failed (exit {}). Check the schema, tool and managed bindings. Data was preserved",
                        m.tool,
                        state.exit_code.unwrap_or(-1)
                    );
                    return Ok(());
                }
                sleep(Duration::from_millis(300)).await;
            }
        };
        let res = tokio::select! {r=timeout(Duration::from_secs(300),job)=>r.unwrap_or_else(|_|Err(anyhow::anyhow!("Migration timed out"))),_=tokio::signal::ctrl_c()=>Err(anyhow::anyhow!("Interrupted by Ctrl+C"))};
        self.cleanup_migration(d).await?;
        res
    }
}
