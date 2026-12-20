const assert = require("node:assert/strict");
const test = require("node:test");
const fs = require("node:fs");
const { Client } = require("pg");

test("test data is independent from the application", async () => {
  assert.equal(process.env.NODE_ENV, "test");
  assert.equal(process.env.PRODUCTION_KEY, undefined);
  assert.notEqual(process.getuid(), 0);
  assert.equal(fs.existsSync("/var/run/docker.sock"), false);
  assert.equal(fs.existsSync(".env"), false);
  const db = new Client({ connectionString: process.env.DATABASE_URL });
  await db.connect();
  try {
    const result = await db.query("SELECT to_regclass('public.app_only') AS marker");
    assert.equal(result.rows[0].marker, null);
    await db.query("CREATE TABLE temporary_table (id int)");
    console.log("DATABASE_URL=" + process.env.DATABASE_URL);
  } finally {
    await db.end();
  }
});
