//! An open notebook: in-memory model, operation journal, undo/redo and compaction.
//!
//! Durability: every edit is appended to `journal.log` and fsynced before the call returns.
//! `flush` compacts dirty state into per-page files (atomic temp + rename), then truncates the
//! journal. All ops are idempotent so replaying a journal after a crash at any point is safe.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::model::*;
use crate::storage::{self, atomic_write, fnv64, read_json, write_json};

pub const HISTORY_LIMIT: usize = 300;
pub const PAGE_TRASH_DAYS: i64 = 30;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Insert { page: Id, items: Vec<(usize, Object)> },
    Remove { page: Id, ids: Vec<Id> },
    Replace { page: Id, objects: Vec<Object> },
    InsertPages { at: usize, pages: Vec<PageRef>, #[serde(default)] contents: Vec<Option<PageContent>> },
    DeletePages { ids: Vec<Id>, trash: bool },
    RestorePages { ids: Vec<Id> },
    MovePage { id: Id, to: usize },
    RotatePage { id: Id, rotation: u16 },
    SetTemplate { id: Id, template: Template },
    SetBookmarks { bookmarks: Vec<Bookmark> },
    AddSource { source: SourceInfo },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub fwd: Vec<Op>,
    /// Applied in order to undo.
    pub inv: Vec<Op>,
}

#[derive(Serialize, Deserialize)]
struct JournalRecord {
    seq: u64,
    k: String,
    ops: Vec<Op>,
    #[serde(default)]
    inv: Vec<Op>,
}

#[derive(Serialize, Default, Debug, Clone)]
pub struct Changes {
    pub pages: Vec<Id>,
    pub structure: bool,
}

impl Changes {
    fn page(&mut self, id: &str) {
        if !self.pages.iter().any(|p| p == id) {
            self.pages.push(id.to_string());
        }
    }
    fn merge(&mut self, o: Changes) {
        for p in o.pages {
            self.page(&p);
        }
        self.structure |= o.structure;
    }
}

pub struct Notebook {
    pub dir: PathBuf,
    pub meta: NotebookMeta,
    pub manifest: Manifest,
    pages: HashMap<Id, Arc<PageContent>>,
    page_hashes: HashMap<Id, String>,
    dirty_pages: HashSet<Id>,
    pending_deletes: HashSet<Id>,
    dirty: bool,
    journal: Option<File>,
    seq: u64,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    gesture: Option<Entry>,
    pub read_only: bool,
    pub recovered: usize,
    pub corrupt_pages: Vec<Id>,
    pub history_truncated: bool,
    /// Objects hidden from tiles while a selection is being dragged (page, ids). Not persisted.
    pub hidden: Option<(Id, HashSet<Id>)>,
    device: String,
}

pub fn meta_path(dir: &Path) -> PathBuf { dir.join("meta.json") }
fn manifest_path(dir: &Path) -> PathBuf { dir.join("manifest.json") }
pub fn page_path(dir: &Path, id: &str) -> PathBuf { dir.join("pages").join(format!("{id}.json")) }
fn journal_path(dir: &Path) -> PathBuf { dir.join("journal.log") }
fn history_path(dir: &Path) -> PathBuf { dir.join("history.json") }
fn hashes_path(dir: &Path) -> PathBuf { dir.join("checksums.json") }
pub fn source_path(dir: &Path, hash: &str) -> PathBuf { dir.join("sources").join(format!("{hash}.pdf")) }
pub fn assets_dir(dir: &Path) -> PathBuf { dir.join("assets") }
pub fn cache_dir(dir: &Path) -> PathBuf { dir.join("cache") }

#[derive(Serialize, Deserialize, Default)]
struct History {
    undo: Vec<Entry>,
    #[serde(default)]
    truncated: bool,
}

