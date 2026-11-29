// C ABI of the Supernotes Rust core (core/src/ffi.rs). Used by Kotlin/Native cinterop on iOS.
#ifndef SUPERNOTES_CORE_H
#define SUPERNOTES_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// JSON control plane: returns {"ok": ...} or {"err": {"code", "message"}}. Free with sn_free_string.
char *sn_call(const char *method, const char *args_json);
void sn_free_string(char *s);

// Render a tile into out (w*h*4 bytes, premultiplied RGBA). flags: 1 = dark PDF, 2 = highlights above ink,
// 4 = only the objects set with nb.hide, on transparent (selection drag preview).
// Returns 0 on success.
int32_t sn_render_tile(const char *notebook, const char *page, float scale, float x, float y,
                       uint32_t w, uint32_t h, uint32_t flags, uint8_t *out);

// Stroke outline: params [tool, width, pressure, smoothing]; points x,y,p,t repeated n_points times.
// Returns [count, len, x, y, ...]; free with sn_free_floats.
float *sn_stroke_outline(const float *params, size_t n_params, const float *points, size_t n_points, size_t *out_len);
void sn_free_floats(float *p, size_t len);

// Live stroke outliner (wet ink). Begin with the same params as sn_stroke_outline; each update adds points
// (x,y,p,t repeated) and returns [frozen polygons][tail polygons] in the sn_stroke_outline encoding.
// Frozen polygons never change: draw them from cache and replace only the tail. Free results with sn_free_floats.
typedef struct OutlineBuilder OutlineBuilder;
OutlineBuilder *sn_ink_begin(const float *params, size_t n_params);
float *sn_ink_update(OutlineBuilder *b, const float *points, size_t n_points, const float *predicted, size_t n_predicted, size_t *out_len);
void sn_ink_free(OutlineBuilder *b);

// PNG thumbnail of a page (page may be "" for the cover). Free with sn_free_bytes.
uint8_t *sn_thumbnail(const char *notebook, const char *page, uint32_t width, size_t *out_len);
void sn_free_bytes(uint8_t *p, size_t len);

#ifdef __cplusplus
}
#endif

#endif
