const express = require("express")
const { createClient } = require("redis")
const cache = createClient({ url: process.env.REDIS_URL })
const app = express()

app.get("/", async (_, res, next) => {
  try {
    res.json({ visits: await cache.incr("visits"), ping: await cache.ping() })
  } catch (error) { next(error) }
})
cache.connect().then(() => app.listen(3000, "0.0.0.0"))
