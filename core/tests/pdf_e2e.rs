//! End-to-end core loop against real PDFium: import -> annotate -> render -> export -> verify.
//! Needs SUPERNOTES_PDFIUM=/path/to/libpdfium; skipped otherwise.

use std::path::Path;

use serde_json::{Value, json};
use supernotes_core::api::call;
use supernotes_core::pdf;

fn ok(method: &str, args: Value) -> Value {
    let out: Value = serde_json::from_str(&call(method, &args.to_string())).unwrap();
    assert!(out.get("err").is_none(), "{method} failed: {out}");
    out["ok"].clone()
}

/// A 2-page source: page 1 upright with text, page 2 rotated 90° with a black square.
fn make_source(path: &Path) {
    use pdfium_render::prelude::*;
    pdf::with_state(|lib, _| unsafe {
        let doc = lib.FPDF_CreateNewDocument();
        let p1 = lib.FPDFPage_New(doc, 0, 612.0, 792.0);
        let font = lib.FPDFText_LoadFont(doc, supernotes_core::scene::FONT_BYTES.as_ptr(), supernotes_core::scene::FONT_BYTES.len() as u32, 2, 1);
        let t = lib.FPDFPageObj_CreateTextObj(doc, font, 18.0);
        let w = pdf::to_wide("Hello eigenvalue world");
        lib.FPDFText_SetText(t, w.as_ptr());
        lib.FPDFPageObj_Transform(t, 1.0, 0.0, 0.0, 1.0, 72.0, 700.0);
        lib.FPDFPage_InsertObject(p1, t);
        lib.FPDFPage_GenerateContent(p1);
        lib.FPDF_ClosePage(p1);
        let p2 = lib.FPDFPage_New(doc, 1, 612.0, 792.0);
        let sq = lib.FPDFPageObj_CreateNewRect(100.0, 100.0, 50.0, 50.0);
        lib.FPDFPageObj_SetFillColor(sq, 0, 0, 0, 255);
        lib.FPDFPath_SetDrawMode(sq, 1, 0);
        lib.FPDFPage_InsertObject(p2, sq);
        lib.FPDFPage_SetRotation(p2, 1);
        lib.FPDFPage_GenerateContent(p2);
        lib.FPDF_ClosePage(p2);
        #[repr(C)]
        struct W {
            base: FPDF_FILEWRITE,
            out: Vec<u8>,
        }
        unsafe extern "C" fn wb(this: *mut FPDF_FILEWRITE, data: *const std::ffi::c_void, size: std::os::raw::c_ulong) -> std::os::raw::c_int {
            unsafe {
                let w = &mut *(this as *mut W);
                w.out.extend_from_slice(std::slice::from_raw_parts(data as *const u8, size as usize));
            }
            1
        }
        let mut wr = W { base: FPDF_FILEWRITE { version: 1, WriteBlock: Some(wb) }, out: vec![] };
        lib.FPDF_SaveAsCopy(doc, &mut wr.base, 2);
        lib.FPDFFont_Close(font);
        lib.FPDF_CloseDocument(doc);
        std::fs::write(path, &wr.out).unwrap();
        Ok(())
    })
    .unwrap();
}

