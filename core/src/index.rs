//! Derived, rebuildable search index (SQLite FTS5). Never the only copy of anything.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::error::Result;

pub struct Index {
    conn: Mutex<Connection>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Hit {
    pub notebook: String,
    /// Page id, empty for notebook-level hits (title, tags, folder).
    pub page: String,
    pub kind: String,
    pub snippet: String,
}

/// Escape user input into an FTS5 query: each term quoted, last term as a prefix match.
pub fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split_whitespace()
        .map(|t| t.chars().filter(|c| *c != '"').collect::<String>())
        .filter(|t| !t.is_empty())
        .collect();
    if terms.is_empty() {
        return None;
    }
    let n = terms.len();
    Some(
        terms
            .iter()
            .enumerate()
            .map(|(i, t)| if i + 1 == n { format!("\"{t}\"*") } else { format!("\"{t}\"") })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

impl Index {
    pub fn open(path: &Path) -> Result<Index> {
        let conn = match Connection::open(path) {
            Ok(c) => c,
            Err(_) => {
                // the index is derived: if it is unreadable, start over
                let _ = std::fs::remove_file(path);
                Connection::open(path)?
            }
        };
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE VIRTUAL TABLE IF NOT EXISTS docs USING fts5(
                notebook UNINDEXED, page UNINDEXED, kind UNINDEXED, body,
                tokenize = 'unicode61 remove_diacritics 2');
             CREATE TABLE IF NOT EXISTS sources(hash TEXT, notebook TEXT, PRIMARY KEY(hash, notebook));
             CREATE TABLE IF NOT EXISTS indexed(notebook TEXT PRIMARY KEY, revision INTEGER);",
        )?;
        // v1: PDF text is no longer searchable; drop rows older builds indexed
        if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 1 {
            conn.execute_batch("DELETE FROM docs WHERE kind = 'pdf'; PRAGMA user_version = 1;")?;
        }
        Ok(Index { conn: Mutex::new(conn) })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> { self.conn.lock().unwrap_or_else(|p| p.into_inner()) }

    pub fn replace_notebook(&self, notebook: &str, revision: u64, rows: &[(String, String, String)], sources: &[String]) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM docs WHERE notebook = ?1", params![notebook])?;
        tx.execute("DELETE FROM sources WHERE notebook = ?1", params![notebook])?;
        {
            let mut ins = tx.prepare("INSERT INTO docs(notebook, page, kind, body) VALUES (?1, ?2, ?3, ?4)")?;
            for (page, kind, body) in rows {
                if !body.trim().is_empty() {
                    ins.execute(params![notebook, page, kind, body])?;
                }
            }
            let mut src = tx.prepare("INSERT OR IGNORE INTO sources(hash, notebook) VALUES (?1, ?2)")?;
            for h in sources {
                src.execute(params![h, notebook])?;
            }
        }
        tx.execute("INSERT OR REPLACE INTO indexed(notebook, revision) VALUES (?1, ?2)", params![notebook, revision as i64])?;
        tx.commit()?;
        Ok(())
    }

    /// Replace only notebook-level rows (title/tags/folder) without re-extracting page text.
    pub fn replace_meta_rows(&self, notebook: &str, rows: &[(String, String, String)]) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM docs WHERE notebook = ?1 AND page = ''", params![notebook])?;
        {
            let mut ins = tx.prepare("INSERT INTO docs(notebook, page, kind, body) VALUES (?1, ?2, ?3, ?4)")?;
            for (page, kind, body) in rows {
                ins.execute(params![notebook, page, kind, body])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn replace_page_rows(&self, notebook: &str, page: &str, kinds: &[&str], rows: &[(String, String)]) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        for k in kinds {
            tx.execute("DELETE FROM docs WHERE notebook = ?1 AND page = ?2 AND kind = ?3", params![notebook, page, k])?;
        }
        {
            let mut ins = tx.prepare("INSERT INTO docs(notebook, page, kind, body) VALUES (?1, ?2, ?3, ?4)")?;
            for (kind, body) in rows {
                if !body.trim().is_empty() {
                    ins.execute(params![notebook, page, kind, body])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn indexed_revision(&self, notebook: &str) -> Option<u64> {
        self.conn()
            .query_row("SELECT revision FROM indexed WHERE notebook = ?1", params![notebook], |r| r.get::<_, i64>(0))
            .ok()
            .map(|v| v as u64)
    }

    pub fn remove_notebook(&self, notebook: &str) -> Result<()> {
        let c = self.conn();
        c.execute("DELETE FROM docs WHERE notebook = ?1", params![notebook])?;
        c.execute("DELETE FROM sources WHERE notebook = ?1", params![notebook])?;
        c.execute("DELETE FROM indexed WHERE notebook = ?1", params![notebook])?;
        Ok(())
    }

    pub fn notebooks_with_source(&self, hash: &str) -> Result<Vec<String>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT notebook FROM sources WHERE hash = ?1")?;
        let rows = st.query_map(params![hash], |r| r.get::<_, String>(0))?;
        Ok(rows.flatten().collect())
    }

    pub fn search(&self, input: &str, limit: usize) -> Result<Vec<Hit>> {
        let Some(q) = fts_query(input) else { return Ok(vec![]) };
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT notebook, page, kind, snippet(docs, 3, '[', ']', '…', 12)
             FROM docs WHERE docs MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let rows = st.query_map(params![q, limit as i64], |r| {
            Ok(Hit { notebook: r.get(0)?, page: r.get(1)?, kind: r.get(2)?, snippet: r.get(3)? })
        })?;
        Ok(rows.flatten().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_search_and_escaping() {
        let d = tempfile::tempdir().unwrap();
        let idx = Index::open(&d.path().join("i.db")).unwrap();
        idx.replace_notebook("n1", 1, &[("".into(), "title".into(), "Linear Algebra Lecture".into()), ("p1".into(), "text".into(), "eigenvalues and eigenvectors".into())], &["h1".into()]).unwrap();
        assert_eq!(idx.search("eigen", 10).unwrap().len(), 1);
        assert_eq!(idx.search("lin alg", 10).unwrap().len(), 0, "only the last term is a prefix");
        assert_eq!(idx.search("linear alg", 10).unwrap().len(), 1);
        assert!(idx.search("\"\" ) OR (", 10).is_ok(), "user input must not break the query");
        assert_eq!(idx.notebooks_with_source("h1").unwrap(), vec!["n1"]);
    }

    #[test]
    fn reopening_an_old_index_drops_pdf_text() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("i.db");
        let idx = Index::open(&path).unwrap();
        idx.replace_notebook("n1", 1, &[("".into(), "title".into(), "Lecture".into()), ("p1".into(), "pdf".into(), "eigenvalues".into())], &[]).unwrap();
        idx.conn().execute_batch("PRAGMA user_version = 0;").unwrap(); // as written by an older build
        drop(idx);
        let idx = Index::open(&path).unwrap();
        assert!(idx.search("eigen", 10).unwrap().is_empty());
        assert_eq!(idx.search("lecture", 10).unwrap().len(), 1, "other rows stay");
    }
}