impl Notebook {
    /// Create a new notebook package on disk.
    pub fn create(dir: &Path, title: &str, folder: &str, pages: Vec<PageRef>, sources: Vec<SourceInfo>, device: &str) -> Result<NotebookMeta> {
        fs::create_dir_all(dir.join("pages"))?;
        fs::create_dir_all(dir.join("sources"))?;
        fs::create_dir_all(dir.join("assets"))?;
        let now = now_ms();
        let meta = NotebookMeta {
            format: FORMAT_VERSION,
            id: dir.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(),
            title: title.to_string(),
            created: now,
            modified: now,
            folder: folder.to_string(),
            tags: vec![],
            favorite: false,
            trashed: None,
            opened: None,
            page_count: pages.len(),
            cover_page: pages.first().map(|p| p.id.clone()),
            revision: 1,
            device: device.to_string(),
            last_page: 0,
            last_zoom: 0.0,
            extra: Default::default(),
        };
        let manifest = Manifest { format: FORMAT_VERSION, pages, sources, bookmarks: vec![], page_trash: vec![], extra: Default::default() };
        write_json(&manifest_path(dir), &manifest)?;
        // meta last: a notebook without meta.json is treated as an incomplete import and cleaned up
        write_json(&meta_path(dir), &meta)?;
        Ok(meta)
    }

    pub fn open(dir: &Path, device: &str) -> Result<Notebook> {
        let meta: NotebookMeta = read_json(&meta_path(dir))?;
        let read_only = meta.format > FORMAT_VERSION;
        let manifest: Manifest = read_json(&manifest_path(dir))?;
        let page_hashes: HashMap<Id, String> = read_json(&hashes_path(dir)).unwrap_or_default();
        let history: History = read_json(&history_path(dir)).unwrap_or_default();
        let mut nb = Notebook {
            dir: dir.to_path_buf(),
            meta,
            manifest,
            pages: HashMap::new(),
            page_hashes,
            dirty_pages: HashSet::new(),
            pending_deletes: HashSet::new(),
            dirty: false,
            journal: None,
            seq: 0,
            undo: history.undo,
            redo: vec![],
            gesture: None,
            read_only,
            recovered: 0,
            corrupt_pages: vec![],
            history_truncated: history.truncated,
            hidden: None,
            device: device.to_string(),
        };
        if !read_only {
            nb.replay_journal()?;
            nb.purge_expired_trash();
            nb.journal = Some(storage::append_line(&journal_path(dir))?);
        }
        Ok(nb)
    }

    fn replay_journal(&mut self) -> Result<()> {
        let path = journal_path(&self.dir);
        let Ok(f) = File::open(&path) else { return Ok(()) };
        let mut applied = 0;
        for line in BufReader::new(f).lines() {
            let Ok(line) = line else { break };
            let Some((sum, json)) = line.split_once(' ') else { break };
            // a torn final line fails its checksum: stop there, everything before it is intact
            if u64::from_str_radix(sum, 16).ok() != Some(fnv64(json.as_bytes())) {
                break;
            }
            let Ok(rec) = serde_json::from_str::<JournalRecord>(json) else { break };
            for op in &rec.ops {
                self.apply(op)?;
            }
            match rec.k.as_str() {
                "do" => {
                    self.undo.push(Entry { fwd: rec.ops, inv: rec.inv });
                    self.redo.clear();
                }
                "undo" => {
                    if let Some(e) = self.undo.pop() {
                        self.redo.push(e);
                    }
                }
                "redo" => {
                    if let Some(e) = self.redo.pop() {
                        self.undo.push(e);
                    }
                }
                _ => {}
            }
            self.seq = rec.seq;
            applied += 1;
        }
        if applied > 0 {
            self.recovered = applied;
            self.dirty = true;
            self.flush()?;
        }
        Ok(())
    }

    fn purge_expired_trash(&mut self) {
        let cutoff = now_ms() - PAGE_TRASH_DAYS * 24 * 3600 * 1000;
        let before = self.manifest.page_trash.len();
        let expired: Vec<Id> = self.manifest.page_trash.iter().filter(|t| t.deleted < cutoff).map(|t| t.page.id.clone()).collect();
        self.manifest.page_trash.retain(|t| t.deleted >= cutoff);
        if self.manifest.page_trash.len() != before {
            self.pending_deletes.extend(expired);
            self.dirty = true;
        }
    }

