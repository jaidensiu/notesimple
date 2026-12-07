//! JSON control-plane API. Every call returns `{"ok": value}` or `{"err": {"code", "message"}}`.
//! Hot paths (tiles, wet-ink geometry) have dedicated binary entry points in `ffi`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::edit::{self, EraseMode};
use crate::error::{CoreError, Result};
use crate::export::{self, ExportOptions, Snapshot};
use crate::library::{self, JobHandle, Library};
use crate::model::*;
use crate::notebook::{Changes, Notebook, Op};

pub fn call(method: &str, args: &str) -> String {
    let res = std::panic::catch_unwind(|| -> Result<Value> {
        let args: Value = if args.trim().is_empty() { json!({}) } else { serde_json::from_str(args).map_err(|e| CoreError::invalid(format!("bad arguments: {e}")))? };
        dispatch(method, &args)
    });
    let v = match res {
        Ok(Ok(v)) => json!({ "ok": v }),
        Ok(Err(e)) => json!({ "err": { "code": e.code, "message": e.message } }),
        Err(p) => {
            let msg = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "internal error".into());
            json!({ "err": { "code": "panic", "message": msg } })
        }
    };
    v.to_string()
}

fn arg<T: DeserializeOwned>(a: &Value, key: &str) -> Result<T> {
    let v = a.get(key).cloned().unwrap_or(Value::Null);
    serde_json::from_value(v).map_err(|e| CoreError::invalid(format!("argument `{key}`: {e}")))
}

fn opt<T: DeserializeOwned>(a: &Value, key: &str) -> Result<Option<T>> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| CoreError::invalid(format!("argument `{key}`: {e}"))),
    }
}

fn lib() -> Result<&'static Library> { library::get() }

/// Accept strokes either in file format (`points`, delta-encoded) or as `raw`: [x, y, p, t, ...].
fn stroke_arg(v: &Value) -> Result<Stroke> {
    let mut v = v.clone();
    if let Some(raw) = v.get("raw").and_then(|r| r.as_array()).cloned() {
        let floats: Vec<f32> = raw.iter().map(|x| x.as_f64().unwrap_or(f64::NAN) as f32).collect();
        let pts: Vec<Pt> = floats.chunks_exact(4).map(|c| Pt { x: c[0], y: c[1], p: c[2], t: c[3] }).collect();
        let obj = v.as_object_mut().ok_or_else(|| CoreError::invalid("stroke must be an object"))?;
        obj.remove("raw");
        obj.insert("points".into(), serde_json::to_value(Points(pts))?);
        if !obj.contains_key("id") {
            obj.insert("id".into(), json!(""));
        }
    }
    serde_json::from_value(v).map_err(|e| CoreError::invalid(format!("stroke: {e}")))
}

fn changes(nb: &Notebook, ch: Changes) -> Value {
    let revs: serde_json::Map<String, Value> = ch.pages.iter().filter_map(|id| nb.page_ref(id).map(|p| (id.clone(), json!(p.rev)))).collect();
    json!({ "pages": ch.pages, "revs": revs, "structure": ch.structure, "can_undo": nb.can_undo(), "can_redo": nb.can_redo() })
}

pub fn page_json(p: &PageRef, nb: &Notebook) -> Value {
    let (dw, dh) = p.display_size();
    let (bw, bh) = p.base_size();
    let mut v = json!({ "id": p.id, "rotation": p.rotation, "rev": p.rev, "width": dw, "height": dh, "base_width": bw, "base_height": bh });
    match &p.kind {
        PageKind::Blank { template, .. } => {
            v["kind"] = json!("blank");
            v["template"] = serde_json::to_value(template).unwrap_or(Value::Null);
        }
        PageKind::Pdf { source, index, .. } => {
            v["kind"] = json!("pdf");
            v["source"] = json!(source);
            v["index"] = json!(index);
            v["has_text"] = json!(nb.manifest.sources.iter().find(|s| &s.hash == source).is_some_and(|s| s.has_text));
        }
    }
    v
}

fn notebook_state(nb: &Notebook) -> Value {
    json!({
        "meta": nb.meta,
        "pages": nb.manifest.pages.iter().map(|p| page_json(p, nb)).collect::<Vec<_>>(),
        "sources": nb.manifest.sources,
        "bookmarks": nb.manifest.bookmarks,
        "trash": nb.manifest.page_trash.iter().map(|t| json!({"page": page_json(&t.page, nb), "deleted": t.deleted, "index": t.index})).collect::<Vec<_>>(),
        "read_only": nb.read_only,
        "recovered": nb.recovered,
        "corrupt": nb.corrupt_pages,
        "can_undo": nb.can_undo(),
        "can_redo": nb.can_redo(),
        "history_truncated": nb.history_truncated,
    })
}

