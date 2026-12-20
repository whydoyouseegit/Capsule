use super::*;
fn launch_hint(r: &Report) -> Option<String> {
    // A suggested command is copyable in several shells. Omit it for unusual paths.
    let safe = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
    };
    let mut command = if let Some(url) = r.origin.repository_url.as_deref() {
        let repo = url
            .trim_start_matches("https://github.com/")
            .trim_end_matches(".git");
        let mut cmd = format!("cap run {repo}");
        if let Some(sha) = &r.origin.commit {
            cmd.push_str(&format!(
                " --commit {}",
                sha.chars().take(12).collect::<String>()
            ));
        }
        cmd
    } else {
        let cwd = std::env::current_dir().ok()?.canonicalize().ok()?;
        let relative = std::path::Path::new(&r.origin.source)
            .strip_prefix(cwd)
            .ok()?;
        let path = relative.to_str()?.replace('\\', "/");
        if !safe(&path) {
            return None;
        }
        if path.is_empty() {
            "cap run .".to_string()
        } else {
            format!("cap run ./{path}")
        }
    };
    if r.origin.path != "." {
        if !safe(&r.origin.path) || r.origin.path.starts_with('-') {
            return None;
        }
        command.push_str(&format!(" --path {}", r.origin.path));
    }
    Some(format!("{command} --add-env"))
}

