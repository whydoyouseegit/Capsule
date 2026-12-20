//! The 0.2 registry keeps service references and credential names across upgrades.
use anyhow::Result;
use capsule_core::store::{Status, Store};
use rusqlite::Connection;
use serde_json::json;

#[test]
fn version_two_instance_and_retained_volume_survive_reopening() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let row = json!({
        "name":"legacy", "origin":{"source":".","path":".","repository_url":null,"commit":null},
        "runtime":"Node.js 22","framework":"Express","config":"capsule.yaml",
        "created_at":100,"started_at":102,"status":"STOPPED","url":"http://localhost:3000",
        "environment":{"DATABASE_URL":{"state":"Managed","sensitivity":"Secret"}},
        "keys":["DATABASE_URL"],"persisted":true,
        "deployment":{
            "id":"a","operation":"b","container_id":"app","relay_id":"relay","network_id":"net",
            "image_id":"image","image_owned":true,"internal_port":3000,"external_port":3000,
            "limits":{"memory":1073741824,"cpu":1.0,"pids":256},
            "services":[{
                "spec":{"kind":"postgres","version":"17","database":"legacy","persistent":true,"alias":null},
                "operation":"b","container_id":"db","volume":"db-data","bindings":{"DATABASE_URL":"url"},"initialized":true
            }]
        }
    });
    let db = Connection::open(temp.path().join("instances.sqlite3"))?;
    db.execute_batch("CREATE TABLE instances (name TEXT PRIMARY KEY COLLATE NOCASE,id TEXT NOT NULL UNIQUE, metadata TEXT NOT NULL);
        CREATE TABLE retained(volume TEXT PRIMARY KEY,instance TEXT NOT NULL,metadata TEXT NOT NULL);
        PRAGMA user_version=2;")?;
    db.execute(
        "INSERT INTO instances VALUES ('legacy','a',?1)",
        [row.to_string()],
    )?;
    db.execute(
        "INSERT INTO retained VALUES ('previous-data','previous',?1)",
        [row["deployment"]["services"][0].to_string()],
    )?;
    drop(db);
    let store = Store::at(temp.path().into())?;
    let instance = store.get("Legacy")?;
    assert_eq!(instance.status, Status::Stopped);
    store.save(&instance)?;
    drop(store);
    let reopened = Store::at(temp.path().into())?;
    let instance = reopened.get("legacy")?;
    assert_eq!(instance.keys, ["DATABASE_URL"]);
    assert!(instance.persisted);
    assert_eq!(
        instance.deployment.services[0].volume.as_deref(),
        Some("db-data")
    );
    assert_eq!(reopened.retained()?, ["previous-data"]);
    Ok(())
}