fn with_nb<R>(a: &Value, f: impl FnOnce(&mut Notebook) -> Result<R>) -> Result<R> {
    let id: String = arg(a, "id")?;
    lib()?.with(&id, f)
}

fn snapshot(id: &str, page_ids: Option<&[String]>) -> Result<Snapshot> {
    lib()?.with(id, |nb| {
        nb.flush()?;
        let refs: Vec<PageRef> = nb.manifest.pages.clone();
        let mut pages = Vec::with_capacity(refs.len());
        for p in refs {
            if page_ids.is_some_and(|ids| !ids.contains(&p.id)) {
                continue;
            }
            let c = nb.content(&p.id)?;
            pages.push((p, c));
        }
        Ok(Snapshot { title: nb.meta.title.clone(), pages, dir: nb.dir.clone(), sources: nb.manifest.sources.clone() })
    })
}

fn lock_file_check(nb: &Notebook, device: &str) -> Option<Value> {
    let path = nb.dir.join("lock");
    let now = now_ms();
    let warn = std::fs::read(&path)
        .ok()
        .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
        .filter(|v| v["device"].as_str() != Some(device) && now - v["time"].as_i64().unwrap_or(0) < 15 * 60 * 1000)
        .map(|v| json!({ "device": v["device"], "time": v["time"] }));
    let _ = std::fs::write(&path, json!({ "device": device, "time": now }).to_string());
    warn
}

