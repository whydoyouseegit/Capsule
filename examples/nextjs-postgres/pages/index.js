import { Pool } from "pg"


const db = new Pool({ connectionString: process.env.DATABASE_URL })
export async function getServerSideProps() {
  const { rows } = await db.query("SELECT current_database() AS name")
  return { props: { name: rows[0].name } }
}

export default function Home({ name }) {
  return <main><h1>Capsule</h1><p>PostgreSQL connected to {name}</p></main>
}
