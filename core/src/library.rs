//! Library: the set of notebooks under a root folder, open-notebook registry, import,
//! organisation (folders, tags, favourites, trash), search indexing, archives and backups.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{CoreError, Result};
use crate::index::Index;
use crate::model::*;
use crate::notebook::{self, Notebook};
use crate::storage::{self, read_json, write_json};

pub const TRASH_DAYS: i64 = 30;

pub struct Library {
    pub root: PathBuf,
    pub device: String,
    pub index: Index,
    open: Mutex<HashMap<Id, (Arc<Mutex<Notebook>>, usize)>>,
}

static LIB: OnceLock<Library> = OnceLock::new();

pub fn get() -> Result<&'static Library> { LIB.get().ok_or_else(|| CoreError::new("not_initialized", "core not initialized")) }

pub fn init(root: &Path, device: &str) -> Result<&'static Library> {
    if let Some(l) = LIB.get() {
        return Ok(l);
    }
    fs::create_dir_all(root.join("notebooks"))?;
    // interrupted imports leave packages in tmp/: never valid, always safe to remove
    let _ = fs::remove_dir_all(root.join("tmp"));
    fs::create_dir_all(root.join("tmp"))?;
    let index = Index::open(&root.join("index.sqlite"))?;
    let _ = LIB.set(Library { root: root.to_path_buf(), device: device.to_string(), index, open: Mutex::new(HashMap::new()) });
    let lib = LIB.get().unwrap();
    let _ = lib.purge_expired_trash();
    Ok(lib)
}

// ---------------------------------------------------------------- jobs (progress + cancel)

#[derive(Serialize, Clone, Default)]
pub struct JobStatus {
    pub done: u64,
    pub total: u64,
    pub phase: String,
}

struct Job {
    status: Mutex<JobStatus>,
    cancel: AtomicBool,
}

fn jobs() -> &'static Mutex<HashMap<String, Arc<Job>>> {
    static J: OnceLock<Mutex<HashMap<String, Arc<Job>>>> = OnceLock::new();
    J.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Clone)]
pub struct JobHandle(Option<Arc<Job>>);

impl JobHandle {
    pub fn new(id: Option<&str>) -> JobHandle {
        let Some(id) = id else { return JobHandle(None) };
        let job = Arc::new(Job { status: Mutex::new(JobStatus::default()), cancel: AtomicBool::new(false) });
        jobs().lock().unwrap().insert(id.to_string(), job.clone());
        JobHandle(Some(job))
    }
    /// Report progress; returns false when the user cancelled.
    pub fn progress(&self, phase: &str, done: u64, total: u64) -> bool {
        if let Some(j) = &self.0 {
            *j.status.lock().unwrap() = JobStatus { done, total, phase: phase.to_string() };
            return !j.cancel.load(Ordering::Relaxed);
        }
        true
    }
    pub fn check(&self) -> Result<()> {
        if self.0.as_ref().is_some_and(|j| j.cancel.load(Ordering::Relaxed)) { Err(CoreError::cancelled()) } else { Ok(()) }
    }
}

pub fn job_status(id: &str) -> Option<JobStatus> { jobs().lock().unwrap().get(id).map(|j| j.status.lock().unwrap().clone()) }
pub fn job_cancel(id: &str) {
    if let Some(j) = jobs().lock().unwrap().get(id) {
        j.cancel.store(true, Ordering::Relaxed);
    }
}
pub fn job_finish(id: &str) { jobs().lock().unwrap().remove(id); }

// ---------------------------------------------------------------- free space

pub fn free_bytes(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    let c = CString::new(path.to_str()?).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some(s.f_bavail as u64 * s.f_frsize as u64)
}

pub fn ensure_space(path: &Path, needed: u64) -> Result<()> {
    const MARGIN: u64 = 20 * 1024 * 1024;
    match free_bytes(path) {
        Some(free) if free < needed + MARGIN => Err(CoreError::new(
            "no_space",
            format!("Not enough storage: {} MB needed, {} MB free", (needed + MARGIN) / 1_048_576, free / 1_048_576),
        )),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------- library-level files

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct LibraryFile {
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub tag_colors: HashMap<String, u32>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Serialize, Clone)]
pub struct ListEntry {
    #[serde(flatten)]
    pub meta: NotebookMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Serialize)]
pub struct Listing {
    pub notebooks: Vec<ListEntry>,
    pub folders: Vec<String>,
    pub tags: Vec<String>,
    pub tag_colors: HashMap<String, u32>,
}

