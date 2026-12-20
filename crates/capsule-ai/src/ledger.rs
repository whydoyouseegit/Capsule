use super::*;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub struct Ledger(Connection);

impl Ledger {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("usage.sqlite3");
        ensure!(
            !path.try_exists()? || std::fs::symlink_metadata(&path)?.is_file(),
            "Unsafe ledger path"
        );
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA secure_delete=ON;
CREATE TABLE IF NOT EXISTS requests (
  provider TEXT, model TEXT, project TEXT, elapsed INTEGER, ok INTEGER,
  input INTEGER, output INTEGER, cached INTEGER, total INTEGER, cost REAL,
  created INTEGER DEFAULT(unixepoch())
);
CREATE TABLE IF NOT EXISTS history (
  project TEXT, question TEXT, answer TEXT, created INTEGER DEFAULT(unixepoch())
);",
        )?;
        Ok(Self(db))
    }
    pub fn record(
        &self,
        c: &Config,
        project: &str,
        elapsed: u64,
        ok: bool,
        reply: Option<&Reply>,
    ) -> Result<()> {
        let u = reply.map(|v| v.usage.clone()).unwrap_or_default();
        let model = reply
            .and_then(|v| v.model.as_deref())
            .filter(|s| {
                s.len() <= 160
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-:/".contains(&b))
            })
            .unwrap_or(&c.model);
        let cost = match (u.input, u.output, c.input_rate, c.output_rate) {
            (Some(i), Some(o), Some(a), Some(b)) if !c.provider.cli() => {
                Some((i as f64 * a + o as f64 * b) / 1e6)
            }
            _ => None,
        };
        self.0.execute("INSERT INTO requests(provider,model,project,elapsed,ok,input,output,cached,total,cost) VALUES(?,?,?,?,?,?,?,?,?,?)",
params![c.provider.id(),model,project,elapsed,ok,u.input,u.output,u.cached,u.total,cost])?;
        Ok(())
    }
    pub fn usage(&self) -> Result<Vec<Value>> {
        let mut stmt=self.0.prepare("SELECT provider,model,project,count(*),sum(ok),avg(elapsed),sum(input),sum(output),sum(cached),sum(total),sum(cost),count(total) FROM requests GROUP BY provider,model,project ORDER BY provider,model,project")?;
        let rows=stmt.query_map([], |r|{let n=r.get::<_,u64>(3)?;let ok=r.get::<_,u64>(4)?;
let token=|i:usize|r.get::<_,Option<u64>>(i);
Ok(json!({"provider":r.get::<_,String>(0)?,"model":r.get::<_,String>(1)?,"instance":r.get::<_,String>(2)?,"requests":n,"successful":ok,"failed":n-ok,"average_ms":r.get::<_,f64>(5)?,"input":token(6)?,"output":token(7)?,"cached":token(8)?,"total":token(9)?,"reported_totals":token(11)?,"estimated_cost":r.get::<_,Option<f64>>(10)?}))})?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Accept only sanitized conversation turns. Context and provider payloads stay in memory.
    pub fn remember(&self, project: &str, question: &str, answer: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO history(project,question,answer) VALUES(?,?,?)",
            params![project, question, answer],
        )?;
        Ok(())
    }
    pub fn history(&self, project: Option<&str>) -> Result<Vec<Value>> {
        let mut stmt=self.0.prepare("SELECT project,question,answer,created FROM history WHERE ?1 IS NULL OR project=?1 ORDER BY rowid DESC LIMIT 100")?;
        let mut rows=stmt.query_map([project], |r|Ok(json!({"instance":r.get::<_,String>(0)?,"question":r.get::<_,String>(1)?,"answer":r.get::<_,String>(2)?,"timestamp":r.get::<_,i64>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.reverse();
        Ok(rows)
    }
    pub fn clear(&self, project: Option<&str>) -> Result<usize> {
        Ok(self.0.execute(
            "DELETE FROM history WHERE ?1 IS NULL OR project=?1",
            [project],
        )?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usage_keeps_unknown_counts_and_history_is_erasable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Ledger::open(dir.path())?;
        db.record(&Config::default(), "demo", 150, false, None)?;
        db.remember("demo", "question", "answer")?;
        db.remember("other", "q", "a")?;
        assert_eq!(db.clear(Some("demo"))?, 1);
        assert_eq!(db.history(None)?.len(), 1);
        db.clear(None)?;
        assert!(db.history(None)?.is_empty());
        let rows = db.usage()?;
        assert_eq!(rows[0]["failed"], 1);
        assert!(rows[0]["input"].is_null());
        Ok(())
    }
}