fn pixel(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

fn dark(p: [u8; 4]) -> bool { p[0] < 80 && p[1] < 80 && p[2] < 80 }

#[test]
fn core_loop() {
    let Ok(lib_path) = std::env::var("SUPERNOTES_PDFIUM") else {
        eprintln!("SUPERNOTES_PDFIUM not set; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    ok("init", json!({ "root": root, "pdfium": lib_path, "device": "test" }));
    let src = dir.path().join("lecture.pdf");
    make_source(&src);

    // import
    let meta = ok("library.import_pdf", json!({ "path": src, "job": "j1" }));
    let id = meta["id"].as_str().unwrap().to_string();
    assert_eq!(meta["title"], "lecture");
    let dup: Value = serde_json::from_str(&call("library.import_pdf", &json!({ "path": src }).to_string())).unwrap();
    assert_eq!(dup["err"]["code"], "duplicate", "same hash is detected: {dup}");

    let st = ok("nb.open", json!({ "id": id }));
    let pages = st["pages"].as_array().unwrap().clone();
    assert_eq!(pages.len(), 2);
    assert_eq!((pages[1]["width"].as_f64().unwrap(), pages[1]["height"].as_f64().unwrap()), (792.0, 612.0), "rotated page swaps size");
    let (p1, p2) = (pages[0]["id"].as_str().unwrap(), pages[1]["id"].as_str().unwrap());

    // where does the black square (user space 100..150) land in base space on the rotated page?
    let probe = |x: f32, y: f32| -> (f32, f32) {
        let pdf_path = root.join("notebooks").join(&id).join("sources").join(format!("{}.pdf", pages[1]["source"].as_str().unwrap()));
        pdf::with_state(|lib, st| {
            let pg = st.page(lib, &pdf_path.to_string_lossy(), 1)?.page;
            let (m, _, _) = pdf::base_to_pdf(lib, pg);
            Ok(m.invert().unwrap().apply(x, y))
        })
        .unwrap()
    };
    let (sx, sy) = probe(125.0, 125.0);

    // annotate: a stroke right through the square's centre, and a text-snap highlight on page 1
    let stroke = json!({
        "id": "", "tool": "ballpoint", "color": 0xFFFF0000u32, "width": 3.0, "smoothing": 0.0, "pressure": false,
        "points": [ (sx - 60.0) as i64 * 100, (sy * 100.0) as i64, 500, 0, 3000, 0, 0, 8, 3000, 0, 0, 8, 3000, 0, 0, 8 ]
    });
    ok("nb.add_stroke", json!({ "id": id, "page": p2, "stroke": stroke }));
    let hl = ok("nb.text_markup", json!({ "id": id, "page": p1, "from": [130.0, 88.0], "to": [150.0, 88.0], "kind": "highlight", "color": 0x66FFEB3Bu32 }));
    let txt = hl["object"]["text"].as_str().unwrap_or("");
    assert!(txt.contains("eigenvalue"), "text-snap highlight snaps to the word: {hl}");

    // render: the PDF square and the stroke both land where page geometry says
    let (w, h) = (792u32, 612u32);
    let mut buf = vec![0u8; (w * h * 4) as usize];
    supernotes_core::api::render_tile(&id, p2, 1.0, 0.0, 0.0, w, h, 0, &mut buf).unwrap();
    assert!(dark(pixel(&buf, w, (sx + 15.0) as u32, (sy + 15.0) as u32)), "PDF content at the expected base position");
    let red = pixel(&buf, w, (sx - 30.0) as u32, sy as u32);
    assert!(red[0] > 200 && red[1] < 80, "stroke rendered at its base position: {red:?}");

    // undo/redo round trip
    ok("nb.undo", json!({ "id": id }));
    ok("nb.redo", json!({ "id": id }));

    // export flattened
    let out = dir.path().join("out.pdf");
    let res = ok("nb.export_pdf", json!({ "id": id, "path": out, "job": "j2" }));
    assert_eq!(res["pages"], 2);
    let out_s = out.to_string_lossy().to_string();
    let info = pdf::probe(&out_s).unwrap();
    assert_eq!(info.page_count, 2);
    assert!(pdf::page_text(&out_s, 0).unwrap().contains("eigenvalue"), "source text stays selectable");
    assert_eq!(info.title, "lecture", "info dictionary written");
    // exported page 2: square and stroke at the same base positions as in the app
    pdf::with_state(|lib, st| {
        let pg = st.page(lib, &out_s, 1)?.page;
        assert_eq!(unsafe { lib.FPDFPage_GetRotation(pg) }, 1, "rotation preserved");
        Ok(())
    })
    .unwrap();
    let mut ebuf = vec![0u8; (w * h * 4) as usize];
    ebuf.fill(255);
    pdf::render(&out_s, 1, &supernotes_core::model::Affine::IDENTITY, &mut ebuf, w, h, true).unwrap();
    assert!(dark(pixel(&ebuf, w, (sx + 15.0) as u32, (sy + 15.0) as u32)));
    let red = pixel(&ebuf, w, (sx - 30.0) as u32, sy as u32);
    assert!(red[0] > 200 && red[1] < 80, "exported stroke lands on the same spot: {red:?}");
    let src_size = std::fs::metadata(&src).unwrap().len();
    let out_size = std::fs::metadata(&out).unwrap().len();
    eprintln!("source {src_size} B, export {out_size} B");

    // standard annotations: the highlight becomes a real annotation other viewers can edit
    let out2 = dir.path().join("out-annots.pdf");
    ok("nb.export_pdf", json!({ "id": id, "path": out2, "options": { "mode": "standard" } }));
    let o2 = out2.to_string_lossy().to_string();
    let annots = pdf::with_state(|lib, st| {
        let pg = st.page(lib, &o2, 0)?.page;
        Ok(unsafe { lib.FPDFPage_GetAnnotCount(pg) })
    })
    .unwrap();
    assert!(annots >= 1, "highlight exported as an annotation");

    // images, archive round trip, search
    let imgs = ok("nb.export_images", json!({ "id": id, "dir": dir.path().join("png"), "dpi": 72 }));
    assert_eq!(imgs.as_array().unwrap().len(), 2);
    let thumb = supernotes_core::api::thumbnail(&id, None, 120).unwrap();
    assert_eq!(&thumb[1..4], b"PNG");
    ok("nb.close", json!({ "id": id }));
    let archive = dir.path().join("backup.snbz");
    ok("library.export_archive", json!({ "ids": [id], "path": archive }));
    let restored = ok("library.import_archive", json!({ "path": archive }));
    assert_ne!(restored[0]["id"], json!(id), "keep-both gives the copy a new id");
    ok("library.reindex", json!({}));
    let hits = ok("library.search", json!({ "query": "eigenval" }));
    assert!(hits.as_array().unwrap().iter().any(|h| h["kind"] == "pdf"), "PDF text indexed: {hits}");
    let listing = ok("library.list", json!({}));
    assert_eq!(listing["notebooks"].as_array().unwrap().len(), 2);
}
