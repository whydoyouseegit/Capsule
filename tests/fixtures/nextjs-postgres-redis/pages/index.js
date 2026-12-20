import { Pool } from "pg"
import { createClient } from "redis"

const db = new Pool({ connectionString: process.env.DATABASE_URL })
export async function getServerSideProps() {
  const { rows } = await db.query("SELECT current_database() AS name")
  const cache = createClient({ url: process.env.REDIS_URL })
  await cache.connect()
  const ping = await cache.ping()
  await cache.quit()
  return { props: { name: rows[0].name, ping } }
}

export default function Home({ name, ping }) {
  return <main><h1>Capsule</h1><p>PostgreSQL connected to {name}</p><p>Redis {ping}</p></main>
}