fn dispatch(method: &str, a: &Value) -> Result<Value> {
    match method {
        "init" => {
            let root: String = arg(a, "root")?;
            let device: String = opt(a, "device")?.unwrap_or_else(|| "device".into());
            // a missing PDF engine must not lock users out of their notebooks: report it and carry on
            let pdf_error = match opt::<String>(a, "pdfium")? {
                Some(p) => crate::pdf::init(&p).err().map(|e| e.message),
                None => None,
            };
            library::init(Path::new(&root), &device)?;
            Ok(json!({ "format": FORMAT_VERSION, "version": env!("CARGO_PKG_VERSION"), "pdf": crate::pdf::is_ready(), "pdf_error": pdf_error }))
        }

        // -------------------------------------------------------- library
        "library.list" => Ok(serde_json::to_value(lib()?.list()?)?),
        "library.create" => {
            let template: Template = opt(a, "template")?.unwrap_or_default();
            let meta = lib()?.create(
                &opt::<String>(a, "title")?.unwrap_or_else(|| "Untitled".into()),
                &opt::<String>(a, "folder")?.unwrap_or_default(),
                template,
                opt(a, "width")?.unwrap_or(595.0),
                opt(a, "height")?.unwrap_or(842.0),
                opt(a, "pages")?.unwrap_or(1),
            )?;
            Ok(serde_json::to_value(meta)?)
        }
        "library.import_pdf" => {
            let job_id: Option<String> = opt(a, "job")?;
            let job = JobHandle::new(job_id.as_deref());
            let path: String = arg(a, "path")?;
            let res = lib()?.import_pdf(
                Path::new(&path),
                opt::<String>(a, "title")?.as_deref(),
                &opt::<String>(a, "folder")?.unwrap_or_default(),
                opt::<String>(a, "password")?.as_deref(),
                opt(a, "allow_duplicate")?.unwrap_or(false),
                &job,
            );
            if let Some(j) = job_id {
                library::job_finish(&j);
            }
            Ok(serde_json::to_value(res?)?)
        }
        "library.rename" => Ok(serde_json::to_value(lib()?.rename(&arg::<String>(a, "id")?, &arg::<String>(a, "title")?)?)?),
        "library.update" => Ok(serde_json::to_value(lib()?.update(&arg::<String>(a, "id")?, opt(a, "folder")?, opt(a, "tags")?, opt(a, "favorite")?)?)?),
        "library.trash" | "library.restore" => {
            let ids: Vec<String> = arg(a, "ids")?;
            for id in &ids {
                lib()?.set_trashed(id, method == "library.trash")?;
            }
            Ok(json!(ids.len()))
        }
        "library.purge" => {
            let ids: Vec<String> = arg(a, "ids")?;
            for id in &ids {
                lib()?.purge(id)?;
            }
            Ok(json!(ids.len()))
        }
        "library.empty_trash" => {
            let l = lib()?;
            let mut n = 0;
            for e in l.list()?.notebooks {
                if e.meta.trashed.is_some() {
                    l.purge(&e.meta.id)?;
                    n += 1;
                }
            }
            Ok(json!(n))
        }
        "library.duplicate" => Ok(serde_json::to_value(lib()?.duplicate(&arg::<String>(a, "id")?)?)?),
        "library.folder.create" => lib()?.create_folder(&arg::<String>(a, "path")?).map(|_| json!(true)),
        "library.folder.rename" => lib()?.rename_folder(&arg::<String>(a, "from")?, &arg::<String>(a, "to")?).map(|_| json!(true)),
        "library.folder.delete" => lib()?.delete_folder(&arg::<String>(a, "path")?).map(|_| json!(true)),
        "library.tag.color" => lib()?.set_tag_color(&arg::<String>(a, "tag")?, opt(a, "color")?).map(|_| json!(true)),
        "library.tag.rename" => lib()?.rename_tag(&arg::<String>(a, "from")?, &arg::<String>(a, "to")?).map(|_| json!(true)),
        "library.search" => Ok(serde_json::to_value(lib()?.index.search(&arg::<String>(a, "query")?, opt(a, "limit")?.unwrap_or(100))?)?),
        "library.reindex" => match opt::<String>(a, "id")? {
            Some(id) => lib()?.index_notebook(&id).map(|_| json!(1)),
            None => lib()?.reindex_all().map(|n| json!(n)),
        },
        "library.storage" => lib()?.storage_info(),
        "library.verify" => lib()?.verify(opt(a, "deep")?.unwrap_or(false)),
        "library.export_archive" => {
            let job_id: Option<String> = opt(a, "job")?;
            let job = JobHandle::new(job_id.as_deref());
            let res = lib()?.export_archive(&arg::<Vec<String>>(a, "ids")?, Path::new(&arg::<String>(a, "path")?), &job);
            if let Some(j) = job_id {
                library::job_finish(&j);
            }
            Ok(json!({ "size": res? }))
        }
        "library.import_archive" => {
            let job_id: Option<String> = opt(a, "job")?;
            let job = JobHandle::new(job_id.as_deref());
            let res = lib()?.import_archive(Path::new(&arg::<String>(a, "path")?), opt(a, "replace")?.unwrap_or(false), &job);
            if let Some(j) = job_id {
                library::job_finish(&j);
            }
            Ok(serde_json::to_value(res?)?)
        }
        "library.backup" => {
            let job_id: Option<String> = opt(a, "job")?;
            let job = JobHandle::new(job_id.as_deref());
            let res = lib()?.backup(Path::new(&arg::<String>(a, "dir")?), opt(a, "keep")?.unwrap_or(5), &job);
            if let Some(j) = job_id {
                library::job_finish(&j);
            }
            Ok(json!({ "path": res?.to_string_lossy() }))
        }
        "library.flush_all" => lib()?.flush_all().map(|_| json!(true)),
        "job.status" => Ok(serde_json::to_value(library::job_status(&arg::<String>(a, "job")?))?),
        "job.cancel" => {
            library::job_cancel(&arg::<String>(a, "job")?);
            Ok(json!(true))
        }
        "settings.get" => Ok(lib()?.settings()),
        "settings.set" => lib()?.set_settings(arg(a, "patch")?),
        "signatures.list" => Ok(serde_json::to_value(lib()?.signatures())?),
        "signatures.save" => {
            let strokes: Vec<Stroke> = a.get("strokes").and_then(|v| v.as_array()).map(|arr| arr.iter().map(stroke_arg).collect::<Result<Vec<_>>>()).transpose()?.unwrap_or_default();
            let mut b = Rect::EMPTY;
            for s in &strokes {
                b.union(&crate::geometry::stroke_bounds(s));
            }
            if b.is_empty() {
                return Err(CoreError::invalid("signature is empty"));
            }
            let m = Affine::translate(-b.l, -b.t);
            let strokes = strokes
                .iter()
                .filter_map(|s| if let Object::Stroke(s) = edit::transform_object(&Object::Stroke(s.clone()), &m) { Some(s) } else { None })
                .collect();
            let sig = library::Signature { id: new_id(), name: opt(a, "name")?.unwrap_or_else(|| "Signature".into()), width: b.width(), height: b.height(), strokes };
            Ok(serde_json::to_value(lib()?.save_signature(sig)?)?)
        }
        "signatures.delete" => Ok(serde_json::to_value(lib()?.delete_signature(&arg::<String>(a, "sig")?)?)?),

        // -------------------------------------------------------- notebook session
        "nb.open" => {
            let id: String = arg(a, "id")?;
            let l = lib()?;
            let nb = l.open(&id)?;
            let mut g = nb.lock().unwrap_or_else(|p| p.into_inner());
            let mut st = notebook_state(&g);
            st["elsewhere"] = lock_file_check(&g, &l.device).unwrap_or(Value::Null);
            g.recovered = 0;
            Ok(st)
        }
        "nb.close" => lib()?.close(&arg::<String>(a, "id")?).map(|_| json!(true)),
        "nb.flush" => with_nb(a, |nb| nb.flush().map(|_| json!(true))),
        "nb.state" => with_nb(a, |nb| Ok(notebook_state(nb))),
        "nb.unlock" => with_nb(a, |nb| {
            let hash: String = arg(a, "source")?;
            let path = nb.source_path(&hash).to_string_lossy().to_string();
            crate::pdf::forget(&path);
            crate::pdf::set_password(&path, &arg::<String>(a, "password")?)?;
            crate::pdf::probe(&path).map(|_| json!(true))
        }),
        "nb.set_position" => with_nb(a, |nb| {
            nb.meta.last_page = opt(a, "page")?.unwrap_or(nb.meta.last_page);
            nb.meta.last_zoom = opt(a, "zoom")?.unwrap_or(nb.meta.last_zoom);
            nb.save_meta().map(|_| json!(true))
        }),
        "nb.edit" => with_nb(a, |nb| {
            let ops: Vec<Op> = arg(a, "ops")?;
            let ch = nb.edit(ops)?;
            Ok(changes(nb, ch))
        }),
        "nb.undo" => with_nb(a, |nb| {
            let ch = nb.undo()?.unwrap_or_default();
            Ok(changes(nb, ch))
        }),
        "nb.redo" => with_nb(a, |nb| {
            let ch = nb.redo()?.unwrap_or_default();
            Ok(changes(nb, ch))
        }),
        "nb.gesture" => with_nb(a, |nb| {
            if arg::<bool>(a, "begin")? { nb.begin_gesture() } else { nb.end_gesture() }
            Ok(json!({ "can_undo": nb.can_undo(), "can_redo": nb.can_redo() }))
        }),
        "nb.hide" => with_nb(a, |nb| {
            nb.hidden = match opt::<String>(a, "page")? {
                Some(p) => Some((p, arg::<Vec<String>>(a, "ids")?.into_iter().collect())),
                None => None,
            };
            Ok(json!(true))
        }),
        "nb.objects" => with_nb(a, |nb| {
            let page: String = arg(a, "page")?;
            let ids: Option<Vec<String>> = opt(a, "ids")?;
            let c = nb.content(&page)?;
            let objs: Vec<&Object> = c.objects.iter().filter(|o| ids.as_ref().is_none_or(|ids| ids.iter().any(|i| i == o.id()))).collect();
            Ok(serde_json::to_value(objs)?)
        }),
        "nb.add_stroke" => with_nb(a, |nb| {
            let stroke = stroke_arg(a.get("stroke").unwrap_or(&Value::Null))?;
            let (ch, obj) = edit::add_stroke(nb, &arg::<String>(a, "page")?, stroke, opt(a, "recognize")?.unwrap_or(false))?;
            Ok(json!({ "changes": changes(nb, ch), "object": obj }))
        }),
        "nb.add_objects" => with_nb(a, |nb| {
            let ch = edit::add_objects(nb, &arg::<String>(a, "page")?, arg(a, "objects")?)?;
            Ok(changes(nb, ch))
        }),
        "nb.replace_objects" => with_nb(a, |nb| {
            let ch = edit::replace(nb, &arg::<String>(a, "page")?, arg(a, "objects")?)?;
            Ok(changes(nb, ch))
        }),
        "nb.erase" => with_nb(a, |nb| {
            let ch = edit::erase(nb, &arg::<String>(a, "page")?, &arg::<Vec<[f32; 2]>>(a, "path")?, arg(a, "radius")?, arg::<EraseMode>(a, "mode")?, opt(a, "highlighter_only")?.unwrap_or(false))?;
            Ok(changes(nb, ch))
        }),
        "nb.lasso" => with_nb(a, |nb| {
            let page: String = arg(a, "page")?;
            let ids = edit::lasso(nb, &page, &arg::<Vec<[f32; 2]>>(a, "polygon")?)?;
            let b = edit::bounds_of(nb, &page, &ids)?;
            Ok(json!({ "ids": ids, "bounds": b }))
        }),
        "nb.bounds" => with_nb(a, |nb| Ok(serde_json::to_value(edit::bounds_of(nb, &arg::<String>(a, "page")?, &arg::<Vec<String>>(a, "ids")?)?)?)),
        "nb.hit" => with_nb(a, |nb| Ok(serde_json::to_value(edit::hit(nb, &arg::<String>(a, "page")?, arg(a, "x")?, arg(a, "y")?, opt(a, "radius")?.unwrap_or(6.0))?)?)),
        "nb.transform" => with_nb(a, |nb| {
            let ch = edit::transform(nb, &arg::<String>(a, "page")?, &arg::<Vec<String>>(a, "ids")?, &Affine(arg(a, "matrix")?))?;
            Ok(changes(nb, ch))
        }),
        "nb.recolor" => with_nb(a, |nb| {
            let ch = edit::recolor(nb, &arg::<String>(a, "page")?, &arg::<Vec<String>>(a, "ids")?, arg(a, "color")?)?;
            Ok(changes(nb, ch))
        }),
        "nb.delete_objects" => with_nb(a, |nb| {
            let ch = edit::delete(nb, &arg::<String>(a, "page")?, &arg::<Vec<String>>(a, "ids")?)?;
            Ok(changes(nb, ch))
        }),
        "nb.reorder" => with_nb(a, |nb| {
            let ch = edit::reorder(nb, &arg::<String>(a, "page")?, &arg::<Vec<String>>(a, "ids")?, arg(a, "front")?)?;
            Ok(changes(nb, ch))
        }),
        "nb.duplicate_objects" => with_nb(a, |nb| {
            let (ch, ids) = edit::duplicate(nb, &arg::<String>(a, "page")?, &arg::<Vec<String>>(a, "ids")?, opt(a, "dx")?.unwrap_or(12.0), opt(a, "dy")?.unwrap_or(12.0))?;
            Ok(json!({ "changes": changes(nb, ch), "ids": ids }))
        }),
        "nb.copy" => with_nb(a, |nb| Ok(json!(edit::copy(nb, &arg::<String>(a, "page")?, &arg::<Vec<String>>(a, "ids")?)?))),
        "nb.paste" => with_nb(a, |nb| {
            let at: Option<[f32; 2]> = opt(a, "at")?;
            let page: String = arg(a, "page")?;
            let (ch, ids) = edit::paste(nb, &page, at.map(|p| (p[0], p[1])))?;
            let b = edit::bounds_of(nb, &page, &ids)?;
            Ok(json!({ "changes": changes(nb, ch), "ids": ids, "bounds": b }))
        }),
        "clipboard.has" => Ok(json!(edit::has_clip())),
        "nb.text_span" => with_nb(a, |nb| {
            let (f, t): ([f32; 2], [f32; 2]) = (arg(a, "from")?, arg(a, "to")?);
            Ok(serde_json::to_value(edit::text_span(nb, &arg::<String>(a, "page")?, (f[0], f[1]), (t[0], t[1]))?)?)
        }),
        "nb.text_markup" => with_nb(a, |nb| {
            let (f, t): ([f32; 2], [f32; 2]) = (arg(a, "from")?, arg(a, "to")?);
            match edit::text_markup(nb, &arg::<String>(a, "page")?, (f[0], f[1]), (t[0], t[1]), arg(a, "kind")?, arg(a, "color")?)? {
                Some((ch, obj)) => Ok(json!({ "changes": changes(nb, ch), "object": obj })),
                None => Ok(Value::Null),
            }
        }),
        "nb.insert_image" => with_nb(a, |nb| {
            let (ch, obj) = edit::insert_image(nb, &arg::<String>(a, "page")?, Path::new(&arg::<String>(a, "path")?), arg(a, "x")?, arg(a, "y")?, opt(a, "max_width")?.unwrap_or(240.0))?;
            Ok(json!({ "changes": changes(nb, ch), "object": obj }))
        }),
        "nb.place_signature" => {
            let sig_id: String = arg(a, "sig")?;
            let sig = lib()?.signatures().into_iter().find(|s| s.id == sig_id).ok_or_else(|| CoreError::not_found("signature"))?;
            with_nb(a, |nb| {
                let (ch, ids) = edit::place_signature(nb, &arg::<String>(a, "page")?, &sig, arg(a, "x")?, arg(a, "y")?, opt(a, "width")?.unwrap_or(160.0))?;
                Ok(json!({ "changes": changes(nb, ch), "ids": ids }))
            })
        }
        "nb.search" => with_nb(a, |nb| {
            let q: String = arg(a, "query")?;
            let mut out = vec![];
            for p in nb.manifest.pages.clone() {
                if let PageKind::Pdf { source, index, .. } = &p.kind {
                    let path = nb.source_path(source).to_string_lossy().to_string();
                    for span in crate::pdf::search_page(&path, *index as i32, &q).unwrap_or_default() {
                        out.push(json!({ "page": p.id, "rects": span.rects, "text": span.text }));
                    }
                }
                let c = nb.content(&p.id)?;
                let ql = q.to_lowercase();
                for o in &c.objects {
                    let (text, b) = match o {
                        Object::Text(t) => (&t.text, crate::scene::object_bounds(o)),
                        Object::Note(n) => (&n.text, crate::scene::object_bounds(o)),
                        _ => continue,
                    };
                    if !ql.is_empty() && text.to_lowercase().contains(&ql) {
                        out.push(json!({ "page": p.id, "rects": [[b.l, b.t, b.r, b.b]], "text": text }));
                    }
                }
                if out.len() > 2000 {
                    break;
                }
            }
            Ok(json!(out))
        }),
        "nb.outline" => with_nb(a, |nb| {
            let mut out = vec![];
            for s in &nb.manifest.sources {
                let path = nb.source_path(&s.hash).to_string_lossy().to_string();
                let items = crate::pdf::outline(&path).unwrap_or_default();
                out.push(json!({ "source": s.hash, "items": items }));
            }
            Ok(json!(out))
        }),
        "nb.insert_blank" => with_nb(a, |nb| {
            let at: usize = arg(a, "at")?;
            let count: usize = opt(a, "count")?.unwrap_or(1);
            let template: Option<Template> = opt(a, "template")?;
            // default to the size and template of the neighbouring page
            let near = nb.manifest.pages.get(at.saturating_sub(1)).or(nb.manifest.pages.first()).cloned();
            let (w, h, t) = match (opt::<f32>(a, "width")?, opt::<f32>(a, "height")?, &near) {
                (Some(w), Some(h), _) => (w, h, template.clone().unwrap_or_default()),
                (_, _, Some(p)) => {
                    let (w, h) = p.base_size();
                    let t = match &p.kind {
                        PageKind::Blank { template: t, .. } => t.clone(),
                        _ => Template::default(),
                    };
                    (w, h, template.clone().unwrap_or(t))
                }
                _ => (595.0, 842.0, template.clone().unwrap_or_default()),
            };
            let pages: Vec<PageRef> = (0..count).map(|_| PageRef { id: new_id(), kind: PageKind::Blank { width: w, height: h, template: t.clone() }, rotation: 0, rev: 0 }).collect();
            let ids: Vec<String> = pages.iter().map(|p| p.id.clone()).collect();
            let ch = nb.edit(vec![Op::InsertPages { at, contents: vec![None; pages.len()], pages }])?;
            Ok(json!({ "changes": changes(nb, ch), "ids": ids }))
        }),
        "nb.duplicate_pages" => with_nb(a, |nb| {
            let ids: Vec<String> = arg(a, "pages")?;
            let mut ops = vec![];
            let mut new_ids = vec![];
            for id in &ids {
                let Some(i) = nb.page_index(id) else { continue };
                let mut p = nb.manifest.pages[i].clone();
                let mut c = (*nb.content(id)?).clone();
                for o in &mut c.objects {
                    o.set_id(new_id());
                }
                p.id = new_id();
                p.rev = 0;
                new_ids.push(p.id.clone());
                ops.push(Op::InsertPages { at: i + 1 + ops.len(), pages: vec![p], contents: vec![Some(c)] });
            }
            let ch = nb.edit(ops)?;
            Ok(json!({ "changes": changes(nb, ch), "ids": new_ids }))
        }),
        "nb.add_pdf" => {
            let job_id: Option<String> = opt(a, "job")?;
            let job = JobHandle::new(job_id.as_deref());
            let path: String = arg(a, "path")?;
            let res = with_nb(a, |nb| {
                let (source, info) = lib()?.ingest_pdf(&nb.dir, Path::new(&path), opt::<String>(a, "password")?.as_deref(), &job)?;
                let at: usize = opt(a, "at")?.unwrap_or(nb.manifest.pages.len());
                let pages: Vec<PageRef> = info
                    .sizes
                    .iter()
                    .enumerate()
                    .map(|(i, s)| PageRef { id: new_id(), kind: PageKind::Pdf { source: source.hash.clone(), index: i as u32, width: s[0], height: s[1] }, rotation: 0, rev: 0 })
                    .collect();
                let ch = nb.edit(vec![Op::AddSource { source }, Op::InsertPages { at, contents: vec![None; pages.len()], pages }])?;
                Ok(changes(nb, ch))
            });
            if let Some(j) = job_id {
                library::job_finish(&j);
            }
            res
        }
        "nb.copy_pages_to" => {
            // copy pages (content, sources, assets) into another notebook; the caller deletes them
            // from the source afterwards for a move
            let id: String = arg(a, "id")?;
            let target: String = arg(a, "target")?;
            let page_ids: Vec<String> = arg(a, "pages")?;
            if id == target {
                return Err(CoreError::invalid("source and target are the same notebook"));
            }
            let snap = snapshot(&id, Some(&page_ids))?;
            let l = lib()?;
            l.open(&target)?;
            let res = l.with(&target, |dst| {
                let mut ops = vec![];
                let mut new_pages = vec![];
                let mut contents = vec![];
                for (p, c) in &snap.pages {
                    if let PageKind::Pdf { source, .. } = &p.kind {
                        let to = dst.source_path(source);
                        if !to.exists() {
                            std::fs::create_dir_all(to.parent().unwrap())?;
                            std::fs::copy(crate::notebook::source_path(&snap.dir, source), &to)?;
                        }
                        if let Some(s) = snap.sources.iter().find(|s| &s.hash == source) {
                            ops.push(Op::AddSource { source: s.clone() });
                        }
                    }
                    for o in &c.objects {
                        if let Object::Image(i) = o {
                            let to = dst.assets_dir().join(&i.asset);
                            if !to.exists() {
                                std::fs::create_dir_all(dst.assets_dir())?;
                                std::fs::copy(crate::notebook::assets_dir(&snap.dir).join(&i.asset), &to)?;
                            }
                        }
                    }
                    let mut np = p.clone();
                    np.id = new_id();
                    new_pages.push(np);
                    contents.push(Some((**c).clone()));
                }
                let at = opt(a, "at")?.unwrap_or(dst.manifest.pages.len());
                ops.push(Op::InsertPages { at, pages: new_pages, contents });
                dst.edit(ops)?;
                dst.flush()
            });
            l.close(&target)?;
            res.map(|_| json!(true))
        }
        "nb.export_pdf" => {
            let id: String = arg(a, "id")?;
            let opts: ExportOptions = opt(a, "options")?.unwrap_or_default();
            let job_id: Option<String> = opt(a, "job")?;
            let job = JobHandle::new(job_id.as_deref());
            let snap = snapshot(&id, None)?;
            let res = export::export_pdf(&snap, Path::new(&arg::<String>(a, "path")?), &opts, &job);
            if let Some(j) = job_id {
                library::job_finish(&j);
            }
            Ok(serde_json::to_value(res?)?)
        }
        "nb.export_images" => {
            let id: String = arg(a, "id")?;
            let job_id: Option<String> = opt(a, "job")?;
            let job = JobHandle::new(job_id.as_deref());
            let snap = snapshot(&id, None)?;
            let dir = PathBuf::from(arg::<String>(a, "dir")?);
            let res = export::export_images(
                &snap,
                &dir,
                &opt::<String>(a, "name")?.unwrap_or_else(|| "page".into()),
                &opt::<Vec<usize>>(a, "pages")?.unwrap_or_default(),
                opt(a, "dpi")?.unwrap_or(220.0),
                opt::<String>(a, "format")?.as_deref() == Some("jpeg"),
                &job,
            );
            if let Some(j) = job_id {
                library::job_finish(&j);
            }
            Ok(json!(res?))
        }
        "geometry.recognize" => {
            let s: Stroke = arg(a, "stroke")?;
            Ok(serde_json::to_value(crate::geometry::recognize_shape(&s))?)
        }
        _ => Err(CoreError::invalid(format!("unknown method `{method}`"))),
    }
}

