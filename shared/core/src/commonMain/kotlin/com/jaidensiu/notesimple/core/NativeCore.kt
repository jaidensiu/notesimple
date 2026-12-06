package com.jaidensiu.notesimple.core

/** A decoded raster ready to draw (Android Bitmap / iOS CGImage). */
expect class PlatformImage {
    val width: Int
    val height: Int

    /** Frees native memory now instead of waiting for GC. Drawing a recycled image is a no-op. */
    fun recycle()
}

/** Raw bindings to the Rust core. Thread-safe; every call is blocking, so call off the main thread. */
expect object NativeCore {
    /** JSON control plane. Returns `{"ok": ...}` or `{"err": {"code", "message"}}`. */
    fun call(method: String, args: String): String

    /** Renders a tile of [page] at [scale] px/pt with its top-left at ([x], [y]) display pixels. Null on failure. */
    fun renderTile(
        notebook: String,
        page: String,
        scale: Float,
        x: Float,
        y: Float,
        w: Int,
        h: Int,
        flags: Int,
    ): PlatformImage?

    /** Outline polygons for wet ink: `[count, len, x, y, ...]`. [points] holds x, y, pressure, t per point. */
    fun strokeOutline(params: FloatArray, points: FloatArray, count: Int): FloatArray

    /** Starts a live stroke outliner (wet ink); params [tool, width, pressure, smoothing]. 0 on failure. */
    fun inkBegin(params: FloatArray): Long

    /**
     * Adds [count] points (x, y, pressure, t) and returns `[frozen polygons][tail polygons]`.
     * Each polygon list has the format `[count, len, x, y, ...]`.
     * Frozen polygons never change; the tail replaces the previous tail. [predicted] is drawn but not kept.
     */
    fun inkUpdate(handle: Long, points: FloatArray, count: Int, predicted: FloatArray, predictedCount: Int): FloatArray

    fun inkFree(handle: Long)

    /** PNG bytes of a page thumbnail ([page] empty = cover). Null on failure. */
    fun thumbnail(notebook: String, page: String, width: Int): ByteArray?
}
