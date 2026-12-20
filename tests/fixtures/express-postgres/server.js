const express = require("express")
const { Pool } = require("pg")
const db = new Pool({ connectionString: process.env.DATABASE_URL })
const app = express()
app.get("/", async (req, res, next) => {
  try {
    await db.query("CREATE TABLE IF NOT EXISTS notes (message text NOT NULL)")
    if (req.query.write) await db.query("INSERT INTO notes VALUES ($1)", [req.query.write])
    const { rows } = await db.query("SELECT current_user AS role, count(*)::int AS notes FROM notes")
    res.json(rows[0])
  } catch (error) { next(error) }
})
app.listen(3000, "0.0.0.0")