impl Ui {
    pub fn plan(&self, r: &Report) {
        let p = &r.project;
        if let Some(url) = r.origin.repository_url.as_deref() {
            self.field(
                "Repository",
                url.trim_start_matches("https://github.com/")
                    .trim_end_matches(".git"),
            );
        }
        if let Some(b) = &r.branch {
            self.field("Branch", b);
        }
        if !self.verbose {
            self.message(&format!("\n  {}", self.paint(&p.name, PRIMARY)));
            if let Some(sha) = &r.origin.commit {
                self.field("Commit", &sha.chars().take(7).collect::<String>());
            }
            self.field("Runtime", &p.runtime());
            if let Some(f) = &p.framework {
                self.field("Framework", f);
            }
            if let Some(m) = &p.manager {
                self.field("Manager", m);
            }
            if let Some(port) = p.internal_port {
                let mapping = match p.external_port {
                    Some(host) if host != port => format!("{host} -> {port}"),
                    _ => port.to_string(),
                };
                self.field("Port", &mapping);
            }
            if !self.minimal {
                for f in &p.infrastructure {
                    self.field(
                        f.kind.map_or("Database", |k| k.provider().title),
                        &format!("{:?}", f.confidence),
                    );
                }
                let required = p.environment.values().filter(|v| v.required).count();
                self.field(
                    "Environment",
                    &format!(
                        "{} detected, {required} required, {} missing",
                        p.environment.len(),
                        r.missing.len()
                    ),
                );
                for k in r.missing.iter().take(5) {
                    self.message(&format!("  ! {k}"))
                }
                if r.missing.len() > 5 {
                    self.message("  See --output detailed for all variables");
                }
            }
            if !r.will_generate.is_empty() {
                self.field(
                    "On launch",
                    &format!("Generate {}", r.will_generate.join(", ")),
                );
            }
            if !r.inspect {
                for (key, cmd) in [
                    ("Install", &p.install),
                    ("Build", &p.build),
                    ("Start", &p.start),
                ] {
                    if let Some(c) = cmd {
                        self.field(key, c);
                    }
                }
                if p.language == "Docker" {
                    self.field(
                        "Docker",
                        &format!(
                            "{} / {} RUN instructions",
                            p.image.clone().unwrap_or_else(|| p.bases.join(", ")),
                            p.run_steps
                        ),
                    );
                }
                self.field("Build network", r.build_network);
                self.field("App network", r.runtime_network);
                self.warning(r.warning);
            }
            for s in &p.managed {
                self.field(
                    "Managed",
                    &format!(
                        "{} {} / {} / {} storage",
                        s.kind.provider().title,
                        s.version,
                        if s.kind.cache() { "cache" } else { &s.database },
                        if s.persistent {
                            "persistent"
                        } else {
                            "temporary"
                        }
                    ),
                );
            }
            if let Some(m) = &p.migration {
                self.field(&m.tool, &m.command);
            }
            for w in &p.warnings {
                self.warning(w);
            }
            if r.inspect
                && p.runnable
                && let Some(hint) = launch_hint(r)
            {
                self.message(&format!("\n  {hint}"));
            }
            return;
        }
        for f in &p.infrastructure {
            self.field(
                f.kind.map_or("Database", |k| k.provider().title),
                &format!(
                    "{:?}  {}",
                    f.confidence,
                    f.evidence.iter().cloned().collect::<Vec<_>>().join(", ")
                ),
            );
        }
        for s in &p.managed {
            self.field("Managed", &s.image());
        }
        if let Some(m) = &p.migration {
            self.field(&m.tool, &m.command);
        }
        self.message(&format!("\n  {}", self.paint("Execution plan", PRIMARY)));
        let source = r
            .origin
            .source
            .strip_prefix(r"\\?\")
            .unwrap_or(&r.origin.source);
        self.field("Source", source);
        if r.origin.path != "." {
            self.field("Application", &r.origin.path);
        }
        if let Some(sha) = &r.origin.commit {
            self.field("Commit", sha);
        }
        self.field("Name", &p.name);
        self.field("Runtime", &p.runtime());
        for (label, val) in [
            ("Framework", &p.framework),
            ("Manager", &p.manager),
            ("Service", &p.service),
            ("Image", &p.image),
            ("Install", &p.install),
            ("Build", &p.build),
            ("Start", &p.start),
        ] {
            if let Some(v) = val {
                self.field(label, v);
            }
        }
        if !p.bases.is_empty() {
            self.field("Base images", &p.bases.join(", "));
        }
        if p.language == "Docker" && p.image.is_none() {
            self.field("Dockerfile", &format!("{} RUN instructions", p.run_steps));
        }
        if let (Some(internal), Some(port)) = (p.internal_port, p.external_port) {
            self.field("Port", &format!("127.0.0.1:{port} -> {internal}/tcp"));
        }
        self.field("Confidence", &format!("{}% (rule score)", p.confidence));
        if let Some(limits) = &p.limits {
            self.field(
                "Limits",
                &format!(
                    "{} CPU, {} MiB, {} PIDs",
                    limits.cpu,
                    limits.memory >> 20,
                    limits.pids
                ),
            );
        }
        if !p.services.is_empty() {
            self.field(
                "Possible use",
                &p.services.iter().cloned().collect::<Vec<_>>().join(", "),
            );
        }
        self.variables(&p.environment, &r.provided);
        if !r.missing.is_empty() {
            self.warning(&format!("Missing variables: {}", r.missing.join(", ")));
        }
        for warning in &p.warnings {
            self.warning(warning);
        }
        if p.runnable {
            self.field("Build network", r.build_network);
            self.field("App network", r.runtime_network);
            self.warning(r.warning);
        } else {
            self.warning("Automatic launch unavailable");
        }
    }
    pub fn variables(&self, vars: &Variables, provided: &[String]) {
        for (k, v) in vars {
            let source = v
                .from
                .as_deref()
                .map(str::to_owned)
                .unwrap_or_else(|| v.sources.iter().cloned().collect::<Vec<_>>().join(", "));
            let state = if v.state == "Missing" && provided.contains(k) {
                "Provided"
            } else {
                &v.state
            };
            let summary = format!(
                "{} · {} · {} · {}",
                state, v.requirement, v.sensitivity, v.scope
            );
            let summary = if self.ascii {
                summary.replace('·', "/")
            } else {
                summary
            };
            self.field(k, &summary);
            if self.verbose || v.state == "Managed" {
                self.message(&self.paint(
                    &format!(
                        "    {}",
                        truncate_str(&source, self.width.saturating_sub(6), "~")
                    ),
                    MUTED,
                ));
            }
        }
    }
}