// ---------------------------------------------------------------- binary helpers used by ffi

pub struct TileInput {
    pub page: PageRef,
    pub content: Arc<PageContent>,
    pub pdf_path: Option<String>,
    pub assets: PathBuf,
}

/// With `selection_only`, the content is just the objects set by `nb.hide`; otherwise those are left out.
pub fn tile_input(notebook: &str, page: &str, selection_only: bool) -> Result<TileInput> {
    lib()?.with(notebook, |nb| {
        let pref = nb.page_ref(page).cloned().ok_or_else(|| CoreError::not_found("page"))?;
        let mut content = nb.content(page)?;
        let hidden = nb.hidden.as_ref().filter(|(hp, _)| hp == page).map(|(_, ids)| ids);
        if selection_only || hidden.is_some() {
            let mut c = (*content).clone();
            c.objects.retain(|o| hidden.is_some_and(|ids| ids.contains(o.id())) == selection_only);
            content = Arc::new(c);
        }
        let pdf_path = match &pref.kind {
            PageKind::Pdf { source, .. } => Some(nb.source_path(source).to_string_lossy().to_string()),
            _ => None,
        };
        Ok(TileInput { page: pref, content, pdf_path, assets: nb.assets_dir() })
    })
}

pub fn render_tile(notebook: &str, page: &str, scale: f32, x: f32, y: f32, w: u32, h: u32, flags: u32, out: &mut [u8]) -> Result<()> {
    let selection = flags & 4 != 0;
    let t = tile_input(notebook, page, selection)?;
    let input = crate::raster::PageInput { page: &t.page, content: &t.content, pdf_path: t.pdf_path.as_deref(), assets_dir: &t.assets };
    let spec = crate::raster::TileSpec { scale, x, y, w, h, dark: flags & 1 != 0, highlights_on_top: flags & 2 != 0, objects_only: selection };
    crate::raster::render_tile(&input, &spec, out)
}

