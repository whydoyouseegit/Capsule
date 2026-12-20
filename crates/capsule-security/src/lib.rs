use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("Policy refused {0}")]
pub struct Policy(pub String);

pub fn name(value: &str) -> Result<String> {
    ensure!(
        (1..=63).contains(&value.len())
            && value.starts_with(|c: char| c.is_ascii_alphanumeric())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
        "Use an alphanumeric name with up to 63 letters, digits, dots, underscores or hyphens"
    );
    Ok(value.into())
}

pub fn key(value: &str) -> Result<String> {
    ensure!(
        value.len() <= 128
            && value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "Invalid environment key. Use letters, digits and underscores"
    );
    Ok(value.into())
}

pub fn secret(key: &str) -> bool {
    let k = key.to_ascii_uppercase();
    [
        "PASSWORD",
        "PASSWD",
        "SECRET",
        "TOKEN",
        "CREDENTIAL",
        "PRIVATE",
        "API_KEY",
        "APIKEY",
        "ACCESS_KEY",
        "AUTH",
        "DATABASE_URL",
        "DATABASE_DIRECT_URL",
        "DIRECT_URL",
        "MYSQL_URL",
        "MONGO_URI",
        "MONGODB_URI",
        "VALKEY_URL",
        "MARIADB_URL",
        "POSTGRES_URL",
        "REDIS_URL",
        "DSN",
        "CONNECTION_STRING",
    ]
    .iter()
    .any(|s| k.contains(s))
        || k.ends_with("_KEY")
        || k.ends_with("_PASS")
}

pub fn can_generate(key: &str) -> bool {
    matches!(
        key,
        "JWT_SECRET"
            | "SESSION_SECRET"
            | "COOKIE_SECRET"
            | "SECRET_KEY"
            | "APP_SECRET"
            | "CSRF_SECRET"
            | "SIGNING_SECRET"
            | "DJANGO_SECRET_KEY"
            | "FLASK_SECRET_KEY"
            | "AUTH_SECRET"
            | "NEXTAUTH_SECRET"
    )
}

pub fn relative(path: &Path) -> Result<()> {
    let text = path.to_string_lossy();
    let local = path
        .components()
        .all(|c| matches!(c, Component::CurDir | Component::Normal(_)));
    ensure!(
        !text.is_empty() && local && !text.contains(':') && (cfg!(windows) || !text.contains('\\')),
        Policy("a path outside the project. Use a relative application directory".into())
    );
    Ok(())
}

pub fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

pub fn port(value: &str) -> Result<u16> {
    let p = value.parse::<u16>().ok().filter(|&p| p > 0);
    p.ok_or_else(|| anyhow::anyhow!("Port must be between 1 and 65535"))
}

pub fn memory(value: &str) -> Result<u64> {
    let upper = value.trim().to_ascii_uppercase();
    let i = upper
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(upper.len());
    let (n, unit) = upper.split_at(i);
    let factor = match unit {
        "" | "B" => 1,
        "K" | "KB" | "KIB" => 1024,
        "M" | "MB" | "MIB" => 1024 * 1024,
        "G" | "GB" | "GIB" => 1024 * 1024 * 1024,
        _ => bail!("Use a memory size such as 512M or 2G"),
    };
    n.parse::<u64>()
        .ok()
        .and_then(|v| v.checked_mul(factor))
        .filter(|v| (64 * 1024 * 1024..=16 * 1024 * 1024 * 1024).contains(v))
        .ok_or_else(|| anyhow::anyhow!("Memory must be between 64M and 16G"))
}

