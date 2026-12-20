const http = require("node:http");
const { Client } = require("pg");

async function listen() {
  const db = new Client({ connectionString: process.env.DATABASE_URL });
  await db.connect();
  await db.query("CREATE TABLE app_only (id int)");
  await db.end();
  http.createServer((_, res) => res.end("ready")).listen(3000, "0.0.0.0");
}
listen().catch(() => { process.exitCode = 1; });