/// PNG thumbnail of a page, `width` pixels wide, cached on disk by page revision.
pub fn thumbnail(notebook: &str, page: Option<&str>, width: u32) -> Result<Vec<u8>> {
    let l = lib()?;
    l.open(notebook)?;
    let res = (|| {
        let (pid, rev, dir) = l.with(notebook, |nb| {
            let pref = match page {
                Some(p) => nb.page_ref(p).cloned(),
                None => nb.manifest.pages.first().cloned(),
            }
            .ok_or_else(|| CoreError::not_found("page"))?;
            Ok((pref.id.clone(), pref.rev, nb.dir.clone()))
        })?;
        let width = width.clamp(16, 2048);
        let cache = crate::notebook::cache_dir(&dir).join("thumbs").join(format!("{pid}-{rev}-{width}.png"));
        if let Ok(data) = std::fs::read(&cache) {
            return Ok(data);
        }
        let t = tile_input(notebook, &pid, false)?;
        let (dw, dh) = t.page.display_size();
        let scale = width as f32 / dw.max(1.0);
        let h = ((dh * scale).round() as u32).clamp(1, 4096);
        let mut buf = vec![0u8; (width * h * 4) as usize];
        let input = crate::raster::PageInput { page: &t.page, content: &t.content, pdf_path: t.pdf_path.as_deref(), assets_dir: &t.assets };
        let spec = crate::raster::TileSpec { scale, x: 0.0, y: 0.0, w: width, h, dark: false, highlights_on_top: false, objects_only: false };
        crate::raster::render_tile(&input, &spec, &mut buf)?;
        let png = crate::raster::encode_png(&buf, width, h)?;
        // drop stale revisions of this page
        if let Ok(rd) = std::fs::read_dir(cache.parent().unwrap()) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with(&format!("{pid}-")) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let _ = crate::storage::atomic_write(&cache, &png);
        Ok(png)
    })();
    // balances the open above; flushes and releases the notebook if nobody else holds it
    l.close(notebook)?;
    res
}
