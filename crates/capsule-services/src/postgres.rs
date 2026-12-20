use super::Provider;
pub const PROVIDER: Provider = Provider {
    name: "postgres",
    title: "PostgreSQL",
    port: 5432,
    versions: &["17", "16", "15"],
    image: "postgres",
    suffix: "-alpine",
    user: "postgres",
    volume: "/var/lib/postgresql/data",
    env: |db, app, admin| {
        [
            ("POSTGRES_DB".into(), db.into()),
            ("POSTGRES_PASSWORD".into(), admin.into()),
            ("PGPASSWORD".into(), app.into()),
            ("PGDATA".into(), "/var/lib/postgresql/data/pgdata".into()),
        ]
        .into()
    },
    probe: r#"psql -h 127.0.0.1 -U capsule_app -d "$POSTGRES_DB" -Atqc 'SELECT 1' | grep -qx 1"#,
    init: Some(
        r#"pg_isready -h 127.0.0.1 -U postgres -d "$POSTGRES_DB" >/dev/null || exit 1
psql -U postgres -d "$POSTGRES_DB" -v ON_ERROR_STOP=1 <<'SQL'
\getenv pw PGPASSWORD
\getenv db POSTGRES_DB
BEGIN;
SET LOCAL log_statement = 'none';
SET LOCAL log_min_error_statement = 'panic';
CREATE ROLE capsule_app LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD :'pw';
ALTER DATABASE :"db" OWNER TO capsule_app;
COMMIT;
SQL"#,
    ),
    connect: r#"exec psql -h 127.0.0.1 -U capsule_app -d "$POSTGRES_DB""#,
    command: None,
};
