const { Client } = require("pg");
const http = require("node:http");

async function main() {
  const db = new Client({
    host: "localhost",
    user: process.env.POSTGRES_USER,
    password: process.env.POSTGRES_PASSWORD,
    database: process.env.POSTGRES_DB
  });
  await db.connect();
  await db.query("SELECT 1");
  http.createServer((_, res) => res.end("Database ready")).listen(3000, "0.0.0.0");
}

main().catch((err) => {
  console.error(err.code);
  process.exitCode = 1;
});
