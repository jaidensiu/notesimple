package com.jaidensiu.notesimple.core

import kotlinx.cinterop.addressOf
import kotlinx.cinterop.alloc
import kotlinx.cinterop.convert
import kotlinx.cinterop.get
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.readBytes
import kotlinx.cinterop.toCPointer
import kotlinx.cinterop.toKString
import kotlinx.cinterop.toLong
import kotlinx.cinterop.usePinned
import kotlinx.cinterop.value
import notesimple.core.sn_call
import notesimple.core.sn_free_bytes
import notesimple.core.sn_free_floats
import notesimple.core.sn_free_string
import notesimple.core.sn_ink_begin
import notesimple.core.sn_ink_free
import notesimple.core.sn_ink_update
import notesimple.core.sn_render_tile
import notesimple.core.sn_stroke_outline
import notesimple.core.sn_thumbnail
import platform.CoreFoundation.CFDataCreateMutable
import platform.CoreFoundation.CFDataGetMutableBytePtr
import platform.CoreFoundation.CFDataSetLength
import platform.CoreFoundation.CFRelease
import platform.CoreGraphics.CGColorRenderingIntent
import platform.CoreGraphics.CGColorSpaceCreateDeviceRGB
import platform.CoreGraphics.CGColorSpaceRelease
import platform.CoreGraphics.CGDataProviderCreateWithCFData
import platform.CoreGraphics.CGDataProviderRelease
import platform.CoreGraphics.CGImageAlphaInfo
import platform.CoreGraphics.CGImageCreate
import platform.CoreGraphics.CGImageGetHeight
import platform.CoreGraphics.CGImageGetWidth
import platform.CoreGraphics.CGImageRef
import platform.CoreGraphics.CGImageRelease
import platform.CoreGraphics.kCGBitmapByteOrderDefault
import platform.posix.size_tVar

actual class PlatformImage(image: CGImageRef) {
    var image: CGImageRef? = image
        private set
    actual val width: Int = CGImageGetWidth(image).toInt()
    actual val height: Int = CGImageGetHeight(image).toInt()
    actual fun recycle() {
        image?.let { CGImageRelease(it) }
        image = null
    }
}

actual object NativeCore {
    actual fun call(method: String, args: String): String {
        val p = sn_call(method, args) ?: return """{"err":{"code":"panic","message":"null result"}}"""
        try {
            return p.toKString()
        } finally {
            sn_free_string(p)
        }
    }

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
        val size = w * h * 4
        val data = CFDataCreateMutable(null, size.convert()) ?: return null
        CFDataSetLength(data, size.convert())
        try {
            val ptr = CFDataGetMutableBytePtr(data) ?: return null
            if (sn_render_tile(notebook, page, scale, x, y, w.toUInt(), h.toUInt(), flags.toUInt(), ptr) !=
                0
            ) {
                return null
            }
            val provider = CGDataProviderCreateWithCFData(data) ?: return null
            val space = CGColorSpaceCreateDeviceRGB()
            val img = CGImageCreate(
                w.convert(), h.convert(), 8u, 32u, (w * 4).convert(), space,
                CGImageAlphaInfo.kCGImageAlphaPremultipliedLast.value or kCGBitmapByteOrderDefault,
                provider, null, false, CGColorRenderingIntent.kCGRenderingIntentDefault,
            )
            CGColorSpaceRelease(space)
            CGDataProviderRelease(provider)
            return img?.let { PlatformImage(it) }
        } finally {
            CFRelease(data)
        }
    }

    actual fun strokeOutline(params: FloatArray, points: FloatArray, count: Int): FloatArray = memScoped {
        val n = count.coerceAtMost(points.size / 4)
        val len = alloc<size_tVar>()
        val res = params.usePinned { pp ->
            points.usePinned { pt ->
                sn_stroke_outline(
                    pp.addressOf(0),
                    params.size.convert(),
                    if (points.isEmpty()) null else pt.addressOf(0),
                    n.convert(),
                    len.ptr,
                )
            }
        } ?: return@memScoped floatArrayOf(0f)
        val l = len.value.toInt()
        val out = FloatArray(l) { res[it] }
        sn_free_floats(res, len.value)
        out
    }

    actual fun inkBegin(params: FloatArray): Long = params.usePinned {
        sn_ink_begin(it.addressOf(0), params.size.convert())
    }.toLong()

    actual fun inkUpdate(
        handle: Long,
        points: FloatArray,
        count: Int,
        predicted: FloatArray,
        predictedCount: Int,
    ): FloatArray = memScoped {
        val b = handle.toCPointer<cnames.structs.OutlineBuilder>() ?: return@memScoped floatArrayOf(0f, 0f)
        val n = count.coerceIn(0, points.size / 4)
        val m = predictedCount.coerceIn(0, predicted.size / 4)
        val len = alloc<size_tVar>()
        val res = points.usePinned { pp ->
            predicted.usePinned { pr ->
                sn_ink_update(
                    b,
                    if (n >
                        0
                    ) {
                        pp.addressOf(0)
                    } else {
                        null
                    },
                    n.convert(),
                    if (m >
                        0
                    ) {
                        pr.addressOf(0)
                    } else {
                        null
                    },
                    m.convert(),
                    len.ptr,
                )
            }
        } ?: return@memScoped floatArrayOf(0f, 0f)
        val out = FloatArray(len.value.toInt()) { res[it] }
        sn_free_floats(res, len.value)
        out
    }

    actual fun inkFree(handle: Long) {
        handle.toCPointer<cnames.structs.OutlineBuilder>()?.let { sn_ink_free(it) }
    }

    actual fun thumbnail(notebook: String, page: String, width: Int): ByteArray? = memScoped {
        val len = alloc<size_tVar>()
        val res = sn_thumbnail(notebook, page, width.toUInt(), len.ptr) ?: return@memScoped null
        val l = len.value.toInt()
        val out = res.readBytes(l)
        sn_free_bytes(res, len.value)
        out
    }
}
