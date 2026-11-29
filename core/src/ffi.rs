//! C ABI (iOS, via include/supernotes_core.h) and JNI (Android) entry points.
//! Every entry point catches panics so a core bug can never unwind into platform code.

use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;

use crate::api;
use crate::geometry::{self, StrokeStyle};
use crate::model::{Pt, Tool};

fn tool_from(code: f32) -> Tool {
    match code as i32 {
        1 => Tool::Fountain,
        2 => Tool::Marker,
        3 => Tool::Pencil,
        4 => Tool::Highlighter,
        _ => Tool::Ballpoint,
    }
}

/// params: [tool, width, pressure(0/1), smoothing]; points: x, y, p, t repeated.
pub fn outline_flat(params: &[f32], points: &[f32]) -> Vec<f32> {
    if params.len() < 4 {
        return vec![0.0];
    }
    let style = StrokeStyle { tool: tool_from(params[0]), width: params[1], pressure: params[2] != 0.0, smoothing: params[3] };
    let pts: Vec<Pt> = points
        .chunks_exact(4)
        .filter(|c| c.iter().all(|v| v.is_finite()))
        .map(|c| Pt { x: c[0], y: c[1], p: c[2], t: c[3] })
        .collect();
    geometry::encode_polygons(&geometry::outline(&pts, &style))
}

unsafe fn cstr<'a>(p: *const c_char) -> &'a str {
    if p.is_null() { "" } else { unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("") }
}

fn to_c(s: String) -> *mut c_char { CString::new(s.replace('\0', "")).map(|c| c.into_raw()).unwrap_or(std::ptr::null_mut()) }

/// JSON call. Free the result with `sn_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_call(method: *const c_char, args: *const c_char) -> *mut c_char {
    let (m, a) = unsafe { (cstr(method), cstr(args)) };
    to_c(api::call(m, a))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_free_string(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Render a tile into `out` (w*h*4 bytes, premultiplied RGBA). Returns 0 on success.
/// flags: 1 = dark PDF, 2 = highlights above ink.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_render_tile(
    notebook: *const c_char,
    page: *const c_char,
    scale: f32,
    x: f32,
    y: f32,
    w: u32,
    h: u32,
    flags: u32,
    out: *mut u8,
) -> i32 {
    if out.is_null() || w == 0 || h == 0 || w > 8192 || h > 8192 {
        return 2;
    }
    let (nb, pg) = unsafe { (cstr(notebook), cstr(page)) };
    let buf = unsafe { std::slice::from_raw_parts_mut(out, (w * h * 4) as usize) };
    match catch_unwind(std::panic::AssertUnwindSafe(|| api::render_tile(nb, pg, scale, x, y, w, h, flags, buf))) {
        Ok(Ok(())) => 0,
        Ok(Err(_)) => 1,
        Err(_) => 3,
    }
}

/// Stroke outline polygons, encoded as [count, len, x, y, ..., len, x, y, ...].
/// Free with `sn_free_floats`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_stroke_outline(params: *const f32, n_params: usize, points: *const f32, n_points: usize, out_len: *mut usize) -> *mut f32 {
    if params.is_null() || out_len.is_null() || (points.is_null() && n_points > 0) {
        return std::ptr::null_mut();
    }
    let p = unsafe { std::slice::from_raw_parts(params, n_params) };
    let pts = if n_points == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(points, n_points * 4) } };
    let v = catch_unwind(|| outline_flat(p, pts)).unwrap_or_else(|_| vec![0.0]);
    let mut b = v.into_boxed_slice();
    unsafe { *out_len = b.len() };
    let ptr = b.as_mut_ptr();
    std::mem::forget(b);
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_free_floats(p: *mut f32, len: usize) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len)) });
    }
}

fn style_from(params: &[f32]) -> Option<StrokeStyle> {
    (params.len() >= 4).then(|| StrokeStyle { tool: tool_from(params[0]), width: params[1], pressure: params[2] != 0.0, smoothing: params[3] })
}

fn pts_from(flat: &[f32]) -> Vec<Pt> { flat.chunks_exact(4).map(|c| Pt { x: c[0], y: c[1], p: c[2], t: c[3] }).collect() }

/// One update of a live stroke: `[new frozen polygons][tail polygons]`, each in `encode_polygons` format.
pub fn ink_update(b: &mut geometry::OutlineBuilder, points: &[f32], predicted: &[f32]) -> Vec<f32> {
    b.push(&pts_from(points));
    let mut v = geometry::encode_polygons(&b.take_new());
    v.extend(geometry::encode_polygons(&b.tail(&pts_from(predicted))));
    v
}

