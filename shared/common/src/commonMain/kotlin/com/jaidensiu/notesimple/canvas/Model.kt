package com.jaidensiu.notesimple.canvas

import com.jaidensiu.notesimple.core.PlatformImage
import com.jaidensiu.notesimple.core.Tool
import kotlinx.serialization.Serializable

enum class PointerKind { Finger, Stylus, StylusEraser, Mouse }
enum class PointerAction { Down, Move, Up, Cancel }

enum class ToolKind { Pen, Highlighter, Eraser, Lasso }

@Serializable
data class PenStyle(val tool: Tool, val color: Long, val width: Float)

/** Saved in the library settings, so every field needs a default (older saves lack newer fields). */
@Serializable
data class ToolState(
    val kind: ToolKind = ToolKind.Pen,
    val pen: PenStyle = PenStyle(Tool.Ballpoint, 0xFF1F2937, 1.8f),
    val highlighter: PenStyle = PenStyle(Tool.Highlighter, 0xFFFFE066, 14f),
    val pixelEraser: Boolean = false,
    /** Eraser radius in points. */
    val eraserSize: Float = 10f,
    /** When false (the default) only a stylus draws; fingers pan and zoom, so a resting hand can't leave marks. */
    val fingerDraws: Boolean = false,
    /** Outline a lasso selection with the box around the ink instead of the drawn loop. */
    val lassoBox: Boolean = false,
    /** Whether the active tool's options pill is shown. */
    val optionsOpen: Boolean = true,
)

/** Selection made with the lasso, in view pixels for UI placement. */
data class SelectionInfo(
    val page: String,
    val ids: List<String>,
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
)

/** Everything a native view needs to draw one frame, in view pixels unless noted. */
class Frame(val background: Long) {
    val pages = ArrayList<PageDraw>()

    /** Committed strokes waiting for their tiles. */
    val inks = ArrayList<InkDraw>()

    /** The stroke being drawn (natives with a low-latency overlay draw it there instead). */
    var wet: InkDraw? = null

    /** The selection being dragged, as an image (drawn above pages, below ink). */
    var floating: TileDraw? = null

    /** Lasso polyline in view px: x, y, ... */
    var lasso: FloatArray? = null

    /** Dashed selection loop polyline in view px: x, y, ... */
    var selection: FloatArray? = null

    /** Eraser cursor x, y, radius. */
    var cursor: FloatArray? = null
}

class PageDraw(val id: String, val left: Float, val top: Float, val right: Float, val bottom: Float, val paper: Long) {
    val tiles = ArrayList<TileDraw>()
}

class TileDraw(
    val key: String,
    val image: PlatformImage,
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
)

/**
 * A stroke as filled outline polygons in page display points. Each part is `[count, len, x, y, ...]`; fill all
 * parts as ONE path with the non-zero rule (parts overlap and share edges). Parts are immutable, so natives may
 * cache per-part paths by identity. Map to view px with: viewX = originX + x * scale.
 */
class InkDraw(
    val parts: List<FloatArray>,
    val color: Long,
    val multiply: Boolean,
    val originX: Float,
    val originY: Float,
    val scale: Float,
)