static IMPORT_COUNTER: AtomicU64 = AtomicU64::new(0);

impl Library {
    pub fn notebooks_dir(&self) -> PathBuf { self.root.join("notebooks") }
    pub fn nb_dir(&self, id: &str) -> Result<PathBuf> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(CoreError::invalid("bad notebook id"));
        }
        Ok(self.notebooks_dir().join(id))
    }
    fn library_file(&self) -> LibraryFile { read_json(&self.root.join("library.json")).unwrap_or_default() }
    fn save_library_file(&self, f: &LibraryFile) -> Result<()> { write_json(&self.root.join("library.json"), f) }

    // ------------------------------------------------------------ registry

    pub fn open(&self, id: &str) -> Result<Arc<Mutex<Notebook>>> {
        let mut open = self.open.lock().unwrap();
        if let Some((nb, n)) = open.get_mut(id) {
            *n += 1;
            return Ok(nb.clone());
        }
        let dir = self.nb_dir(id)?;
        let mut nb = Notebook::open(&dir, &self.device)?;
        for s in nb.manifest.sources.clone() {
            // make sure we never render from a missing source
            if !nb.source_path(&s.hash).exists() {
                nb.corrupt_pages.push(format!("source:{}", s.hash));
            }
        }
        nb.meta.opened = Some(now_ms());
        nb.save_meta()?;
        let arc = Arc::new(Mutex::new(nb));
        open.insert(id.to_string(), (arc.clone(), 1));
        Ok(arc)
    }

    /// Already-open notebook, or a temporary open for read-only work (thumbnails, export).
    pub fn get_open(&self, id: &str) -> Option<Arc<Mutex<Notebook>>> { self.open.lock().unwrap().get(id).map(|(nb, _)| nb.clone()) }

    pub fn with<R>(&self, id: &str, f: impl FnOnce(&mut Notebook) -> Result<R>) -> Result<R> {
        let nb = match self.get_open(id) {
            Some(nb) => nb,
            None => return Err(CoreError::new("not_open", format!("notebook {id} is not open"))),
        };
        let mut g = nb.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut g)
    }

    pub fn close(&self, id: &str) -> Result<()> {
        let nb = {
            let mut open = self.open.lock().unwrap();
            match open.get_mut(id) {
                Some((_, n)) if *n > 1 => {
                    *n -= 1;
                    return Ok(());
                }
                Some(_) => open.remove(id).map(|(nb, _)| nb),
                None => None,
            }
        };
        if let Some(nb) = nb {
            let nb = match Arc::try_unwrap(nb) {
                Ok(m) => m.into_inner().unwrap_or_else(|p| p.into_inner()),
                Err(arc) => {
                    // a renderer still holds it: flush now, the drop will happen later
                    return arc.lock().unwrap_or_else(|p| p.into_inner()).flush();
                }
            };
            for s in &nb.manifest.sources {
                crate::pdf::forget(&nb.source_path(&s.hash).to_string_lossy());
            }
            nb.close()?;
            let _ = self.index_notebook(id);
        }
        Ok(())
    }

    pub fn flush_all(&self) -> Result<()> {
        let all: Vec<Arc<Mutex<Notebook>>> = self.open.lock().unwrap().values().map(|(n, _)| n.clone()).collect();
        let mut first_err = None;
        for nb in all {
            if let Err(e) = nb.lock().unwrap_or_else(|p| p.into_inner()).flush() {
                first_err.get_or_insert(e);
            }
        }
        first_err.map_or(Ok(()), Err)
    }

    // ------------------------------------------------------------ listing

    pub fn read_meta(&self, id: &str) -> Result<NotebookMeta> {
        if let Some(nb) = self.get_open(id) {
            return Ok(nb.lock().unwrap_or_else(|p| p.into_inner()).meta.clone());
        }
        read_json(&notebook::meta_path(&self.nb_dir(id)?))
    }

    fn write_meta(&self, id: &str, update_modified: bool, f: impl FnOnce(&mut NotebookMeta)) -> Result<NotebookMeta> {
        if let Some(nb) = self.get_open(id) {
            let mut g = nb.lock().unwrap_or_else(|p| p.into_inner());
            f(&mut g.meta);
            if update_modified {
                g.meta.modified = now_ms();
            }
            g.save_meta()?;
            return Ok(g.meta.clone());
        }
        let path = notebook::meta_path(&self.nb_dir(id)?);
        let mut m: NotebookMeta = read_json(&path)?;
        f(&mut m);
        if update_modified {
            m.modified = now_ms();
        }
        write_json(&path, &m)?;
        Ok(m)
    }

    pub fn list(&self) -> Result<Listing> {
        let mut notebooks = vec![];
        for e in fs::read_dir(self.notebooks_dir())?.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !e.path().is_dir() || id.starts_with('.') {
                continue;
            }
            match self.read_meta(&id) {
                Ok(meta) => notebooks.push(ListEntry { meta, broken: None }),
                Err(err) => {
                    // a broken notebook is listed (quarantined), never hidden or deleted
                    let mut meta = NotebookMeta {
                        format: FORMAT_VERSION,
                        id: id.clone(),
                        title: id.clone(),
                        created: 0,
                        modified: 0,
                        folder: String::new(),
                        tags: vec![],
                        favorite: false,
                        trashed: None,
                        opened: None,
                        page_count: 0,
                        cover_page: None,
                        revision: 0,
                        device: String::new(),
                        last_page: 0,
                        last_zoom: 0.0,
                        extra: Default::default(),
                    };
                    meta.modified = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
                    notebooks.push(ListEntry { meta, broken: Some(err.to_string()) });
                }
            }
        }
        notebooks.sort_by(|a, b| b.meta.modified.cmp(&a.meta.modified));
        let lf = self.library_file();
        let mut folders = lf.folders.clone();
        let mut tags: Vec<String> = vec![];
        for n in &notebooks {
            if !n.meta.folder.is_empty() && !folders.contains(&n.meta.folder) {
                folders.push(n.meta.folder.clone());
            }
            for t in &n.meta.tags {
                if !tags.contains(t) {
                    tags.push(t.clone());
                }
            }
        }
        folders.sort();
        tags.sort();
        Ok(Listing { notebooks, folders, tags, tag_colors: lf.tag_colors })
    }

    // ------------------------------------------------------------ create & import

    fn tmp_package(&self) -> PathBuf {
        let n = IMPORT_COUNTER.fetch_add(1, Ordering::Relaxed);
        self.root.join("tmp").join(format!("{}-{n}", new_id()))
    }

    /// Move a finished package from tmp/ into notebooks/ (atomic rename on the same volume).
    fn commit_package(&self, tmp: &Path, id: &str) -> Result<PathBuf> {
        let dst = self.nb_dir(id)?;
        fs::rename(tmp, &dst)?;
        storage::sync_dir(&self.notebooks_dir());
        Ok(dst)
    }

    pub fn create(&self, title: &str, folder: &str, template: Template, width: f32, height: f32, pages: usize) -> Result<NotebookMeta> {
        let id = new_id();
        let tmp = self.tmp_package();
        let page_refs = (0..pages.max(1))
            .map(|_| PageRef { id: new_id(), kind: PageKind::Blank { width, height, template: template.clone() }, rotation: 0, rev: 0 })
            .collect();
        let mut meta = Notebook::create(&tmp, title, folder, page_refs, vec![], &self.device)?;
        meta.id = id.clone();
        write_json(&notebook::meta_path(&tmp), &meta)?;
        self.commit_package(&tmp, &id)?;
        let _ = self.index_notebook(&id);
        Ok(meta)
    }

    /// Copy a PDF into `dir/sources/`, returning its SourceInfo. Streams; never loads the whole file.
    pub fn ingest_pdf(&self, dir: &Path, src: &Path, password: Option<&str>, job: &JobHandle) -> Result<(SourceInfo, crate::pdf::PdfInfo)> {
        let size = fs::metadata(src)?.len();
        ensure_space(&self.root, size)?;
        let staging = dir.join("sources").join(format!(".incoming-{}", new_id()));
        let (hash, size) = storage::copy_hashing(src, &staging, |done| job.progress("copy", done, size))?;
        let final_path = notebook::source_path(dir, &hash);
        if final_path.exists() {
            fs::remove_file(&staging)?;
        } else {
            fs::rename(&staging, &final_path)?;
        }
        let path_str = final_path.to_string_lossy().to_string();
        if let Some(pw) = password {
            crate::pdf::set_password(&path_str, pw)?;
        }
        job.progress("analyze", 0, 1);
        let info = crate::pdf::probe(&path_str)?;
        let filename = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let source = SourceInfo {
            hash,
            filename,
            size,
            imported: now_ms(),
            page_count: info.page_count,
            has_text: info.has_text,
            signed: info.signed,
            encrypted: info.encrypted,
            has_forms: info.has_forms,
            restricts_annotation: info.restricts_annotation,
            title: info.title.clone(),
            author: info.author.clone(),
        };
        Ok((source, info))
    }

    pub fn import_pdf(&self, src: &Path, title: Option<&str>, folder: &str, password: Option<&str>, allow_duplicate: bool, job: &JobHandle) -> Result<NotebookMeta> {
        let tmp = self.tmp_package();
        fs::create_dir_all(tmp.join("sources"))?;
        let result = (|| {
            let (source, info) = self.ingest_pdf(&tmp, src, password, job)?;
            if !allow_duplicate {
                let existing = self.index.notebooks_with_source(&source.hash)?;
                if let Some(other) = existing.into_iter().find(|n| self.read_meta(n).is_ok_and(|m| m.trashed.is_none())) {
                    return Err(CoreError::new("duplicate", other));
                }
            }
            job.check()?;
            let pages = info
                .sizes
                .iter()
                .enumerate()
                .map(|(i, s)| PageRef { id: new_id(), kind: PageKind::Pdf { source: source.hash.clone(), index: i as u32, width: s[0], height: s[1] }, rotation: 0, rev: 0 })
                .collect();
            let name = title
                .map(str::to_string)
                .filter(|t| !t.trim().is_empty())
                .or_else(|| Some(info.title.clone()).filter(|t| !t.trim().is_empty()))
                .unwrap_or_else(|| src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into()));
            let id = new_id();
            let mut meta = Notebook::create(&tmp, &name, folder, pages, vec![source.clone()], &self.device)?;
            meta.id = id.clone();
            write_json(&notebook::meta_path(&tmp), &meta)?;
            // forget the staging path in PDFium before the directory moves
            let staged = notebook::source_path(&tmp, &source.hash).to_string_lossy().to_string();
            crate::pdf::forget(&staged);
            let dir = self.commit_package(&tmp, &id)?;
            if let Some(pw) = password {
                crate::pdf::set_password(&notebook::source_path(&dir, &source.hash).to_string_lossy(), pw)?;
            }
            let _ = self.index.replace_notebook(&id, 0, &self.meta_rows(&meta), &[source.hash.clone()]);
            Ok(meta)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&tmp);
        }
        result
    }

    // ------------------------------------------------------------ organisation

    pub fn rename(&self, id: &str, title: &str) -> Result<NotebookMeta> {
        let t = title.trim();
        if t.is_empty() {
            return Err(CoreError::invalid("title cannot be empty"));
        }
        let m = self.write_meta(id, false, |m| m.title = t.to_string())?;
        let _ = self.index.replace_meta_rows(id, &self.meta_rows(&m));
        Ok(m)
    }

    pub fn update(&self, id: &str, folder: Option<String>, tags: Option<Vec<String>>, favorite: Option<bool>) -> Result<NotebookMeta> {
        // A favorite-only update should leave the notebook in place in the gallery.
        let update_modified = favorite.is_none() || folder.is_some() || tags.is_some();
        let m = self.write_meta(id, update_modified, |m| {
            if let Some(f) = folder {
                m.folder = f;
            }
            if let Some(t) = tags {
                m.tags = t;
            }
            if let Some(f) = favorite {
                m.favorite = f;
            }
        })?;
        let _ = self.index.replace_meta_rows(id, &self.meta_rows(&m));
        Ok(m)
    }

    pub fn set_trashed(&self, id: &str, trashed: bool) -> Result<NotebookMeta> {
        self.write_meta(id, true, |m| m.trashed = if trashed { Some(now_ms()) } else { None })
    }

    /// Permanent delete. Callers confirm with the user first.
    pub fn purge(&self, id: &str) -> Result<()> {
        if self.get_open(id).is_some() {
            return Err(CoreError::new("busy", "close the notebook before deleting it"));
        }
        let dir = self.nb_dir(id)?;
        // rename first so a crash mid-delete never leaves a half-deleted notebook in the library
        let doomed = self.root.join("tmp").join(format!("deleted-{id}"));
        fs::rename(&dir, &doomed)?;
        let _ = self.index.remove_notebook(id);
        fs::remove_dir_all(&doomed)?;
        Ok(())
    }

    pub fn purge_expired_trash(&self) -> Result<usize> {
        let cutoff = now_ms() - TRASH_DAYS * 24 * 3600 * 1000;
        let mut n = 0;
        for e in self.list()?.notebooks {
            if e.meta.trashed.is_some_and(|t| t < cutoff) && self.purge(&e.meta.id).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }

    pub fn duplicate(&self, id: &str) -> Result<NotebookMeta> {
        if let Some(nb) = self.get_open(id) {
            nb.lock().unwrap_or_else(|p| p.into_inner()).flush()?;
        }
        let src = self.nb_dir(id)?;
        ensure_space(&self.root, storage::dir_size(&src))?;
        let tmp = self.tmp_package();
        storage::copy_dir(&src, &tmp, &|p: &Path| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            n == "cache" || n == "lock" || n == "journal.log" || n == "history.json"
        })?;
        let new = new_id();
        let mut meta: NotebookMeta = read_json(&notebook::meta_path(&tmp))?;
        meta.id = new.clone();
        meta.title = format!("{} copy", meta.title);
        meta.created = now_ms();
        meta.modified = now_ms();
        meta.favorite = false;
        write_json(&notebook::meta_path(&tmp), &meta)?;
        self.commit_package(&tmp, &new)?;
        let _ = self.index_notebook(&new);
        Ok(meta)
    }

    pub fn create_folder(&self, path: &str) -> Result<()> {
        let path = normalize_folder(path)?;
        let mut lf = self.library_file();
        if !lf.folders.contains(&path) {
            lf.folders.push(path);
        }
        self.save_library_file(&lf)
    }

    pub fn rename_folder(&self, from: &str, to: &str) -> Result<()> {
        let to = normalize_folder(to)?;
        let mut lf = self.library_file();
        let remap = |f: &str| -> Option<String> {
            if f == from { Some(to.clone()) } else { f.strip_prefix(&format!("{from}/")).map(|rest| format!("{to}/{rest}")) }
        };
        lf.folders = lf.folders.iter().map(|f| remap(f).unwrap_or_else(|| f.clone())).collect();
        self.save_library_file(&lf)?;
        for e in self.list()?.notebooks {
            if let Some(nf) = remap(&e.meta.folder) {
                self.update(&e.meta.id, Some(nf), None, None)?;
            }
        }
        Ok(())
    }

    /// Delete a folder; its notebooks move to the parent folder (never deleted).
    pub fn delete_folder(&self, path: &str) -> Result<()> {
        let parent = path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
        let mut lf = self.library_file();
        lf.folders.retain(|f| f != path && !f.starts_with(&format!("{path}/")));
        self.save_library_file(&lf)?;
        for e in self.list()?.notebooks {
            if e.meta.folder == path || e.meta.folder.starts_with(&format!("{path}/")) {
                self.update(&e.meta.id, Some(parent.clone()), None, None)?;
            }
        }
        Ok(())
    }

    pub fn set_tag_color(&self, tag: &str, color: Option<u32>) -> Result<()> {
        let mut lf = self.library_file();
        match color {
            Some(c) => lf.tag_colors.insert(tag.to_string(), c),
            None => lf.tag_colors.remove(tag),
        };
        self.save_library_file(&lf)
    }

    pub fn rename_tag(&self, from: &str, to: &str) -> Result<()> {
        let to = to.trim();
        for e in self.list()?.notebooks {
            if e.meta.tags.iter().any(|t| t == from) {
                let mut tags: Vec<String> = e.meta.tags.iter().map(|t| if t == from { to.to_string() } else { t.clone() }).filter(|t| !t.is_empty()).collect();
                tags.dedup();
                self.update(&e.meta.id, None, Some(tags), None)?;
            }
        }
        let mut lf = self.library_file();
        if let Some(c) = lf.tag_colors.remove(from) {
            if !to.is_empty() {
                lf.tag_colors.insert(to.to_string(), c);
            }
        }
        self.save_library_file(&lf)
    }

    // ------------------------------------------------------------ search index

    fn meta_rows(&self, m: &NotebookMeta) -> Vec<(String, String, String)> {
        let mut rows = vec![("".to_string(), "title".to_string(), m.title.clone())];
        if !m.tags.is_empty() {
            rows.push(("".into(), "tag".into(), m.tags.join(" ")));
        }
        if !m.folder.is_empty() {
            rows.push(("".into(), "folder".into(), m.folder.replace('/', " ")));
        }
        rows
    }

    /// Rebuild index rows for a notebook (titles, typed text, notes, PDF text layer).
    pub fn index_notebook(&self, id: &str) -> Result<()> {
        let dir = self.nb_dir(id)?;
        let meta: NotebookMeta = match self.get_open(id) {
            Some(nb) => nb.lock().unwrap_or_else(|p| p.into_inner()).meta.clone(),
            None => read_json(&notebook::meta_path(&dir))?,
        };
        if self.index.indexed_revision(id) == Some(meta.revision) && meta.revision > 0 {
            return Ok(());
        }
        let manifest: crate::model::Manifest = read_json(&dir.join("manifest.json"))?;
        let mut rows = self.meta_rows(&meta);
        const MAX_PDF_PAGES: usize = 2000;
        for (i, p) in manifest.pages.iter().enumerate() {
            if let Ok(content) = read_json::<PageContent>(&notebook::page_path(&dir, &p.id)) {
                for o in &content.objects {
                    match o {
                        Object::Text(t) => rows.push((p.id.clone(), "text".into(), t.text.clone())),
                        Object::Note(n) => rows.push((p.id.clone(), "note".into(), n.text.clone())),
                        _ => {}
                    }
                }
            }
            if let PageKind::Pdf { source, index, .. } = &p.kind {
                if i < MAX_PDF_PAGES && crate::pdf::is_ready() {
                    let path = notebook::source_path(&dir, source).to_string_lossy().to_string();
                    if let Ok(text) = crate::pdf::page_text(&path, *index as i32) {
                        rows.push((p.id.clone(), "pdf".into(), text));
                    }
                }
            }
        }
        let sources: Vec<String> = manifest.sources.iter().map(|s| s.hash.clone()).collect();
        self.index.replace_notebook(id, meta.revision, &rows, &sources)
    }

    pub fn reindex_all(&self) -> Result<usize> {
        let list = self.list()?;
        let mut n = 0;
        for e in list.notebooks.iter().filter(|e| e.broken.is_none()) {
            if self.index_notebook(&e.meta.id).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }

    // ------------------------------------------------------------ archives & backups

    /// Write notebooks as a zip archive (the open format, plus a README).
    pub fn export_archive(&self, ids: &[String], dest: &Path, job: &JobHandle) -> Result<u64> {
        for id in ids {
            if let Some(nb) = self.get_open(id) {
                nb.lock().unwrap_or_else(|p| p.into_inner()).flush()?;
            }
        }
        let total: u64 = ids.iter().filter_map(|id| self.nb_dir(id).ok()).map(|d| storage::dir_size(&d)).sum();
        ensure_space(dest.parent().unwrap_or(&self.root), total)?;
        let tmp = dest.with_extension("partial");
        let res = (|| -> Result<u64> {
            let file = fs::File::create(&tmp)?;
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("README.txt", opts)?;
            zip.write_all(ARCHIVE_README.as_bytes())?;
            let mut done = 0u64;
            for id in ids {
                let dir = self.nb_dir(id)?;
                let mut stack = vec![dir.clone()];
                while let Some(d) = stack.pop() {
                    for e in fs::read_dir(&d)?.flatten() {
                        let p = e.path();
                        let name = e.file_name().to_string_lossy().to_string();
                        if name == "cache" || name == "lock" || name.starts_with('.') {
                            continue;
                        }
                        if p.is_dir() {
                            stack.push(p);
                            continue;
                        }
                        let rel = p.strip_prefix(&self.notebooks_dir()).unwrap().to_string_lossy().replace('\\', "/");
                        // PDFs and images are already compressed
                        let o = if name.ends_with(".pdf") || name.ends_with(".jpg") || name.ends_with(".png") { stored } else { opts };
                        zip.start_file(format!("notebooks/{rel}"), o)?;
                        let mut f = fs::File::open(&p)?;
                        let mut buf = vec![0u8; 1 << 20];
                        loop {
                            let n = f.read(&mut buf)?;
                            if n == 0 {
                                break;
                            }
                            zip.write_all(&buf[..n])?;
                            done += n as u64;
                            if !job.progress("archive", done, total) {
                                return Err(CoreError::cancelled());
                            }
                        }
                    }
                }
            }
            let f = zip.finish()?;
            f.sync_all()?;
            Ok(f.metadata()?.len())
        })();
        match res {
            Ok(size) => {
                fs::rename(&tmp, dest)?;
                Ok(size)
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                Err(e)
            }
        }
    }

    /// Import every notebook in an archive. Existing ids are kept: imports get new ids ("keep both")
    /// unless `replace` is set, in which case the existing notebook moves to the trash first.
    pub fn import_archive(&self, src: &Path, replace: bool, job: &JobHandle) -> Result<Vec<NotebookMeta>> {
        let file = fs::File::open(src)?;
        let mut zip = zip::ZipArchive::new(file)?;
        let total: u64 = (0..zip.len()).filter_map(|i| zip.by_index(i).ok().map(|f| f.size())).sum();
        ensure_space(&self.root, total)?;
        let staging = self.tmp_package();
        fs::create_dir_all(&staging)?;
        let res = (|| -> Result<Vec<NotebookMeta>> {
            let mut done = 0;
            for i in 0..zip.len() {
                let mut f = zip.by_index(i)?;
                // enclosed_name rejects absolute paths and `..` (zip-slip)
                let Some(rel) = f.enclosed_name() else { continue };
                let Ok(rel) = rel.strip_prefix("notebooks") else { continue };
                let out = staging.join(rel);
                if f.is_dir() {
                    fs::create_dir_all(&out)?;
                    continue;
                }
                if let Some(p) = out.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut w = fs::File::create(&out)?;
                std::io::copy(&mut f, &mut w)?;
                done += f.size();
                if !job.progress("restore", done, total) {
                    return Err(CoreError::cancelled());
                }
            }
            let mut imported = vec![];
            for e in fs::read_dir(&staging)?.flatten() {
                let old_id = e.file_name().to_string_lossy().to_string();
                let path = e.path();
                let Ok(mut meta) = read_json::<NotebookMeta>(&notebook::meta_path(&path)) else { continue };
                let exists = self.nb_dir(&old_id).map(|d| d.exists()).unwrap_or(false);
                let id = if exists && replace {
                    self.close(&old_id).ok();
                    let doomed = self.root.join("tmp").join(format!("replaced-{old_id}-{}", new_id()));
                    fs::rename(self.nb_dir(&old_id)?, doomed)?;
                    old_id.clone()
                } else if exists {
                    new_id()
                } else {
                    old_id.clone()
                };
                meta.id = id.clone();
                meta.trashed = None;
                write_json(&notebook::meta_path(&path), &meta)?;
                self.commit_package(&path, &id)?;
                let _ = self.index_notebook(&id);
                imported.push(meta);
            }
            Ok(imported)
        })();
        let _ = fs::remove_dir_all(&staging);
        res
    }

    /// Library backup into `dir`, keeping the newest `keep` backups.
    pub fn backup(&self, dir: &Path, keep: usize, job: &JobHandle) -> Result<PathBuf> {
        fs::create_dir_all(dir)?;
        self.flush_all()?;
        let ids: Vec<String> = self.list()?.notebooks.into_iter().filter(|e| e.broken.is_none()).map(|e| e.meta.id).collect();
        let name = format!("notesimple-backup-{}.snbz", now_ms());
        let path = dir.join(&name);
        self.export_archive(&ids, &path, job)?;
        let mut backups: Vec<_> = fs::read_dir(dir)?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let stem = name.to_str()?.strip_suffix(".snbz")?;
                let timestamp = stem.strip_prefix("notesimple-backup-")?.parse::<i64>().ok()?;
                Some((timestamp, entry.path()))
            })
            .collect();
        backups.sort_unstable_by_key(|(timestamp, backup)| (*timestamp, backup == &path));
        while backups.len() > keep.max(1) {
            let _ = fs::remove_file(backups.remove(0).1);
        }
        Ok(path)
    }

    pub fn storage_info(&self) -> Result<Value> {
        let list = self.list()?;
        let mut items = vec![];
        let mut total = 0;
        let mut trash = 0;
        for e in &list.notebooks {
            let size = self.nb_dir(&e.meta.id).map(|d| storage::dir_size(&d)).unwrap_or(0);
            total += size;
            if e.meta.trashed.is_some() {
                trash += size;
            }
            items.push(serde_json::json!({"id": e.meta.id, "title": e.meta.title, "size": size}));
        }
        Ok(serde_json::json!({
            "total": total, "trash": trash, "notebooks": items,
            "free": free_bytes(&self.root),
            "index": fs::metadata(self.root.join("index.sqlite")).map(|m| m.len()).unwrap_or(0),
        }))
    }

    /// Check every notebook's files; report problems without changing anything.
    pub fn verify(&self, deep: bool) -> Result<Value> {
        let mut problems = vec![];
        for e in self.list()?.notebooks {
            if let Some(b) = &e.broken {
                problems.push(serde_json::json!({"notebook": e.meta.id, "problem": b}));
                continue;
            }
            let dir = self.nb_dir(&e.meta.id)?;
            let manifest: Result<crate::model::Manifest> = read_json(&dir.join("manifest.json"));
            let Ok(manifest) = manifest else {
                problems.push(serde_json::json!({"notebook": e.meta.id, "problem": "manifest unreadable"}));
                continue;
            };
            let hashes: HashMap<String, String> = read_json(&dir.join("checksums.json")).unwrap_or_default();
            for p in &manifest.pages {
                let path = notebook::page_path(&dir, &p.id);
                if let Ok(data) = fs::read(&path) {
                    if hashes.get(&p.id).is_some_and(|h| *h != storage::sha256_hex(&data)) {
                        problems.push(serde_json::json!({"notebook": e.meta.id, "page": p.id, "problem": "page checksum mismatch"}));
                    }
                }
            }
            for s in &manifest.sources {
                let path = notebook::source_path(&dir, &s.hash);
                if !path.exists() {
                    problems.push(serde_json::json!({"notebook": e.meta.id, "problem": format!("missing source {}", s.filename)}));
                } else if deep && storage::hash_file(&path).ok().as_deref() != Some(s.hash.as_str()) {
                    problems.push(serde_json::json!({"notebook": e.meta.id, "problem": format!("source {} failed its hash", s.filename)}));
                }
            }
        }
        Ok(serde_json::json!({ "problems": problems }))
    }

    // ------------------------------------------------------------ settings & signatures

    pub fn settings(&self) -> Value { read_json(&self.root.join("settings.json")).unwrap_or_else(|_| serde_json::json!({})) }

    pub fn set_settings(&self, patch: Value) -> Result<Value> {
        let mut s = self.settings();
        if let (Some(obj), Some(p)) = (s.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                obj.insert(k.clone(), v.clone());
            }
        }
        write_json(&self.root.join("settings.json"), &s)?;
        Ok(s)
    }

    fn signatures_path(&self) -> PathBuf { self.root.join("signatures.json") }

    pub fn signatures(&self) -> Vec<Signature> { read_json(&self.signatures_path()).unwrap_or_default() }

    pub fn save_signature(&self, sig: Signature) -> Result<Vec<Signature>> {
        let mut all = self.signatures();
        all.retain(|s| s.id != sig.id);
        all.push(sig);
        write_json(&self.signatures_path(), &all)?;
        Ok(all)
    }

    pub fn delete_signature(&self, id: &str) -> Result<Vec<Signature>> {
        let mut all = self.signatures();
        all.retain(|s| s.id != id);
        write_json(&self.signatures_path(), &all)?;
        Ok(all)
    }
}

