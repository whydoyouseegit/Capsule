use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Migration {
    pub tool: String,
    pub command: String,
}
impl Migration {
    pub fn new(tool: &str, command: &str) -> Result<Self> {
        let args = capsule_security::argv(command)?;
        let first = args.first().map(String::as_str).unwrap_or_default();
        ensure!(
            !matches!(
                first,
                "npx" | "bunx" | "curl" | "wget" | "sh" | "bash" | "env"
            ) && !command
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .any(|s| matches!(
                    s,
                    "reset"
                        | "drop"
                        | "force"
                        | "push"
                        | "rollback"
                        | "down"
                        | "destroy"
                        | "truncate"
                        | "install"
                        | "dlx"
                        | "exec"
                )),
            "Unsafe migration command. Use a forward migration with already installed tools"
        );
        Ok(Self {
            tool: tool.into(),
            command: command.into(),
        })
    }
}
pub fn detect(files: &[String], pkg: &str, cargo: &str) -> Result<Option<Migration>> {
    let p: serde_json::Value = serde_json::from_str(pkg).unwrap_or_default();
    let has = |d: &str| p["dependencies"].get(d).is_some() || p["devDependencies"].get(d).is_some();
    let file = |s: &str| files.iter().any(|f| f.starts_with(s));
    if let Some(script) = p["scripts"]["db:migrate"].as_str() {
        let parts: Vec<_> = script.split_ascii_whitespace().collect();
        if let [tool, path] = parts.as_slice()
            && matches!(*tool, "tsx" | "node" | "ts-node")
            && (*tool == "node" || has(tool))
            && files
                .iter()
                .any(|f| f == path.trim_start_matches("./") && f.contains("migrat"))
        {
            let executable = if *tool == "node" {
                tool.to_string()
            } else {
                format!("./node_modules/.bin/{tool}")
            };
            let orm = if file("drizzle.config.") && has("drizzle-orm") {
                "Drizzle"
            } else {
                "Project"
            };
            return Ok(Some(Migration::new(orm, &format!("{executable} {path}"))?));
        }
    }
    let migration = if file("prisma/schema.prisma") && file("prisma/migrations/") && has("prisma") {
        ("Prisma", "./node_modules/.bin/prisma migrate deploy")
    } else if file("drizzle.config.") && has("drizzle-kit") {
        ("Drizzle", "./node_modules/.bin/drizzle-kit migrate")
    } else if file("knexfile.") && has("knex") {
        ("Knex", "./node_modules/.bin/knex migrate:latest")
    } else if (file(".sequelizerc") || file("config/config.json")) && has("sequelize-cli") {
        ("Sequelize", "./node_modules/.bin/sequelize-cli db:migrate")
    } else if file("data-source.js") && has("typeorm") {
        (
            "TypeORM",
            "./node_modules/.bin/typeorm migration:run -d data-source.js",
        )
    } else if file("alembic.ini") {
        ("Alembic", "alembic upgrade head")
    } else if file("manage.py") && files.iter().any(|f| f.contains("/migrations/")) {
        ("Django", "python manage.py migrate --noinput")
    } else if file("Cargo.toml")
        && file("migrations/")
        && cargo.lines().any(|s| s.trim_start().starts_with("sqlx"))
    {
        ("SQLx", "sqlx migrate run")
    } else {
        return Ok(None);
    };
    Ok(Some(Migration::new(migration.0, migration.1)?))
}
