use super::Provider;
pub const REDIS: Provider = Provider {
    name: "redis",
    title: "Redis",
    port: 6379,
    versions: &["7", "7.4"],
    image: "redis",
    suffix: "-alpine",
    user: "redis",
    volume: "/data",
    env: |_, app, _| [("REDISCLI_AUTH".into(), app.into())].into(),
    command: Some(r#"printf 'requirepass %s\nappendonly yes\n' "$REDISCLI_AUTH" | redis-server -"#),
    probe: "redis-cli ping | grep -qx PONG",
    init: None,
    connect: "exec redis-cli",
};
pub const VALKEY: Provider = Provider {
    name: "valkey",
    title: "Valkey",
    image: "valkey/valkey",
    versions: &["8", "7.2"],
    user: "valkey",
    // The provider CLI still reads REDISCLI_AUTH, inherited from REDIS.
    command: Some(
        r#"printf 'requirepass %s\nappendonly yes\n' "$REDISCLI_AUTH" | valkey-server -"#,
    ),
    probe: "valkey-cli ping | grep -qx PONG",
    connect: "exec valkey-cli",
    ..REDIS
};
