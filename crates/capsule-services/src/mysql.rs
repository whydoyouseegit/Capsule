use super::Provider;
pub const MYSQL: Provider = Provider {
    name: "mysql",
    title: "MySQL",
    port: 3306,
    versions: &["8.4", "8.0"],
    image: "mysql",
    suffix: "",
    user: "mysql",
    volume: "/var/lib/mysql",
    env: |db, app, admin| {
        [
            ("MYSQL_ROOT_PASSWORD".into(), admin.into()),
            ("MYSQL_DATABASE".into(), db.into()),
            ("MYSQL_USER".into(), "capsule_app".into()),
            ("MYSQL_PASSWORD".into(), app.into()),
            ("MYSQL_ROOT_HOST".into(), "localhost".into()),
        ]
        .into()
    },
    probe: r#"MYSQL_PWD="$MYSQL_PASSWORD" mysql -h127.0.0.1 -ucapsule_app "$MYSQL_DATABASE" -Nse 'SELECT 1' | grep -qx 1"#,
    init: None,
    command: None,
    connect: r#"export MYSQL_PWD="$MYSQL_PASSWORD"; exec mysql -h127.0.0.1 -ucapsule_app "$MYSQL_DATABASE""#,
};
pub const MARIA: Provider = Provider {
    name: "mariadb",
    title: "MariaDB",
    image: "mariadb",
    versions: &["11.4", "10.11"],
    probe: r#"MYSQL_PWD="$MYSQL_PASSWORD" mariadb -h127.0.0.1 -ucapsule_app "$MYSQL_DATABASE" -Nse 'SELECT 1' | grep -qx 1"#,
    connect: r#"export MYSQL_PWD="$MYSQL_PASSWORD"; exec mariadb -h127.0.0.1 -ucapsule_app "$MYSQL_DATABASE""#,
    ..MYSQL
};
