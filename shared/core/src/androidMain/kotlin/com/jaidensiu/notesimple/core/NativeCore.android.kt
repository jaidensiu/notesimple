package com.jaidensiu.notesimple.core

import android.graphics.Bitmap
import java.nio.ByteBuffer
import java.nio.ByteOrder

actual class PlatformImage(val bitmap: Bitmap) {
    actual val width: Int get() = bitmap.width
    actual val height: Int get() = bitmap.height

    // Bitmap.recycle() would crash a RenderThread display list still drawing it; GC frees the pixels.
    actual fun recycle() {}
}

actual object NativeCore {
    init {
        // PDFium is dlopen'ed by the core at `init`; loading it here first makes that lookup by soname succeed.
        runCatching { System.loadLibrary("pdfium") }
        System.loadLibrary("notesimple_core")
    }

    @JvmStatic
    private external fun call0(method: String, args: String): String

    @JvmStatic
    private external fun renderTile0(
        notebook: String,
        page: String,
        scale: Float,
        x: Float,
        y: Float,
        w: Int,
        h: Int,
        flags: Int,
        out: ByteBuffer,
    ): Int

    @JvmStatic
    private external fun strokeOutline0(params: FloatArray, points: FloatArray, n: Int): FloatArray

    @JvmStatic
    private external fun inkBegin0(params: FloatArray): Long

    @JvmStatic
    private external fun inkUpdate0(
        handle: Long,
        points: FloatArray,
        n: Int,
        predicted: FloatArray,
        m: Int,
    ): FloatArray

    @JvmStatic
    private external fun inkFree0(handle: Long)

    @JvmStatic
    private external fun thumbnail0(notebook: String, page: String, width: Int): ByteArray?

    actual fun call(method: String, args: String): String = call0(method, args)

    // One reusable direct buffer per rendering thread; tiles are at most 512x512.
    private val buffers = ThreadLocal<ByteBuffer>()

    actual fun renderTile(
        notebook: String,
        page: String,
        scale: Float,
        x: Float,
        y: Float,
        w: Int,
        h: Int,
        flags: Int,
    ): PlatformImage? {
        val need = w * h * 4
        var buf = buffers.get()
        if (buf == null || buf.capacity() < need) {
            buf = ByteBuffer.allocateDirect(need).order(ByteOrder.nativeOrder())
            buffers.set(buf)
        }
        buf.clear()
        if (renderTile0(notebook, page, scale, x, y, w, h, flags, buf) != 0) return null
        buf.limit(need)
        // ARGB_8888 is premultiplied RGBA in memory, which is exactly what the core writes.
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        bmp.copyPixelsFromBuffer(buf)
        bmp.prepareToDraw()
        return PlatformImage(bmp)
    }

    actual fun strokeOutline(params: FloatArray, points: FloatArray, count: Int): FloatArray =
        strokeOutline0(params, points, count)

    actual fun inkBegin(params: FloatArray): Long = inkBegin0(params)
    actual fun inkUpdate(
        handle: Long,
        points: FloatArray,
        count: Int,
        predicted: FloatArray,
        predictedCount: Int,
    ): FloatArray = inkUpdate0(handle, points, count, predicted, predictedCount)

    actual fun inkFree(handle: Long) = inkFree0(handle)

    actual fun thumbnail(notebook: String, page: String, width: Int): ByteArray? = thumbnail0(notebook, page, width)
}