/// A saved signature: vector strokes normalized to a box starting at (0, 0).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Signature {
    pub id: Id,
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub strokes: Vec<Stroke>,
}

fn normalize_folder(p: &str) -> Result<String> {
    let parts: Vec<&str> = p.split('/').map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return Err(CoreError::invalid("folder name cannot be empty"));
    }
    if parts.len() > 8 {
        return Err(CoreError::invalid("folders can be nested at most 8 levels deep"));
    }
    Ok(parts.join("/"))
}

const ARCHIVE_README: &str = "Notesimple archive\n\
\n\
This zip holds notebooks in the Notesimple open format (see docs/FORMAT.md in the source\n\
repository). Each folder under notebooks/ is one notebook:\n\
  meta.json       title, folder, tags, timestamps\n\
  manifest.json   page list, source PDFs, bookmarks\n\
  pages/*.json    strokes, shapes, text and other objects per page\n\
  sources/*.pdf   original PDFs, named by SHA-256, never modified\n\
  assets/         inserted images\n\
Import it in the app, or read it with any zip and JSON tool.\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_retention_keeps_newest_managed_backups() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("notebooks")).unwrap();
        let library = Library {
            root: dir.path().into(),
            device: "test".into(),
            index: Index::open(&dir.path().join("index.sqlite")).unwrap(),
            open: Mutex::new(HashMap::new()),
        };
        let backups = dir.path().join("backups");
        fs::create_dir(&backups).unwrap();
        let older = backups.join("notesimple-backup-9.snbz");
        let newer = backups.join("notesimple-backup-10.snbz");
        let manual = backups.join("manual.snbz");
        for path in [&older, &newer, &manual] {
            fs::write(path, []).unwrap();
        }

        let current = library.backup(&backups, 2, &JobHandle::new(None)).unwrap();

        assert!(current.file_name().unwrap().to_str().unwrap().starts_with("notesimple-backup-"));
        assert!(current.is_file());
        assert!(newer.is_file());
        assert!(manual.is_file());
        assert!(!older.exists());
    }

    #[test]
    fn folder_names_are_normalized_and_bounded() {
        assert_eq!(normalize_folder(" School / Math ").unwrap(), "School/Math");
        assert!(normalize_folder("///").is_err());
        assert!(normalize_folder("a/b/c/d/e/f/g/h/i").is_err());
    }
}
