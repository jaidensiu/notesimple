//! PDFium access. PDFium is not thread-safe, so every operation runs under one lock
//! (`with_state`). Open documents and loaded pages are cached with LRU eviction.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use pdfium_render::prelude::*;
use serde::Serialize;

use crate::error::{CoreError, Result};
use crate::model::Affine;

struct Lib(Box<dyn PdfiumLibraryBindings>);
// SAFETY: all calls are serialized through STATE's mutex.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

static LIB: OnceLock<Lib> = OnceLock::new();

const MAX_DOCS: usize = 4;
const MAX_PAGES_PER_DOC: usize = 8;

pub struct Page {
    pub index: i32,
    pub page: FPDF_PAGE,
    pub text: FPDF_TEXTPAGE,
    pub used: u64,
}

pub struct Doc {
    pub doc: FPDF_DOCUMENT,
    pub pages: Vec<Page>,
    pub used: u64,
}

#[derive(Default)]
pub struct State {
    docs: HashMap<String, Doc>,
    tick: u64,
    passwords: HashMap<String, String>,
}

struct Guarded(Mutex<State>);
// SAFETY: raw PDFium handles are only touched while the mutex is held.
unsafe impl Send for Guarded {}
unsafe impl Sync for Guarded {}

static STATE: OnceLock<Guarded> = OnceLock::new();

pub fn init(library_path: &str) -> Result<()> {
    if LIB.get().is_some() {
        return Ok(());
    }
    let bindings = Pdfium::bind_to_library(library_path)
        .map_err(|e| CoreError::pdf(format!("cannot load PDFium from {library_path}: {e:?}")))?;
    unsafe { bindings.FPDF_InitLibrary() };
    let _ = LIB.set(Lib(bindings));
    Ok(())
}

pub fn is_ready() -> bool { LIB.get().is_some() }

pub fn lib() -> Result<&'static dyn PdfiumLibraryBindings> {
    LIB.get().map(|l| l.0.as_ref()).ok_or_else(|| CoreError::pdf("PDF engine not initialized"))
}

pub fn with_state<R>(f: impl FnOnce(&dyn PdfiumLibraryBindings, &mut State) -> Result<R>) -> Result<R> {
    let lib = lib()?;
    let st = STATE.get_or_init(|| Guarded(Mutex::new(State::default())));
    let mut guard = st.0.lock().unwrap_or_else(|p| p.into_inner());
    f(lib, &mut guard)
}

pub fn set_password(path: &str, password: &str) -> Result<()> {
    with_state(|_, st| {
        st.passwords.insert(path.to_string(), password.to_string());
        Ok(())
    })
}

pub fn password_for(path: &str) -> Option<String> {
    with_state(|_, st| Ok(st.passwords.get(path).cloned())).ok().flatten()
}

pub fn forget(path: &str) {
    let _ = with_state(|lib, st| {
        if let Some(d) = st.docs.remove(path) {
            close_doc(lib, d);
        }
        Ok(())
    });
}

fn close_doc(lib: &dyn PdfiumLibraryBindings, d: Doc) {
    unsafe {
        for p in d.pages {
            if !p.text.is_null() {
                lib.FPDFText_ClosePage(p.text);
            }
            lib.FPDF_ClosePage(p.page);
        }
        lib.FPDF_CloseDocument(d.doc);
    }
}

fn last_error(lib: &dyn PdfiumLibraryBindings) -> CoreError {
    match unsafe { lib.FPDF_GetLastError() } {
        3 => CoreError::new("not_pdf", "This file is damaged or not a PDF"),
        4 => CoreError::new("password", "This PDF needs a password"),
        5 => CoreError::new("unsupported", "This PDF uses an unsupported security handler"),
        2 => CoreError::not_found("PDF file not found"),
        _ => CoreError::new("not_pdf", "This file could not be opened as a PDF"),
    }
}

impl State {
    pub fn doc(&mut self, lib: &dyn PdfiumLibraryBindings, path: &str) -> Result<FPDF_DOCUMENT> {
        self.tick += 1;
        let tick = self.tick;
        if let Some(d) = self.docs.get_mut(path) {
            d.used = tick;
            return Ok(d.doc);
        }
        if self.docs.len() >= MAX_DOCS {
            if let Some(oldest) = self.docs.iter().min_by_key(|(_, d)| d.used).map(|(k, _)| k.clone()) {
                let d = self.docs.remove(&oldest).unwrap();
                close_doc(lib, d);
            }
        }
        let pw = self.passwords.get(path).cloned();
        let doc = unsafe { lib.FPDF_LoadDocument(path, pw.as_deref()) };
        if doc.is_null() {
            return Err(last_error(lib));
        }
        self.docs.insert(path.to_string(), Doc { doc, pages: vec![], used: tick });
        Ok(doc)
    }