    fn ensure_writable(&self) -> Result<()> {
        if self.read_only {
            return Err(CoreError::new("read_only", "This notebook was saved by a newer version of the app and is open read-only"));
        }
        Ok(())
    }

    // ------------------------------------------------------------ page content

    pub fn page_index(&self, id: &str) -> Option<usize> { self.manifest.pages.iter().position(|p| p.id == id) }

    pub fn page_ref(&self, id: &str) -> Option<&PageRef> {
        self.manifest.pages.iter().find(|p| p.id == id).or_else(|| self.manifest.page_trash.iter().map(|t| &t.page).find(|p| p.id == id))
    }

    pub fn content(&mut self, id: &str) -> Result<Arc<PageContent>> {
        if let Some(c) = self.pages.get(id) {
            return Ok(c.clone());
        }
        let path = page_path(&self.dir, id);
        let content = match fs::read(&path) {
            Ok(data) => {
                let hash_ok = self.page_hashes.get(id).is_none_or(|h| *h == storage::sha256_hex(&data));
                match serde_json::from_slice::<PageContent>(&data) {
                    Ok(c) if hash_ok => c,
                    parsed => {
                        // keep the damaged file aside before anything can overwrite it
                        let q = self.dir.join("quarantine");
                        let _ = fs::create_dir_all(&q);
                        let _ = fs::copy(&path, q.join(format!("{id}-{}.json", now_ms())));
                        self.corrupt_pages.push(id.to_string());
                        parsed.unwrap_or_default()
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => PageContent { format: FORMAT_VERSION, ..Default::default() },
            Err(e) => return Err(e.into()),
        };
        let arc = Arc::new(content);
        self.pages.insert(id.to_string(), arc.clone());
        Ok(arc)
    }

    fn content_mut(&mut self, id: &str) -> Result<&mut PageContent> {
        self.content(id)?;
        self.dirty_pages.insert(id.to_string());
        self.dirty = true;
        if let Some(p) = self.manifest.pages.iter_mut().find(|p| p.id == id) {
            p.rev += 1;
        }
        Ok(Arc::make_mut(self.pages.get_mut(id).unwrap()))
    }

    // ------------------------------------------------------------ ops

    /// Apply an op and return its inverse. Idempotent for journal replay.
    fn apply(&mut self, op: &Op) -> Result<(Vec<Op>, Changes)> {
        let mut ch = Changes::default();
        let inv = match op {
            Op::Insert { page, items } => {
                let c = self.content_mut(page)?;
                let mut ids = vec![];
                for (idx, obj) in items {
                    if c.objects.iter().any(|o| o.id() == obj.id()) {
                        continue;
                    }
                    let at = (*idx).min(c.objects.len());
                    c.objects.insert(at, obj.clone());
                    ids.push(obj.id().to_string());
                }
                ch.page(page);
                vec![Op::Remove { page: page.clone(), ids }]
            }
            Op::Remove { page, ids } => {
                let c = self.content_mut(page)?;
                let set: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
                let mut removed = vec![];
                let mut kept = Vec::with_capacity(c.objects.len());
                for (i, o) in c.objects.drain(..).enumerate() {
                    if set.contains(o.id()) { removed.push((i, o)) } else { kept.push(o) }
                }
                c.objects = kept;
                ch.page(page);
                vec![Op::Insert { page: page.clone(), items: removed }]
            }
            Op::Replace { page, objects } => {
                let c = self.content_mut(page)?;
                let mut old = vec![];
                for obj in objects {
                    if let Some(slot) = c.objects.iter_mut().find(|o| o.id() == obj.id()) {
                        old.push(std::mem::replace(slot, obj.clone()));
                    }
                }
                ch.page(page);
                vec![Op::Replace { page: page.clone(), objects: old }]
            }
            Op::InsertPages { at, pages, contents } => {
                let mut ids = vec![];
                for (i, p) in pages.iter().enumerate() {
                    if self.page_ref(&p.id).is_some() {
                        continue;
                    }
                    let pos = (at + i).min(self.manifest.pages.len());
                    self.manifest.pages.insert(pos, p.clone());
                    self.pending_deletes.remove(&p.id);
                    if let Some(Some(c)) = contents.get(i) {
                        self.pages.insert(p.id.clone(), Arc::new(c.clone()));
                        self.dirty_pages.insert(p.id.clone());
                    }
                    ids.push(p.id.clone());
                }
                self.dirty = true;
                ch.structure = true;
                vec![Op::DeletePages { ids, trash: false }]
            }
            Op::DeletePages { ids, trash } => {
                let mut inv = vec![];
                let mut positions: Vec<(usize, PageRef)> = vec![];
                for id in ids {
                    if let Some(i) = self.page_index(id) {
                        positions.push((i, self.manifest.pages[i].clone()));
                    }
                }
                positions.sort_by_key(|(i, _)| *i);
                for (_, p) in positions.iter().rev() {
                    let i = self.page_index(&p.id).unwrap();
                    self.manifest.pages.remove(i);
                }
                for (i, p) in &positions {
                    if *trash {
                        self.manifest.page_trash.push(TrashedPage { page: p.clone(), index: *i, deleted: now_ms() });
                    } else {
                        let content = (*self.content(&p.id)?).clone();
                        self.pages.remove(&p.id);
                        self.dirty_pages.remove(&p.id);
                        self.pending_deletes.insert(p.id.clone());
                        inv.push(Op::InsertPages { at: *i, pages: vec![p.clone()], contents: vec![Some(content)] });
                    }
                }
                if *trash {
                    inv.push(Op::RestorePages { ids: positions.iter().map(|(_, p)| p.id.clone()).collect() });
                }
                self.dirty = true;
                ch.structure = true;
                inv
            }
            Op::RestorePages { ids } => {
                let mut restore: Vec<TrashedPage> = vec![];
                self.manifest.page_trash.retain(|t| {
                    if ids.contains(&t.page.id) {
                        restore.push(t.clone());
                        false
                    } else {
                        true
                    }
                });
                restore.sort_by_key(|t| t.index);
                for t in &restore {
                    let pos = t.index.min(self.manifest.pages.len());
                    self.manifest.pages.insert(pos, t.page.clone());
                }
                self.dirty = true;
                ch.structure = true;
                vec![Op::DeletePages { ids: restore.iter().map(|t| t.page.id.clone()).collect(), trash: true }]
            }
            Op::MovePage { id, to } => {
                let Some(from) = self.page_index(id) else { return Ok((vec![], ch)) };
                let p = self.manifest.pages.remove(from);
                let to = (*to).min(self.manifest.pages.len());
                self.manifest.pages.insert(to, p);
                self.dirty = true;
                ch.structure = true;
                vec![Op::MovePage { id: id.clone(), to: from }]
            }
            Op::RotatePage { id, rotation } => {
                let Some(p) = self.manifest.pages.iter_mut().find(|p| &p.id == id) else { return Ok((vec![], ch)) };
                let old = p.rotation;
                p.rotation = rotation % 360;
                p.rev += 1;
                self.dirty = true;
                ch.structure = true;
                ch.page(id);
                vec![Op::RotatePage { id: id.clone(), rotation: old }]
            }
            Op::SetTemplate { id, template } => {
                let Some(p) = self.manifest.pages.iter_mut().find(|p| &p.id == id) else { return Ok((vec![], ch)) };
                let PageKind::Blank { template: t, .. } = &mut p.kind else {
                    return Err(CoreError::invalid("only blank pages have a template"));
                };
                let old = std::mem::replace(t, template.clone());
                p.rev += 1;
                self.dirty = true;
                ch.page(id);
                vec![Op::SetTemplate { id: id.clone(), template: old }]
            }
            Op::SetBookmarks { bookmarks } => {
                let old = std::mem::replace(&mut self.manifest.bookmarks, bookmarks.clone());
                self.dirty = true;
                ch.structure = true;
                vec![Op::SetBookmarks { bookmarks: old }]
            }
            Op::AddSource { source } => {
                if !self.manifest.sources.iter().any(|s| s.hash == source.hash) {
                    self.manifest.sources.push(source.clone());
                    self.dirty = true;
                }
                vec![]
            }
        };
        Ok((inv, ch))
    }

    fn journal(&mut self, k: &str, ops: &[Op], inv: &[Op]) -> Result<()> {
        self.seq += 1;
        let rec = JournalRecord { seq: self.seq, k: k.to_string(), ops: ops.to_vec(), inv: inv.to_vec() };
        let json = serde_json::to_string(&rec)?;
        let line = format!("{:016x} {}\n", fnv64(json.as_bytes()), json);
        let f = self.journal.as_mut().ok_or_else(|| CoreError::new("closed", "notebook is closed"))?;
        f.write_all(line.as_bytes())?;
        f.sync_data()?;
        Ok(())
    }

    /// Apply user edits as one undo step (or as part of the current gesture).
    pub fn edit(&mut self, ops: Vec<Op>) -> Result<Changes> {
        self.ensure_writable()?;
        let mut all_inv: Vec<Vec<Op>> = vec![];
        let mut ch = Changes::default();
        for op in &ops {
            let (inv, c) = self.apply(op)?;
            all_inv.push(inv);
            ch.merge(c);
        }
        let inv: Vec<Op> = all_inv.into_iter().rev().flatten().collect();
        self.journal("do", &ops, &inv)?;
        match &mut self.gesture {
            Some(g) => {
                g.fwd.extend(ops);
                // later edits are undone first
                let mut combined = inv;
                combined.append(&mut g.inv);
                g.inv = combined;
            }
            None => {
                self.undo.push(Entry { fwd: ops, inv });
                self.redo.clear();
            }
        }
        Ok(ch)
    }

    /// Group subsequent edits (an eraser drag, a lasso move) into one undo step.
    pub fn begin_gesture(&mut self) {
        if self.gesture.is_none() {
            self.gesture = Some(Entry { fwd: vec![], inv: vec![] });
        }
    }

    pub fn end_gesture(&mut self) {
        if let Some(g) = self.gesture.take() {
            if !g.fwd.is_empty() {
                self.undo.push(g);
                self.redo.clear();
            }
        }
    }

    pub fn undo(&mut self) -> Result<Option<Changes>> {
        self.ensure_writable()?;
        self.end_gesture();
        let Some(e) = self.undo.pop() else { return Ok(None) };
        let mut ch = Changes::default();
        for op in &e.inv {
            ch.merge(self.apply(op)?.1);
        }
        self.journal("undo", &e.inv, &[])?;
        self.redo.push(e);
        Ok(Some(ch))
    }

    pub fn redo(&mut self) -> Result<Option<Changes>> {
        self.ensure_writable()?;
        let Some(e) = self.redo.pop() else { return Ok(None) };
        let mut ch = Changes::default();
        for op in &e.fwd {
            ch.merge(self.apply(op)?.1);
        }
        self.journal("redo", &e.fwd, &[])?;
        self.undo.push(e);
        Ok(Some(ch))
    }

    pub fn can_undo(&self) -> bool { !self.undo.is_empty() || self.gesture.as_ref().is_some_and(|g| !g.fwd.is_empty()) }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }
    pub fn is_dirty(&self) -> bool { self.dirty }

    // ------------------------------------------------------------ compaction

    /// Write dirty state to page files and truncate the journal.
    pub fn flush(&mut self) -> Result<()> {
        if self.read_only || !self.dirty {
            return Ok(());
        }
        let dirty: Vec<Id> = self.dirty_pages.iter().cloned().collect();
        for id in &dirty {
            if let Some(c) = self.pages.get(id) {
                let data = serde_json::to_vec(c.as_ref())?;
                atomic_write(&page_path(&self.dir, id), &data)?;
                self.page_hashes.insert(id.clone(), storage::sha256_hex(&data));
            }
        }
        for id in self.pending_deletes.drain() {
            let _ = fs::remove_file(page_path(&self.dir, &id));
            self.page_hashes.remove(&id);
        }
        write_json(&hashes_path(&self.dir), &self.page_hashes)?;
        write_json(&manifest_path(&self.dir), &self.manifest)?;
        let truncated = self.history_truncated || self.undo.len() > HISTORY_LIMIT;
        let start = self.undo.len().saturating_sub(HISTORY_LIMIT);
        write_json(&history_path(&self.dir), &History { undo: self.undo[start..].to_vec(), truncated })?;
        self.meta.modified = now_ms();
        self.meta.revision += 1;
        self.meta.page_count = self.manifest.pages.len();
        self.meta.cover_page = self.manifest.pages.first().map(|p| p.id.clone());
        self.meta.device = self.device.clone();
        write_json(&meta_path(&self.dir), &self.meta)?;
        // only now is it safe to drop the journal: everything it holds is in the page files
        if let Some(f) = &self.journal {
            f.set_len(0)?;
            f.sync_all()?;
        } else if !self.read_only {
            let _ = fs::write(journal_path(&self.dir), b"");
        }
        self.dirty_pages.clear();
        self.dirty = false;
        Ok(())
    }

    /// Persist metadata-only changes (title, last page) without touching the journal.
    pub fn save_meta(&mut self) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        write_json(&meta_path(&self.dir), &self.meta)
    }

    pub fn close(mut self) -> Result<()> {
        self.end_gesture();
        self.flush()?;
        let _ = fs::remove_file(self.dir.join("lock"));
        Ok(())
    }

    pub fn source_path(&self, hash: &str) -> PathBuf { source_path(&self.dir, hash) }
    pub fn assets_dir(&self) -> PathBuf { assets_dir(&self.dir) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(id: &str) -> PageRef {
        PageRef { id: id.into(), kind: PageKind::Blank { width: 595.0, height: 842.0, template: Template::default() }, rotation: 0, rev: 0 }
    }

    fn stroke(id: &str) -> Object {
        Object::Stroke(Stroke {
            id: id.into(),
            tool: Tool::Ballpoint,
            color: 0xFF000000,
            width: 2.0,
            smoothing: 0.0,
            pressure: true,
            group: None,
            points: Points(vec![Pt { x: 1.0, y: 2.0, p: 0.5, t: 0.0 }, Pt { x: 3.0, y: 4.0, p: 0.5, t: 8.0 }]),
        })
    }

    fn setup() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("nb1");
        Notebook::create(&dir, "T", "", vec![blank("p1")], vec![], "test").unwrap();
        (d, dir)
    }

    #[test]
    fn crash_before_flush_recovers_from_journal() {
        let (_d, dir) = setup();
        {
            let mut nb = Notebook::open(&dir, "test").unwrap();
            nb.edit(vec![Op::Insert { page: "p1".into(), items: vec![(0, stroke("s1"))] }]).unwrap();
            nb.edit(vec![Op::Insert { page: "p1".into(), items: vec![(1, stroke("s2"))] }]).unwrap();
            // dropped without flush or close: simulates a kill
        }
        let mut nb = Notebook::open(&dir, "test").unwrap();
        assert_eq!(nb.recovered, 2);
        assert_eq!(nb.content("p1").unwrap().objects.len(), 2);
        // undo survives the restart
        nb.undo().unwrap();
        assert_eq!(nb.content("p1").unwrap().objects.len(), 1);
    }

    #[test]
    fn torn_journal_tail_is_ignored() {
        let (_d, dir) = setup();
        {
            let mut nb = Notebook::open(&dir, "test").unwrap();
            nb.edit(vec![Op::Insert { page: "p1".into(), items: vec![(0, stroke("s1"))] }]).unwrap();
        }
        let mut f = fs::OpenOptions::new().append(true).open(journal_path(&dir)).unwrap();
        f.write_all(b"00000000deadbeef {\"seq\":2,\"k\":\"do\",\"ops\":[{\"op\":\"ins").unwrap();
        let mut nb = Notebook::open(&dir, "test").unwrap();
        assert_eq!(nb.content("p1").unwrap().objects.len(), 1);
    }

    #[test]
    fn replay_after_flush_without_truncate_is_idempotent() {
        let (_d, dir) = setup();
        let journal_copy;
        {
            let mut nb = Notebook::open(&dir, "test").unwrap();
            nb.edit(vec![Op::Insert { page: "p1".into(), items: vec![(0, stroke("s1"))] }]).unwrap();
            journal_copy = fs::read(journal_path(&dir)).unwrap();
            nb.flush().unwrap();
        }
        // crash after page files were written but before the journal was truncated
        fs::write(journal_path(&dir), journal_copy).unwrap();
        let mut nb = Notebook::open(&dir, "test").unwrap();
        assert_eq!(nb.content("p1").unwrap().objects.len(), 1);
    }

    #[test]
    fn undo_redo_page_ops_and_trash() {
        let (_d, dir) = setup();
        let mut nb = Notebook::open(&dir, "test").unwrap();
        nb.edit(vec![Op::InsertPages { at: 1, pages: vec![blank("p2")], contents: vec![None] }]).unwrap();
        nb.edit(vec![Op::Insert { page: "p2".into(), items: vec![(0, stroke("s1"))] }]).unwrap();
        nb.edit(vec![Op::DeletePages { ids: vec!["p2".into()], trash: true }]).unwrap();
        assert_eq!(nb.manifest.pages.len(), 1);
        assert_eq!(nb.manifest.page_trash.len(), 1);
        nb.undo().unwrap();
        assert_eq!(nb.manifest.pages.len(), 2);
        assert_eq!(nb.content("p2").unwrap().objects.len(), 1);
        nb.redo().unwrap();
        assert_eq!(nb.manifest.pages.len(), 1);
        nb.flush().unwrap();
        drop(nb);
        let nb = Notebook::open(&dir, "test").unwrap();
        assert_eq!(nb.manifest.page_trash.len(), 1);
    }

    #[test]
    fn gesture_groups_into_one_undo_step() {
        let (_d, dir) = setup();
        let mut nb = Notebook::open(&dir, "test").unwrap();
        nb.edit(vec![Op::Insert { page: "p1".into(), items: vec![(0, stroke("a")), (1, stroke("b"))] }]).unwrap();
        nb.begin_gesture();
        nb.edit(vec![Op::Remove { page: "p1".into(), ids: vec!["a".into()] }]).unwrap();
        nb.edit(vec![Op::Remove { page: "p1".into(), ids: vec!["b".into()] }]).unwrap();
        nb.end_gesture();
        assert_eq!(nb.content("p1").unwrap().objects.len(), 0);
        nb.undo().unwrap();
        let c = nb.content("p1").unwrap();
        assert_eq!(c.objects.iter().map(|o| o.id().to_string()).collect::<Vec<_>>(), vec!["a", "b"]);
    }

    #[test]
    fn newer_format_opens_read_only() {
        let (_d, dir) = setup();
        let mut meta: NotebookMeta = read_json(&meta_path(&dir)).unwrap();
        meta.format = FORMAT_VERSION + 1;
        write_json(&meta_path(&dir), &meta).unwrap();
        let mut nb = Notebook::open(&dir, "test").unwrap();
        assert!(nb.read_only);
        assert!(nb.edit(vec![Op::Remove { page: "p1".into(), ids: vec![] }]).is_err());
    }
}