pub fn cpu(v: &str) -> Result<f64> {
    v.parse::<f64>()
        .ok()
        .filter(|v| (0.1..=8.0).contains(v))
        .ok_or_else(|| anyhow::anyhow!("CPU must be between 0.1 and 8"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Limits {
    pub memory: u64,
    pub cpu: f64,
    pub pids: i64,
}

impl Limits {
    pub fn new(mem: Option<u64>, cpus: Option<f64>) -> Result<Self> {
        let memory = mem.unwrap_or(1024 * 1024 * 1024);
        let cpu = cpus.unwrap_or(1.0);
        self::memory(&memory.to_string())?;
        self::cpu(&cpu.to_string())?;
        Ok(Self {
            memory,
            cpu,
            pids: 256,
        })
    }
}

// Permit direct argv only. Project scripts run inside the image.
pub fn argv(command: &str) -> Result<Vec<String>> {
    ensure!(
        !command.is_empty()
            && command.len() <= 1024
            && command
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" _./-:=@,+".contains(&b))
            && !command.trim().is_empty(),
        Policy(
            "a complex command. Use a script in the project and a simple command with arguments"
                .into()
        )
    );
    for token in command.split_ascii_whitespace() {
        let field = token.split_once('=').map(|(k, _)| k).unwrap_or(token);
        let option = field.trim_start_matches('-').replace('-', "_");
        ensure!(
            !((field.starts_with("--") || token.contains('=')) && secret(&option))
                && !(token.contains("://") && token.contains('@')),
            Policy("inline credential arguments. Pass values with --env-file or --add-env".into())
        );
    }
    Ok(command
        .split_ascii_whitespace()
        .map(str::to_owned)
        .collect())
}

pub fn excluded(file: &str, build: bool) -> bool {
    let s = file.to_ascii_lowercase();
    if matches!(
        s.as_str(),
        ".env.example"
            | ".env.template"
            | ".env.sample"
            | "capsule.yaml"
            | "compose.yml"
            | "compose.yaml"
            | "docker-compose.yml"
            | "docker-compose.yaml"
    ) {
        return build;
    }
    matches!(
        s.as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | ".github"
            | ".ssh"
            | ".aws"
            | ".azure"
            | ".gnupg"
            | ".docker"
            | ".config"
            | ".kube"
            | ".npmrc"
            | ".pypirc"
            | ".netrc"
            | ".yarnrc"
            | ".yarnrc.yml"
            | ".git-credentials"
            | ".gitconfig"
            | ".ds_store"
            | "thumbs.db"
            | "desktop.ini"
            | "node_modules"
            | ".venv"
            | "venv"
            | "target"
            | "__pycache__"
            | ".next"
            | ".idea"
            | ".vscode"
            | "id_rsa"
            | "id_ed25519"
            | "credentials"
            | "credentials.json"
            | "secrets"
            | "secrets.json"
            | "auth.json"
            | "pip.conf"
    ) || s.starts_with(".env")
        || s.starts_with("id_ecdsa")
        || s.ends_with(".dockerignore")
        || [
            ".pem",
            ".key",
            ".pfx",
            ".p12",
            ".kdbx",
            ".env",
            ".sqlite",
            ".sqlite3",
            ".db",
            ".log",
            ".jks",
            ".keystore",
        ]
        .iter()
        .any(|ext| s.ends_with(ext))
}

pub const IGNORE: &str = ".git\n**/.git\n.env*\n**/.env*\n**/*.pem\n**/*.key\n**/.ssh\n**/.aws\n**/node_modules\n**/.venv\n**/.DS_Store\ncapsule.yaml\nDockerfile\n.dockerignore\n";

pub fn clean(value: &str) -> String {
    value
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(*ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .collect()
}

pub fn redact(text: &str, values: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut out = text.to_owned();
    let mut values: Vec<_> = values.into_iter().collect();
    values.sort_by_key(|s| std::cmp::Reverse(s.as_ref().len()));
    for v in values {
        if !v.as_ref().is_empty() {
            out = out.replace(v.as_ref(), "[redacted]");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits() {
        assert_eq!(memory("2G").ok(), Some(2147483648));
        for v in ["64", "-2M", "9999999999999999G", "7T"] {
            assert!(memory(v).is_err());
        }
        for v in ["0", "-1", "65536", "1/tcp"] {
            assert!(port(v).is_err());
        }
        assert!(cpu("NaN").is_err());
    }
    #[test]
    fn safety() {
        assert!(relative(Path::new("../private")).is_err());
        assert!(argv("npm start\nUSER root").is_err());
        assert!(argv("server --api-key=credential").is_err());
        assert!(argv("server --password credential").is_err());
        assert!(excluded(".env.local", false));
        assert!(excluded(".env.template", true));
        assert!(!can_generate("OPENAI_API_KEY"));
        assert_eq!(redact("x=secret", ["secret"]), "x=[redacted]");
    }
}