    pub fn page(&mut self, lib: &dyn PdfiumLibraryBindings, path: &str, index: i32) -> Result<&mut Page> {
        self.doc(lib, path)?;
        self.tick += 1;
        let tick = self.tick;
        let d = self.docs.get_mut(path).unwrap();
        if let Some(pos) = d.pages.iter().position(|p| p.index == index) {
            d.pages[pos].used = tick;
            return Ok(&mut d.pages[pos]);
        }
        if d.pages.len() >= MAX_PAGES_PER_DOC {
            let pos = d.pages.iter().enumerate().min_by_key(|(_, p)| p.used).map(|(i, _)| i).unwrap();
            let p = d.pages.swap_remove(pos);
            unsafe {
                if !p.text.is_null() {
                    lib.FPDFText_ClosePage(p.text);
                }
                lib.FPDF_ClosePage(p.page);
            }
        }
        let page = unsafe { lib.FPDF_LoadPage(d.doc, index) };
        if page.is_null() {
            return Err(CoreError::pdf(format!("cannot load page {}", index + 1)));
        }
        d.pages.push(Page { index, page, text: std::ptr::null_mut(), used: tick });
        Ok(d.pages.last_mut().unwrap())
    }

    pub fn text_page(&mut self, lib: &dyn PdfiumLibraryBindings, path: &str, index: i32) -> Result<(FPDF_PAGE, FPDF_TEXTPAGE)> {
        let p = self.page(lib, path, index)?;
        if p.text.is_null() {
            p.text = unsafe { lib.FPDFText_LoadPage(p.page) };
        }
        if p.text.is_null() {
            return Err(CoreError::pdf("no text layer"));
        }
        Ok((p.page, p.text))
    }
}

// ---------------------------------------------------------------- page geometry