/// Starts a live stroke (params as for `sn_stroke_outline`). Free with `sn_ink_free`. Null on bad params.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_ink_begin(params: *const f32, n_params: usize) -> *mut geometry::OutlineBuilder {
    if params.is_null() {
        return std::ptr::null_mut();
    }
    let p = unsafe { std::slice::from_raw_parts(params, n_params) };
    style_from(p).map(|s| Box::into_raw(Box::new(geometry::OutlineBuilder::new(s)))).unwrap_or(std::ptr::null_mut())
}

/// Adds points (x, y, p, t each) and returns `[frozen][tail]` polygons; free with `sn_free_floats`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_ink_update(b: *mut geometry::OutlineBuilder, points: *const f32, n_points: usize, predicted: *const f32, n_predicted: usize, out_len: *mut usize) -> *mut f32 {
    if b.is_null() || out_len.is_null() {
        return std::ptr::null_mut();
    }
    let pts = if points.is_null() || n_points == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(points, n_points * 4) } };
    let pre = if predicted.is_null() || n_predicted == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(predicted, n_predicted * 4) } };
    let builder = unsafe { &mut *b };
    let v = catch_unwind(std::panic::AssertUnwindSafe(|| ink_update(builder, pts, pre))).unwrap_or_else(|_| vec![0.0, 0.0]);
    let mut out = v.into_boxed_slice();
    unsafe { *out_len = out.len() };
    let ptr = out.as_mut_ptr();
    std::mem::forget(out);
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_ink_free(b: *mut geometry::OutlineBuilder) {
    if !b.is_null() {
        drop(unsafe { Box::from_raw(b) });
    }
}

/// PNG thumbnail. Returns a buffer to free with `sn_free_bytes`, or null on error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_thumbnail(notebook: *const c_char, page: *const c_char, width: u32, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    let (nb, pg) = unsafe { (cstr(notebook), cstr(page)) };
    let page = if pg.is_empty() { None } else { Some(pg) };
    match catch_unwind(|| api::thumbnail(nb, page, width)) {
        Ok(Ok(v)) => {
            let mut b = v.into_boxed_slice();
            unsafe { *out_len = b.len() };
            let ptr = b.as_mut_ptr();
            std::mem::forget(b);
            ptr
        }
        _ => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sn_free_bytes(p: *mut u8, len: usize) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len)) });
    }
}

// ---------------------------------------------------------------- Android JNI

#[cfg(target_os = "android")]
mod jni_bridge {
    use super::*;
    use jni::EnvUnowned;
    use jni::objects::{JByteBuffer, JClass, JFloatArray, JString};
    use jni::sys::{jbyteArray, jfloatArray, jint, jlong, jstring};

    // Kotlin: com.jaidensiu.supernotes.core.NativeCore (object with @JvmStatic externals)

