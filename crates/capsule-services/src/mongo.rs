use super::Provider;
pub const PROVIDER: Provider = Provider {
    name: "mongodb",
    title: "MongoDB",
    port: 27017,
    versions: &["8.0", "7.0"],
    image: "mongo",
    suffix: "",
    user: "mongodb",
    volume: "/data/db",
    env: |db, app, admin| {
        [
            ("MONGO_INITDB_ROOT_USERNAME".into(), "capsule_owner".into()),
            ("MONGO_INITDB_ROOT_PASSWORD".into(), admin.into()),
            ("MONGO_INITDB_DATABASE".into(), db.into()),
            ("APP_PASSWORD".into(), app.into()),
            ("HOME".into(), "/tmp".into()),
        ]
        .into()
    },
    probe: r#"mongosh --quiet --host mongodb "$MONGO_INITDB_DATABASE" --eval 'db.auth("capsule_app",process.env.APP_PASSWORD); if (!db.runCommand({connectionStatus:1}).authInfo.authenticatedUsers.some(u => u.user === "capsule_app")) quit(1); db.getCollectionNames()'"#,
    init: Some(
        r#"mongosh --quiet --host mongodb admin --eval 'db.auth("capsule_owner",process.env.MONGO_INITDB_ROOT_PASSWORD); const n=process.env.MONGO_INITDB_DATABASE; db.getSiblingDB(n).createUser({user:"capsule_app",pwd:process.env.APP_PASSWORD,roles:[{role:"readWrite",db:n}]})'"#,
    ),
    connect: r#"exec mongosh "$MONGO_INITDB_DATABASE" --shell --eval 'db.auth("capsule_app",process.env.APP_PASSWORD)'"#,
    command: None,
};