/// Map from base page space (displayed, /Rotate applied, y down, points) to PDF user space.
pub fn base_to_pdf(lib: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> (Affine, f32, f32) {
    unsafe {
        let (w, h) = (lib.FPDF_GetPageWidthF(page), lib.FPDF_GetPageHeightF(page));
        let (sx, sy) = (((w * 64.0).round() as i32).max(1), ((h * 64.0).round() as i32).max(1));
        let map = |dx, dy| {
            let (mut x, mut y) = (0.0f64, 0.0f64);
            lib.FPDF_DeviceToPage(page, 0, 0, sx, sy, 0, dx, dy, &mut x, &mut y);
            (x as f32, y as f32)
        };
        let (p0, p1, p2) = (map(0, 0), map(sx, 0), map(0, sy));
        let m = Affine([(p1.0 - p0.0) / w, (p1.1 - p0.1) / w, (p2.0 - p0.0) / h, (p2.1 - p0.1) / h, p0.0, p0.1]);
        (m, w, h)
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct PdfInfo {
    pub page_count: u32,
    pub sizes: Vec<[f32; 2]>,
    pub title: String,
    pub author: String,
    pub has_text: bool,
    pub signed: bool,
    pub encrypted: bool,
    pub has_forms: bool,
    pub restricts_annotation: bool,
}

fn meta(lib: &dyn PdfiumLibraryBindings, doc: FPDF_DOCUMENT, tag: &str) -> String {
    unsafe {
        let n = lib.FPDF_GetMetaText(doc, tag, std::ptr::null_mut(), 0);
        if n <= 2 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize / 2];
        lib.FPDF_GetMetaText(doc, tag, buf.as_mut_ptr() as *mut c_void, n);
        from_wide(&buf)
    }
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn to_wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

pub fn probe(path: &str) -> Result<PdfInfo> {
    with_state(|lib, st| {
        let doc = st.doc(lib, path)?;
        unsafe {
            let count = lib.FPDF_GetPageCount(doc).max(0) as u32;
            if count == 0 {
                return Err(CoreError::new("not_pdf", "This PDF has no pages"));
            }
            let mut sizes = Vec::with_capacity(count as usize);
            for i in 0..count as i32 {
                let mut s = FS_SIZEF { width: 0.0, height: 0.0 };
                lib.FPDF_GetPageSizeByIndexF(doc, i, &mut s);
                sizes.push([s.width.max(1.0), s.height.max(1.0)]);
            }
            let encrypted = lib.FPDF_GetSecurityHandlerRevision(doc) != -1;
            let perms = lib.FPDF_GetDocPermissions(doc);
            Ok(PdfInfo {
                page_count: count,
                sizes,
                title: meta(lib, doc, "Title"),
                author: meta(lib, doc, "Author"),
                has_text: false,
                signed: lib.FPDF_GetSignatureCount(doc) > 0,
                encrypted,
                has_forms: lib.FPDF_GetFormType(doc) != 0,
                // bit 6: modify annotations / fill forms
                restricts_annotation: encrypted && perms & 0x20 == 0,
            })
        }
    })
    .and_then(|mut info| {
        // sample a few pages for a text layer
        let sample = info.page_count.min(5) as i32;
        info.has_text = (0..sample).any(|i| page_char_count(path, i).unwrap_or(0) > 0);
        Ok(info)
    })
}

pub fn page_char_count(path: &str, index: i32) -> Result<i32> {
    with_state(|lib, st| {
        let (_, tp) = st.text_page(lib, path, index)?;
        Ok(unsafe { lib.FPDFText_CountChars(tp) })
    })
}

/// Render page content into an RGBA buffer. `base_to_px` maps base page space to pixels.
pub fn render(path: &str, index: i32, base_to_px: &Affine, buf: &mut [u8], w: u32, h: u32, annots: bool) -> Result<()> {
    with_state(|lib, st| {
        let page = st.page(lib, path, index)?.page;
        unsafe {
            let (pw, ph) = (lib.FPDF_GetPageWidthF(page), lib.FPDF_GetPageHeightF(page));
            // PDFium maps the page onto an integer-sized rect before applying our matrix; undo that rounding.
            let fix = Affine::scale(pw / pw.floor().max(1.0), ph / ph.floor().max(1.0));
            let m = fix.then(base_to_px).0;
            let bmp = lib.FPDFBitmap_CreateEx(w as i32, h as i32, 4, buf.as_mut_ptr() as *mut c_void, (w * 4) as i32);
            if bmp.is_null() {
                return Err(CoreError::pdf("bitmap allocation failed"));
            }
            let matrix = FS_MATRIX { a: m[0], b: m[1], c: m[2], d: m[3], e: m[4], f: m[5] };
            let clip = FS_RECTF { left: 0.0, top: 0.0, right: w as f32, bottom: h as f32 };
            // 0x10 = FPDF_REVERSE_BYTE_ORDER (RGBA), 0x01 = FPDF_ANNOT
            let flags = 0x10 | if annots { 0x01 } else { 0 };
            lib.FPDF_RenderPageBitmapWithMatrix(bmp, page, &matrix, &clip, flags);
            lib.FPDFBitmap_Destroy(bmp);
        }
        Ok(())
    })
}

// ---------------------------------------------------------------- text layer

fn rect_to_base(m_inv: &Affine, l: f64, t: f64, r: f64, b: f64) -> [f32; 4] {
    let (x0, y0) = m_inv.apply(l as f32, t as f32);
    let (x1, y1) = m_inv.apply(r as f32, b as f32);
    [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
}

fn is_word_char(c: u32) -> bool { char::from_u32(c).is_some_and(|c| c.is_alphanumeric() || c == '\'' || c == '-') }

#[derive(Serialize, Debug, Clone)]
pub struct TextSpan {
    pub start: i32,
    pub end: i32,
    pub rects: Vec<[f32; 4]>,
    pub text: String,
}

/// Character index nearest a base-space point, or -1.
pub fn char_at(path: &str, index: i32, x: f32, y: f32, tolerance: f32) -> Result<i32> {
    with_state(|lib, st| {
        let (page, tp) = st.text_page(lib, path, index)?;
        let (m, _, _) = base_to_pdf(lib, page);
        let (ux, uy) = m.apply(x, y);
        Ok(unsafe { lib.FPDFText_GetCharIndexAtPos(tp, ux as f64, uy as f64, tolerance as f64, tolerance as f64) })
    })
}

/// Text between two base-space points, snapped to whole words.
pub fn span_between(path: &str, index: i32, a: (f32, f32), b: (f32, f32)) -> Result<Option<TextSpan>> {
    let ca = char_at(path, index, a.0, a.1, 12.0)?;
    let cb = char_at(path, index, b.0, b.1, 12.0)?;
    if ca < 0 || cb < 0 {
        return Ok(None);
    }
    with_state(|lib, st| {
        let (page, tp) = st.text_page(lib, path, index)?;
        unsafe {
            let n = lib.FPDFText_CountChars(tp);
            let (mut s, mut e) = (ca.min(cb), ca.max(cb));
            while s > 0 && is_word_char(lib.FPDFText_GetUnicode(tp, s - 1)) {
                s -= 1;
            }
            while e + 1 < n && is_word_char(lib.FPDFText_GetUnicode(tp, e + 1)) {
                e += 1;
            }
            Ok(Some(span(lib, page, tp, s, e)))
        }
    })
}

unsafe fn span(lib: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, tp: FPDF_TEXTPAGE, s: i32, e: i32) -> TextSpan {
    unsafe {
        let (m, _, _) = base_to_pdf(lib, page);
        let inv = m.invert().unwrap_or(Affine::IDENTITY);
        let count = e - s + 1;
        let nr = lib.FPDFText_CountRects(tp, s, count);
        let mut rects = Vec::with_capacity(nr.max(0) as usize);
        for i in 0..nr {
            let (mut l, mut t, mut r, mut b) = (0.0, 0.0, 0.0, 0.0);
            if lib.FPDFText_GetRect(tp, i, &mut l, &mut t, &mut r, &mut b) != 0 {
                rects.push(rect_to_base(&inv, l, t, r, b));
            }
        }
        let mut buf = vec![0u16; count as usize + 1];
        lib.FPDFText_GetText(tp, s, count, buf.as_mut_ptr());
        TextSpan { start: s, end: e, rects, text: from_wide(&buf) }
    }
}

pub fn page_text(path: &str, index: i32) -> Result<String> {
    with_state(|lib, st| {
        let (_, tp) = st.text_page(lib, path, index)?;
        unsafe {
            let n = lib.FPDFText_CountChars(tp);
            if n <= 0 {
                return Ok(String::new());
            }
            let mut buf = vec![0u16; n as usize + 1];
            lib.FPDFText_GetText(tp, 0, n, buf.as_mut_ptr());
            Ok(from_wide(&buf))
        }
    })
}

pub fn search_page(path: &str, index: i32, query: &str) -> Result<Vec<TextSpan>> {
    if query.trim().is_empty() {
        return Ok(vec![]);
    }
    with_state(|lib, st| {
        let (page, tp) = st.text_page(lib, path, index)?;
        let q = to_wide(query);
        let mut out = vec![];
        unsafe {
            let h = lib.FPDFText_FindStart(tp, q.as_ptr(), 0, 0);
            if h.is_null() {
                return Ok(out);
            }
            while lib.FPDFText_FindNext(h) != 0 && out.len() < 500 {
                let s = lib.FPDFText_GetSchResultIndex(h);
                let c = lib.FPDFText_GetSchCount(h);
                if c > 0 {
                    out.push(span(lib, page, tp, s, s + c - 1));
                }
            }
            lib.FPDFText_FindClose(h);
        }
        Ok(out)
    })
}

// ---------------------------------------------------------------- outline

#[derive(Serialize, Debug, Clone)]
pub struct OutlineItem {
    pub title: String,
    /// Source page index, or -1 when the destination is outside the document.
    pub page: i32,
    pub children: Vec<OutlineItem>,
}

pub fn outline(path: &str) -> Result<Vec<OutlineItem>> {
    with_state(|lib, st| {
        let doc = st.doc(lib, path)?;
        unsafe fn walk(lib: &dyn PdfiumLibraryBindings, doc: FPDF_DOCUMENT, parent: FPDF_BOOKMARK, depth: u32, budget: &mut u32) -> Vec<OutlineItem> {
            let mut out = vec![];
            if depth > 16 {
                return out;
            }
            unsafe {
                let mut bm = lib.FPDFBookmark_GetFirstChild(doc, parent);
                while !bm.is_null() && *budget > 0 {
                    *budget -= 1;
                    let n = lib.FPDFBookmark_GetTitle(bm, std::ptr::null_mut(), 0);
                    let mut buf = vec![0u16; (n as usize / 2).max(1)];
                    lib.FPDFBookmark_GetTitle(bm, buf.as_mut_ptr() as *mut c_void, n);
                    let dest = lib.FPDFBookmark_GetDest(doc, bm);
                    let page = if dest.is_null() { -1 } else { lib.FPDFDest_GetDestPageIndex(doc, dest) };
                    let children = walk(lib, doc, bm, depth + 1, budget);
                    out.push(OutlineItem { title: from_wide(&buf), page, children });
                    bm = lib.FPDFBookmark_GetNextSibling(doc, bm);
                }
            }
            out
        }
        // the budget guards against cyclic outlines in malformed files
        let mut budget = 5000;
        Ok(unsafe { walk(lib, doc, std::ptr::null_mut(), 0, &mut budget) })
    })
}