    fn jstr(env: &mut jni::Env, s: &JString) -> String { s.try_to_string(env).unwrap_or_default() }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_jaidensiu_supernotes_core_NativeCore_call0(mut env: EnvUnowned, _c: JClass, method: JString, args: JString) -> jstring {
        env.with_env(|env| -> jni::errors::Result<jstring> {
            let (m, a) = (jstr(env, &method), jstr(env, &args));
            let out = api::call(&m, &a);
            Ok(env.new_string(out)?.into_raw())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_jaidensiu_supernotes_core_NativeCore_renderTile0(
        mut env: EnvUnowned,
        _c: JClass,
        notebook: JString,
        page: JString,
        scale: f32,
        x: f32,
        y: f32,
        w: jint,
        h: jint,
        flags: jint,
        out: JByteBuffer,
    ) -> jint {
        env.with_env(|env| -> jni::errors::Result<jint> {
            let (nb, pg) = (jstr(env, &notebook), jstr(env, &page));
            let ptr = env.get_direct_buffer_address(&out)?;
            let cap = env.get_direct_buffer_capacity(&out)?;
            if w <= 0 || h <= 0 || cap < (w * h * 4) as usize {
                return Ok(2);
            }
            let buf = unsafe { std::slice::from_raw_parts_mut(ptr, cap) };
            Ok(match catch_unwind(std::panic::AssertUnwindSafe(|| api::render_tile(&nb, &pg, scale, x, y, w as u32, h as u32, flags as u32, buf))) {
                Ok(Ok(())) => 0,
                Ok(Err(_)) => 1,
                Err(_) => 3,
            })
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_jaidensiu_supernotes_core_NativeCore_strokeOutline0(mut env: EnvUnowned, _c: JClass, params: JFloatArray, points: JFloatArray, n: jint) -> jfloatArray {
        env.with_env(|env| -> jni::errors::Result<jfloatArray> {
            let pl = params.len(env)?;
            let mut p = vec![0f32; pl];
            params.get_region(env, 0, &mut p)?;
            let count = (n.max(0) as usize * 4).min(points.len(env)?);
            let mut pts = vec![0f32; count];
            if count > 0 {
                points.get_region(env, 0, &mut pts)?;
            }
            let v = catch_unwind(|| outline_flat(&p, &pts)).unwrap_or_else(|_| vec![0.0]);
            let arr = env.new_float_array(v.len())?;
            arr.set_region(env, 0, &v)?;
            Ok(arr.into_raw())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_jaidensiu_supernotes_core_NativeCore_inkBegin0(mut env: EnvUnowned, _c: JClass, params: JFloatArray) -> jlong {
        env.with_env(|env| -> jni::errors::Result<jlong> {
            let mut p = vec![0f32; params.len(env)?];
            params.get_region(env, 0, &mut p)?;
            Ok(style_from(&p).map(|s| Box::into_raw(Box::new(geometry::OutlineBuilder::new(s))) as jlong).unwrap_or(0))
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_jaidensiu_supernotes_core_NativeCore_inkUpdate0(
        mut env: EnvUnowned,
        _c: JClass,
        handle: jlong,
        points: JFloatArray,
        n: jint,
        predicted: JFloatArray,
        m: jint,
    ) -> jfloatArray {
        env.with_env(|env| -> jni::errors::Result<jfloatArray> {
            let read = |env: &mut jni::Env, a: &JFloatArray, count: jint| -> jni::errors::Result<Vec<f32>> {
                if count <= 0 {
                    return Ok(vec![]);
                }
                let len = (count as usize * 4).min(a.len(env)?);
                let mut v = vec![0f32; len];
                a.get_region(env, 0, &mut v)?;
                Ok(v)
            };
            let (pts, pre) = (read(env, &points, n)?, read(env, &predicted, m)?);
            let v = if handle == 0 {
                vec![0.0, 0.0]
            } else {
                let b = unsafe { &mut *(handle as *mut geometry::OutlineBuilder) };
                catch_unwind(std::panic::AssertUnwindSafe(|| ink_update(b, &pts, &pre))).unwrap_or_else(|_| vec![0.0, 0.0])
            };
            let arr = env.new_float_array(v.len())?;
            arr.set_region(env, 0, &v)?;
            Ok(arr.into_raw())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_jaidensiu_supernotes_core_NativeCore_inkFree0(_env: EnvUnowned, _c: JClass, handle: jlong) {
        if handle != 0 {
            drop(unsafe { Box::from_raw(handle as *mut geometry::OutlineBuilder) });
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_jaidensiu_supernotes_core_NativeCore_thumbnail0(mut env: EnvUnowned, _c: JClass, notebook: JString, page: JString, width: jint) -> jbyteArray {
        env.with_env(|env| -> jni::errors::Result<jbyteArray> {
            let (nb, pg) = (jstr(env, &notebook), jstr(env, &page));
            let page = if pg.is_empty() { None } else { Some(pg.as_str()) };
            match catch_unwind(|| api::thumbnail(&nb, page, width.max(1) as u32)) {
                Ok(Ok(v)) => Ok(env.byte_array_from_slice(&v)?.into_raw()),
                _ => Ok(std::ptr::null_mut()),
            }
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_flat_encodes_and_rejects_bad_input() {
        let v = outline_flat(&[0.0, 2.0, 1.0, 0.0], &[0.0, 0.0, 0.5, 0.0, 10.0, 0.0, 0.5, 8.0]);
        assert_eq!(v[0], 1.0);
        assert!(v[1] > 10.0);
        assert_eq!(outline_flat(&[0.0], &[]), vec![0.0]);
        let nan = outline_flat(&[0.0, 2.0, 1.0, 0.0], &[f32::NAN, 0.0, 0.5, 0.0]);
        assert_eq!(nan, vec![0.0]);
    }
}
