use super::*;

pub(super) fn check_package(name: &str, version: &str) -> Result<()> {
    let valid = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && !s.contains("..")
    };
    let scoped = name
        .strip_prefix('@')
        .and_then(|n| n.split_once('/'))
        .is_some_and(|(scope, pkg)| valid(scope) && valid(pkg));
    ensure!(
        (scoped || valid(name))
            && name.len() <= 214
            && version.len() <= 48
            && version
                .split('.')
                .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        "Use an ordinary package name and a numeric version pin"
    );
    Ok(())
}

pub(super) fn dependency(root: &Path, c: &Change) -> Result<(&'static str, String)> {
    let update = c.kind == "update_dependency";
    let name = c.target.as_str();
    let v = c.value.as_str();
    if root.join("package.json").is_file() {
        ensure!(
            semver::Version::parse(v).is_ok(),
            "Use a full npm version such as 1.2.3"
        );
        ensure!(
            ![
                "package-lock.json",
                "pnpm-lock.yaml",
                "yarn.lock",
                "npm-shrinkwrap.json"
            ]
            .iter()
            .any(|p| root.join(p).exists()),
            "Update the dependency and lockfile together in a reviewed package manager session"
        );
        let mut pkg = package(root)?;
        ensure!(
            pkg["dependencies"].is_null() || pkg["dependencies"].is_object(),
            "Invalid dependencies map"
        );
        ensure!(
            pkg["devDependencies"][name].is_null()
                && pkg["optionalDependencies"][name].is_null()
                && pkg["dependencies"].get(name).is_some() == update,
            "Use add for missing runtime dependencies and update for existing ones"
        );
        pkg["dependencies"][name] = json!(v);
        return Ok((
            "package.json",
            format!("{}\n", serde_json::to_string_pretty(&pkg)?),
        ));
    }
    let mut req = read(root, "requirements.txt")?
        .context("This action requires package.json or requirements.txt")?;
    ensure!(
        !name.starts_with('@') && !root.join("poetry.lock").is_file(),
        "Use a Python package name and review lockfiles separately"
    );
    let normalized = |s: &str| s.to_ascii_lowercase().replace(['.', '_'], "-");
    let mut matches = req.lines().filter(|line| {
        let start = line
            .trim_start()
            .split(|c: char| !c.is_ascii_alphanumeric() && !".-_".contains(c))
            .next()
            .unwrap_or("");
        normalized(start) == normalized(name)
    });
    let old = matches.next();
    ensure!(
        matches.next().is_none() && old.is_some() == update,
        "Select a single existing requirement for update, or a new one for add"
    );
    let pin = format!("{name}=={v}");
    if let Some(old) = old {
        ensure!(
            old.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_!=<>,~".contains(&c)),
            "Edit conditional, hashed or annotated requirements manually"
        );
        let mut out = String::new();
        for line in req.split_inclusive('\n') {
            if let Some(end) = line
                .strip_prefix(old)
                .filter(|tail| matches!(*tail, "" | "\r\n" | "\n"))
            {
                out.push_str(&pin);
                out.push_str(end);
            } else {
                out.push_str(line);
            }
        }
        req = out;
    } else {
        if !req.is_empty() && !req.ends_with('\n') {
            req.push('\n');
        }
        req.push_str(&pin);
        req.push('\n');
    }
    Ok(("requirements.txt", req))
}

pub(super) fn replace(root: &Path, c: &Change) -> Result<String> {
    ensure!(
        detect::files(root)?.binary_search(&c.target).is_ok(),
        "Use the exact case and relative path of an existing source file"
    );
    let text = read(root, &c.target)?.context("Text patches require an existing file")?;
    let needle = &c.original;
    ensure!(
        text.matches(needle).count() == 1,
        "Expected a unique literal match. Refresh the source and review the exact text"
    );
    Ok(text.replacen(needle, &c.value, 1))
}

// An existing image can have its own filesystem layout. Require evidence that
// the project is copied to /app before changing its working directory without
// a manual review. Other layouts need an explicit decision.
fn copied_to_app(file: &str, value: &str) -> bool {
    let mut trusted_base = false;
    let mut in_app = false;
    let mut copied = false;
    for line in file.lines() {
        let Some((op, args)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        let args = args.trim();
        match op.to_ascii_uppercase().as_str() {
            "FROM" => {
                trusted_base = args.split_ascii_whitespace().next().is_some_and(|image| {
                    !image.contains('/')
                        && (image.starts_with("node:") || image.starts_with("python:"))
                });
                copied = false;
                in_app = false;
            }
            "WORKDIR" => in_app = args.trim_end_matches('/') == "/app",
            "RUN" => trusted_base = false,
            "COPY" => {
                let words = args.split_ascii_whitespace().collect::<Vec<_>>();
                let [from, to] = words.as_slice() else {
                    return false;
                };
                if from.starts_with('-') {
                    return false;
                }
                let under_app =
                    matches!(*to, "/app" | "/app/") || (in_app && matches!(*to, "." | "./"));
                copied |= under_app && (value == "." || matches!(*from, "." | "./"));
            }
            _ => (),
        }
    }
    trusted_base && copied
}

pub(super) fn workdir(root: &Path, value: &str) -> Result<(String, bool)> {
    ensure!(
        root.join(value).is_dir(),
        "Choose an existing application subdirectory"
    );
    let path = if value == "." {
        "/app".to_owned()
    } else {
        format!("/app/{value}")
    };
    let (mut file, auto) = if let Some(original) = read(root, "Dockerfile")? {
        let auto = copied_to_app(&original, value);
        (original, auto)
    } else {
        (detect::docker::generate(&plan(root)?, root)?, true)
    };
    let last_workdir = file
        .lines()
        .rev()
        .filter_map(|s| s.trim().split_once(char::is_whitespace))
        .take_while(|(op, _)| !op.eq_ignore_ascii_case("FROM"))
        .find(|(op, _)| op.eq_ignore_ascii_case("WORKDIR"));
    ensure!(
        last_workdir.is_none_or(|(_, dir)| dir.trim() != path),
        "The work directory is already configured"
    );
    // Place the directive last to preserve every COPY and RUN destination.
    if !file.ends_with('\n') {
        file.push('\n');
    }
    file.push_str(&format!("WORKDIR {path}\n"));
    Ok((
        file,
        auto && !detect::COMPOSE.iter().any(|name| root.join(name).exists()),
    ))
}
