package com.jaidensiu.notesimple.canvas

import com.jaidensiu.notesimple.core.NativeCore
import com.jaidensiu.notesimple.core.PageInfo
import com.jaidensiu.notesimple.core.PlatformImage
import com.jaidensiu.notesimple.core.Tool
import com.jaidensiu.notesimple.notebook.NotebookSession
import com.jaidensiu.notesimple.notebook.StrokeInput
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.ln
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/** Implemented by the native canvas view. */
interface CanvasHost {
    /** Redraw soon (next vsync). Not named `invalidate`: that would override View.invalidate() on Android. */
    fun requestRender()

    /** Call [CanvasEngine.animate] every frame until it returns false. */
    fun startAnimation()
}

/**
 * Platform-independent canvas: page layout, viewport, tile scheduling, gestures and tools.
 * Main-thread only; native views feed it pointer events and draw the [Frame]s it builds.
 */
class CanvasEngine(
    private val scope: CoroutineScope,
    private val session: NotebookSession,
    private val renderDispatcher: CoroutineDispatcher,
    cacheBudgetBytes: Long,
    private val onError: (String, Throwable) -> Unit,
) {
    var host: CanvasHost? = null
        set(v) {
            field = v
            v?.requestRender()
        }

    // ---------------------------------------------------------------- layout (document space, points)
    private class Slot(val info: PageInfo, val x: Float, val y: Float)

    private var slots: List<Slot> = emptyList()
    private var docW = 0f
    private var docH = 0f

    private fun layout(pages: List<PageInfo>) {
        val w = (pages.maxOfOrNull { it.width } ?: 595f) + 2 * GAP
        var y = GAP
        slots = pages.map { p -> Slot(p, (w - p.width) / 2, y).also { y += p.height + GAP } }
        docW = w
        docH = y
        cache.removePagesNotIn(pages.mapTo(HashSet()) { it.id })
    }

    // ---------------------------------------------------------------- viewport
    private var viewW = 0f
    private var viewH = 0f
    private var density = 1f

    /** View px per point. */
    var zoom = 1f
        private set
    private var ox = 0f // doc point at view left
    private var oy = 0f // doc point at view top
    private var initialPage = -1

    private val fitZoom get() = if (docW > 0) viewW / docW else 1f
    private val minZoom get() = fitZoom * 0.25f
    private val maxZoom get() = fitZoom * 10f

    private val _currentPage = MutableStateFlow(0)
    val currentPage: StateFlow<Int> = _currentPage.asStateFlow()
    private val _zoomPercent = MutableStateFlow(100)
    val zoomPercent: StateFlow<Int> = _zoomPercent.asStateFlow()
    private val _selection = MutableStateFlow<SelectionInfo?>(null)
    val selection: StateFlow<SelectionInfo?> = _selection.asStateFlow()

    var tools = ToolState()
        set(v) {
            if (v.kind != field.kind) clearSelection()
            field = v
            host?.requestRender()
        }

    /** Called when a stylus is seen for the first time, so the UI can reflect the switch to stylus-only. */
    var onStylusDetected: (() -> Unit)? = null
    private var stylusSeen = false

    fun setViewSize(w: Float, h: Float, density: Float) {
        if (w <= 0 || h <= 0) return
        val firstLayout = viewW == 0f
        // keep the same content at the top-left across rotations / split-view resizes
        val relZoom = if (firstLayout) 1f else zoom / fitZoom
        viewW = w
        viewH = h
        this.density = density
        zoom = (fitZoom * relZoom).coerceIn(minZoom, maxZoom)
        if (firstLayout && initialPage >= 0) scrollToPage(initialPage) else clamp()
        host?.requestRender()
    }

    /** View px hidden under floating bars: scrolling stops so the first and last pages can clear them. */
    private var insetTop = 0f
    private var insetBottom = 0f

    fun setInsets(top: Float, bottom: Float) {
        if (top == insetTop && bottom == insetBottom) return
        // keep what's on screen in place relative to the top bar
        if (zoom > 0f) oy -= (top - insetTop) / zoom
        insetTop = top
        insetBottom = bottom
        clamp()
        host?.requestRender()
    }

    /** ARGB behind the pages (follows the app theme). */
    var background: Long = BACKGROUND
        set(v) {
            if (v != field) {
                field = v
                host?.requestRender()
            }
        }

    fun restorePosition(page: Int, zoomRel: Float) {
        initialPage = page.coerceIn(0, max(0, slots.size - 1))
        if (zoomRel > 0f && viewW > 0f) zoom = (fitZoom * zoomRel).coerceIn(minZoom, maxZoom)
        if (viewW > 0f) scrollToPage(initialPage)
    }

    /** Zoom relative to fit-width (1 = fit width). */
    val relativeZoom get() = if (fitZoom > 0) zoom / fitZoom else 1f

    fun scrollToPage(index: Int) {
        val s = slots.getOrNull(index) ?: return
        oy = s.y - GAP / 2 - insetTop / zoom
        clamp()
        host?.requestRender()
    }

    fun resetZoom() {
        val cy = oy + viewH / 2 / zoom
        zoom = fitZoom
        oy = cy - viewH / 2 / zoom
        clamp()
        host?.requestRender()
    }

    private fun clamp() {
        if (viewW <= 0) return
        val vw = viewW / zoom
        val vh = viewH / zoom
        ox = if (docW <= vw) (docW - vw) / 2 else ox.coerceIn(0f, docW - vw)
        val padT = insetTop / zoom
        val padB = insetBottom / zoom
        oy = if (docH + padT + padB <= vh) -padT else oy.coerceIn(-padT, docH - vh + padB)
        val centerY = oy + vh / 2
        val idx = slots.indexOfLast { it.y <= centerY }.coerceAtLeast(0)
        if (idx != _currentPage.value) _currentPage.value = idx
        _zoomPercent.value = (zoom / fitZoom * 100).toInt()
        _selection.value?.let { sel -> _selection.value = selectionInView(sel.page, selBounds ?: return@let) }
    }

    private fun slotAt(vx: Float, vy: Float): Slot? {
        val dx = ox + vx / zoom
        val dy = oy + vy / zoom
        return slots.firstOrNull {
            dx >= it.x && dx <= it.x + it.info.width && dy >= it.y && dy <= it.y + it.info.height
        }
    }

    private fun slotById(id: String) = slots.firstOrNull { it.info.id == id }

    /** View px -> page display points. */
    private fun toPageX(s: Slot, vx: Float) = ox + vx / zoom - s.x
    private fun toPageY(s: Slot, vy: Float) = oy + vy / zoom - s.y
    private fun viewX(s: Slot, px: Float) = (s.x + px - ox) * zoom
    private fun viewY(s: Slot, py: Float) = (s.y + py - oy) * zoom

    // ---------------------------------------------------------------- tiles
    private val cache = TileCache(cacheBudgetBytes)
    private val jobs = HashMap<TileKey, Job>()
    private val failed = HashMap<TileKey, Long>()
    private val renderPermits = Semaphore(2)
    private val reportedFailures = HashSet<String>()

    private fun levelFor(z: Float) = ceil(2 * ln(z.toDouble()) / ln(2.0) - 1e-4).toInt().coerceIn(-8, 10)
    private fun scaleOf(level: Int) = 2.0.pow(level / 2.0).toFloat()

    /** Bumps when rendering changes without a core revision, such as when hiding a dragged selection. */
    private val epochs = HashMap<String, Long>()
    private fun effRev(s: Slot) = (s.info.rev shl 20) + (epochs[s.info.id] ?: 0L)
    private fun bumpEpoch(page: String) {
        epochs[page] = (epochs[page] ?: 0L) + 1
    }

    private fun requestTile(key: TileKey, slot: Slot, wanted: MutableSet<TileKey>) {
        wanted += key
        val rev = effRev(slot)
        val have = cache.get(key)
        if ((have != null && have.rev >= rev) || jobs.containsKey(key) || failed[key] == rev) return
        val s = scaleOf(key.level)
        val pw = ceil(slot.info.width * s).toInt()
        val ph = ceil(slot.info.height * s).toInt()
        val x = key.tx * TILE
        val y = key.ty * TILE
        val w = min(TILE, pw - x)
        val h = min(TILE, ph - y)
        if (w <= 0 || h <= 0) return
        val page = slot.info.id
        jobs[key] = scope.launch {
            try {
                renderPermits.withPermit {
                    val img = withContext(NonCancellable + renderDispatcher) {
                        NativeCore.renderTile(session.id, page, s, x.toFloat(), y.toFloat(), w, h, 0)
                    }
                    if (img == null) {
                        failed[key] = rev
                        if (reportedFailures.add(page)) {
                            val n = slots.indexOfFirst { it.info.id == page } + 1
                            onError("Couldn't render page $n", IllegalStateException("tile $key failed in the core"))
                        }
                    } else if (slotById(page) == null) {
                        img.recycle() // page was deleted while this tile rendered
                    } else {
                        cache.put(key, Tile(img, rev, w * h * 4), visible)
                        host?.requestRender()
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                onError("Couldn't render a page", e)
            } finally {
                jobs.remove(key)
            }
        }
    }

    private var visible: Set<TileKey> = emptySet()

    // ---------------------------------------------------------------- frame
    fun frame(): Frame {
        val f = Frame(background)
        if (viewW <= 0) return f
        val level = levelFor(zoom)
        val previewLevel = levelFor(fitZoom * 0.5f)
        val wanted = HashSet<TileKey>()
        val freshPages = HashSet<String>()
        for (s in slots) {
            val l = viewX(s, 0f)
            val t = viewY(s, 0f)
            val r = viewX(s, s.info.width)
            val b = viewY(s, s.info.height)
            val margin = viewH // prefetch about one screen above and below
            if (b < -margin || t > viewH + margin || r < 0 || l > viewW) continue
            val onScreen = b >= 0 && t <= viewH
            if (!onScreen) {
                tilesFor(s, previewLevel, l, t, r, b, wanted, null, request = true, clip = false)
                continue
            }
            val pd = PageDraw(s.info.id, l, t, r, b, s.info.template?.paper ?: 0xFFFFFFFF)
            var fresh = tilesFor(s, previewLevel, l, t, r, b, wanted, pd, request = true)
            if (level != previewLevel) {
                // cached neighbours cover the gap while the target level renders
                if (level - 1 != previewLevel) tilesFor(s, level - 1, l, t, r, b, null, pd, request = false)
                tilesFor(s, level + 1, l, t, r, b, null, pd, request = false)
                fresh = tilesFor(s, level, l, t, r, b, wanted, pd, request = true)
            }
            if (fresh) freshPages += s.info.id
            f.pages += pd
        }
        visible = wanted
        // cancel renders nobody needs any more (not-yet-started ones only; running renders finish and are cached)
        jobs.keys.filter { it !in wanted }.forEach { jobs.remove(it)?.cancel() }

        // committed strokes stay drawn until their page's tiles include them
        pending.removeAll { p ->
            val s = slotById(p.page)
            s == null || (p.rev != Long.MAX_VALUE && s.info.rev >= p.rev && p.page in freshPages)
        }
        for (p in pending) {
            val s = slotById(p.page) ?: continue
            f.inks += InkDraw(p.parts, p.color, p.multiply, viewX(s, 0f), viewY(s, 0f), zoom)
        }
        f.wet = wetDraw()
        floating?.let { fl ->
            val s = slotById(fl.page)
            val d = drag
            if (s == null ||
                (d == null && fl.until != Long.MAX_VALUE && effRev(s) >= fl.until && fl.page in freshPages)
            ) {
                fl.image.recycle()
                floating = null
                dropDelta = null
            } else if (d != null || dropDelta != null) {
                val dx = d?.dx ?: dropDelta!![0]
                val dy = d?.dy ?: dropDelta!![1]
                f.floating =
                    TileDraw(
                        "floating",
                        fl.image,
                        viewX(s, fl.b[0] + dx),
                        viewY(s, fl.b[1] + dy),
                        viewX(s, fl.b[2] + dx),
                        viewY(
                            s,
                            fl.b[3] + dy,
                        ),
                    )
            }
        }
        lasso?.let { l ->
            val s = slotById(l.page) ?: return@let
            val out = FloatArray(l.size)
            for (i in 0 until l.size step 2) {
                out[i] = viewX(s, l.pts[i])
                out[i + 1] = viewY(s, l.pts[i + 1])
            }
            f.lasso = out
        }
        val loop = selLoop
        val sel = _selection.value
        if (sel != null && tools.lassoBox) {
            // the selection rect already follows a drag
            f.selection = floatArrayOf(
                sel.left, sel.top, sel.right, sel.top, sel.right, sel.bottom, sel.left, sel.bottom, sel.left, sel.top,
            )
        } else if (loop != null && sel != null) {
            slotById(sel.page)?.let { s ->
                val dx = drag?.dx ?: 0f
                val dy = drag?.dy ?: 0f
                // closed: repeat the first point
                val out = FloatArray(loop.size + 2)
                for (i in loop.indices step 2) {
                    out[i] = viewX(s, loop[i] + dx)
                    out[i + 1] = viewY(s, loop[i + 1] + dy)
                }
                out[loop.size] = out[0]
                out[loop.size + 1] = out[1]
                f.selection = out
            }
        }
        eraserCursor?.let { f.cursor = it }
        return f
    }

    /** Adds the tiles of [level] covering the visible part of a page. Returns true if all are current. */
    private fun tilesFor(
        s: Slot,
        level: Int,
        l: Float,
        t: Float,
        r: Float,
        b: Float,
        wanted: MutableSet<TileKey>?,
        pd: PageDraw?,
        request: Boolean,
        clip: Boolean = true,
    ): Boolean {
        val sc = scaleOf(level)
        val pw = ceil(s.info.width * sc).toInt()
        val ph = ceil(s.info.height * sc).toInt()
        val k = sc / zoom // page px per view px
        val visL = if (clip) max(l, 0f) else l
        val visR = if (clip) min(r, viewW) else r
        val visT = if (clip) max(t, 0f) else t
        val visB = if (clip) min(b, viewH) else b
        if (visR <= visL || visB <= visT) return true
        val tx0 = max(0, floor((visL - l) * k / TILE).toInt())
        val tx1 = min((pw - 1) / TILE, floor((visR - l) * k / TILE).toInt())
        val ty0 = max(0, floor((visT - t) * k / TILE).toInt())
        val ty1 = min((ph - 1) / TILE, floor((visB - t) * k / TILE).toInt())
        var fresh = true
        for (ty in ty0..ty1) {
            for (tx in tx0..tx1) {
                val key = TileKey(s.info.id, level, tx, ty)
                if (request && wanted != null) requestTile(key, s, wanted)
                val tile = cache.peek(key)
                if (tile == null || tile.rev < effRev(s)) fresh = false
                if (tile != null && pd != null) {
                    val x0 = tx * TILE
                    val y0 = ty * TILE
                    val x1 = min(pw, x0 + TILE)
                    val y1 = min(ph, y0 + TILE)
                    pd.tiles += TileDraw(key.toString(), tile.image, l + x0 / k, t + y0 / k, l + x1 / k, t + y1 / k)
                }
            }
        }
        return fresh
    }

    // ---------------------------------------------------------------- ink
    /** A committed stroke drawn until its page's tiles include it. [parts] are encoded polygon lists. */
    private class Ink(
        val page: String,
        val color: Long,
        val multiply: Boolean,
        val parts: List<FloatArray>,
        var rev: Long = Long.MAX_VALUE,
    )

    /**
     * The stroke being drawn. Its outline comes from the core's incremental outliner: polygons that can no
     * longer change are kept in [frozen] (drawn from cache by the native views), only [tail] is replaced per event.
     */
    private class Wet(
        val page: String,
        val pointer: Int,
        val tool: Tool,
        val color: Long,
        val width: Float,
        val pressure: Boolean,
        val multiply: Boolean,
        val start: Long,
        val handle: Long,
    ) {
        var pts = FloatArray(256)
        var n = 0
        var fed = 0
        val frozen = ArrayList<FloatArray>()
        var tail: FloatArray? = null
        fun add(x: Float, y: Float, p: Float, t: Float) {
            if (n * 4 + 4 > pts.size) pts = pts.copyOf(pts.size * 2)
            pts[n * 4] = x
            pts[n * 4 + 1] = y
            pts[n * 4 + 2] = p
            pts[n * 4 + 3] = t
            n++
        }

        fun parts(): List<FloatArray> = tail?.let { frozen + it } ?: frozen.toList()
    }

    private val pending = ArrayList<Ink>()
    private var wet: Wet? = null

    private fun startInk(s: Slot, id: Int, kind: PointerKind, x: Float, y: Float, p: Float, t: Long) {
        val style = if (tools.kind == ToolKind.Highlighter) tools.highlighter else tools.pen
        val pressure = kind == PointerKind.Stylus && style.tool != Tool.Highlighter
        val handle = NativeCore.inkBegin(
            floatArrayOf(style.tool.code.toFloat(), style.width, if (pressure) 1f else 0f, SMOOTHING),
        )
        if (handle == 0L) {
            onError("Couldn't start the stroke", IllegalStateException("ink outliner rejected its parameters"))
            return
        }
        val w = Wet(
            s.info.id,
            id,
            style.tool,
            style.color,
            style.width,
            pressure,
            style.tool == Tool.Highlighter,
            t,
            handle,
        )
        wet = w
        w.add(toPageX(s, x), toPageY(s, y), pressureOf(kind, p), 0f)
        updateWet(w, null, 0)
    }

    private fun moveInk(w: Wet, kind: PointerKind, samples: FloatArray, predicted: FloatArray?) {
        val s = slotById(w.page) ?: return
        var i = 0
        while (i + 3 < samples.size) {
            w.add(
                toPageX(s, samples[i]),
                toPageY(s, samples[i + 1]),
                pressureOf(kind, samples[i + 2]),
                (
                    samples[i + 3].toLong() -
                        w.start
                    ).toFloat(),
            )
            i += 4
        }
        var pred: FloatArray? = null
        var m = 0
        if (predicted != null && predicted.size >= 4) {
            m = predicted.size / 4
            pred = FloatArray(m * 4)
            for (k in 0 until m) {
                pred[k * 4] = toPageX(s, predicted[k * 4])
                pred[k * 4 + 1] = toPageY(s, predicted[k * 4 + 1])
                pred[k * 4 + 2] = pressureOf(kind, predicted[k * 4 + 2])
                pred[k * 4 + 3] = (predicted[k * 4 + 3].toLong() - w.start).toFloat()
            }
        }
        updateWet(w, pred, m)
    }

    /** Feeds points not yet given to the outliner; work is proportional to the new points, not the stroke. */
    private fun updateWet(w: Wet, predicted: FloatArray?, m: Int) {
        val fresh = w.pts.copyOfRange(w.fed * 4, w.n * 4)
        val res = NativeCore.inkUpdate(w.handle, fresh, w.n - w.fed, predicted ?: EMPTY, m)
        w.fed = w.n
        val split = encodedEnd(res, 0)
        if (split > 1 && res[0] > 0f) w.frozen += res.copyOfRange(0, split)
        w.tail = if (split < res.size) res.copyOfRange(split, res.size) else null
        host?.requestRender()
    }

    /** Index just past an encoded polygon list starting at [from]. */
    private fun encodedEnd(a: FloatArray, from: Int): Int {
        if (from >= a.size) return a.size
        val count = a[from].toInt()
        var i = from + 1
        repeat(count) { if (i < a.size) i += 1 + 2 * a[i].toInt() }
        return min(i, a.size)
    }

    private fun endInk(commit: Boolean) {
        val w = wet ?: return
        wet = null
        if (!commit || w.n == 0) {
            NativeCore.inkFree(w.handle)
            host?.requestRender()
            return
        }
        updateWet(w, null, 0) // final tail, without predictions
        NativeCore.inkFree(w.handle)
        val ink = Ink(w.page, w.color, w.multiply, w.parts())
        pending += ink
        val slot = slotById(w.page) ?: return
        val raw = toBase(slot.info, w.pts.copyOf(w.n * 4), stride = 4)
        scope.launch {
            try {
                val ch = session.addStroke(
                    w.page,
                    StrokeInput(w.tool.wire, w.color, w.width, w.pressure, SMOOTHING, raw),
                )
                ink.rev = ch.revs[w.page] ?: 0
            } catch (e: Throwable) {
                pending.remove(ink)
                onError("Couldn't save the stroke", e)
            }
            host?.requestRender()
        }
        host?.requestRender()
    }

    /** The live stroke for a low-latency overlay (Android front buffer); null when not drawing. */
    fun wetDraw(): InkDraw? {
        val w = wet ?: return null
        val s = slotById(w.page) ?: return null
        return InkDraw(w.parts(), w.color, w.multiply, viewX(s, 0f), viewY(s, 0f), zoom)
    }

    private fun pressureOf(kind: PointerKind, p: Float) = if (kind == PointerKind.Stylus ||
        kind == PointerKind.StylusEraser
    ) {
        p.coerceIn(0.05f, 1f)
    } else {
        0.5f
    }

    // ---------------------------------------------------------------- eraser
    private class EraseState(val page: String, val pointer: Int) {
        val buf = ArrayList<Float>()
        var lastSent = 0L
    }

    private var erasing: EraseState? = null
    private var eraserCursor: FloatArray? = null
    private var eraseChain: Job? = null

    private fun eraseAt(e: EraseState, s: Slot, vx: Float, vy: Float, t: Long, force: Boolean) {
        e.buf += toPageX(s, vx)
        e.buf += toPageY(s, vy)
        eraserCursor = floatArrayOf(vx, vy, tools.eraserSize * zoom)
        host?.requestRender()
        if (!force && t - e.lastSent < ERASE_BATCH_MS) return
        e.lastSent = t
        // keep the last point so consecutive batches connect
        val path = toBase(s.info, e.buf.toFloatArray(), stride = 2)
        val lastX = e.buf[e.buf.size - 2]
        val lastY = e.buf[e.buf.size - 1]
        e.buf.clear()
        e.buf += lastX
        e.buf += lastY
        val prev = eraseChain
        val pixel = tools.pixelEraser
        val radius = tools.eraserSize
        eraseChain = scope.launch {
            prev?.join()
            try {
                session.erase(e.page, path, radius, pixel)
            } catch (ex: Throwable) {
                onError("Couldn't erase", ex)
            }
            host?.requestRender()
        }
    }

    // ---------------------------------------------------------------- lasso + selection
    private class Lasso(val page: String, val pointer: Int) {
        var pts = FloatArray(128)
        var size = 0
        fun add(x: Float, y: Float) {
            if (size + 2 > pts.size) pts = pts.copyOf(pts.size * 2)
            pts[size++] = x
            pts[size++] = y
        }
    }

    private class Drag(val pointer: Int, val startX: Float, val startY: Float, val page: String) {
        var dx = 0f
        var dy = 0f
    }

    private var lasso: Lasso? = null
    private var drag: Drag? = null

    /** Selection bounds in page display points. */
    private var selBounds: FloatArray? = null

    /** The drawn loop around the selection in page display points: x, y, ... */
    private var selLoop: FloatArray? = null

    private fun finishLasso(l: Lasso) {
        lasso = null
        host?.requestRender()
        if (l.size < 6) return
        val slot = slotById(l.page) ?: return
        val poly = toBase(slot.info, l.pts.copyOf(l.size), stride = 2)
        scope.launch {
            try {
                val r = session.lasso(l.page, poly)
                if (r.ids.isEmpty() || r.bounds.isEmpty) return@launch
                val s = slotById(l.page) ?: return@launch
                selBounds = baseRectToDisplay(s.info, r.bounds.l, r.bounds.t, r.bounds.r, r.bounds.b)
                selLoop = l.pts.copyOf(l.size)
                _selection.value = selectionInView(l.page, selBounds!!)?.copy(ids = r.ids)
            } catch (e: Throwable) {
                onError("Couldn't select", e)
            }
            host?.requestRender()
        }
    }

    private fun selectionInView(page: String, b: FloatArray): SelectionInfo? {
        val s = slotById(page) ?: return null
        val pad = 6f
        return SelectionInfo(
            page,
            _selection.value?.ids ?: emptyList(),
            viewX(s, b[0]) - pad,
            viewY(s, b[1]) - pad,
            viewX(s, b[2]) + pad,
            viewY(s, b[3]) + pad,
        )
    }

    fun clearSelection() {
        drag?.let { finishDrag(it, commit = false) } // first: it un-hides the selection from tiles
        _selection.value = null
        selBounds = null
        selLoop = null
        host?.requestRender()
    }

    fun deleteSelection() {
        val sel = _selection.value ?: return
        clearSelection()
        scope.launch {
            try {
                session.deleteObjects(sel.page, sel.ids)
            } catch (e: Throwable) {
                onError("Couldn't delete", e)
            }
        }
    }

    private val _canPaste = MutableStateFlow(false)

    /** Whether the clipboard holds something; it lives in the core, so it survives switching notebooks. */
    val canPaste: StateFlow<Boolean> = _canPaste.asStateFlow()

    fun copySelection() {
        val sel = _selection.value ?: return
        scope.launch {
            try {
                if (session.copy(sel.page, sel.ids) > 0) _canPaste.value = true
            } catch (e: Throwable) {
                onError("Couldn't copy", e)
            }
        }
    }

    /** Pastes centered in the view, on the page there, and selects the pasted objects so they can be moved. */
    fun paste() {
        if (viewW <= 0f) return
        val s = slotAt(viewW / 2, viewH / 2) ?: slots.getOrNull(_currentPage.value) ?: return
        val at = floatArrayOf(
            toPageX(s, viewW / 2).coerceIn(0f, s.info.width),
            toPageY(s, viewH / 2).coerceIn(0f, s.info.height),
        )
        toBase(s.info, at, stride = 2)
        clearSelection()
        scope.launch {
            try {
                val r = session.paste(s.info.id, at[0], at[1])
                if (r.ids.isEmpty() || r.bounds.isEmpty) return@launch
                val slot = slotById(s.info.id) ?: return@launch
                val b = baseRectToDisplay(slot.info, r.bounds.l, r.bounds.t, r.bounds.r, r.bounds.b)
                selBounds = b
                selLoop = floatArrayOf(b[0], b[1], b[2], b[1], b[2], b[3], b[0], b[3])
                _selection.value = selectionInView(s.info.id, b)?.copy(ids = r.ids)
            } catch (e: Throwable) {
                onError("Couldn't paste", e)
            }
            host?.requestRender()
        }
    }

    /** The dragged selection in page display points, drawn until the page's tiles catch up after the drop. */
    private class Floating(val page: String, val b: FloatArray, val image: PlatformImage) {
        var until = Long.MAX_VALUE
    }

    private var floating: Floating? = null
    private var dropDelta: FloatArray? = null
    private var dragPrep: Job? = null

    /** Hides the selection from tiles and renders it once, so dragging shows the real ink, not just a box. */
    private fun beginDragPreview(sel: SelectionInfo) {
        val b = selBounds ?: return
        floating?.image?.recycle()
        floating = null
        dropDelta = null
        val prev = dragPrep
        val z = zoom
        dragPrep = scope.launch {
            prev?.join()
            try {
                session.hide(sel.page, sel.ids)
                bumpEpoch(sel.page)
                val pad = 4f
                val l = b[0] - pad
                val t = b[1] - pad
                val r = b[2] + pad
                val bt = b[3] + pad
                val sc = min(z, MAX_FLOAT_PX / max(r - l, bt - t))
                val x0 = floor(l * sc)
                val y0 = floor(t * sc)
                val w = ceil((r - l) * sc).toInt().coerceAtLeast(1)
                val h = ceil((bt - t) * sc).toInt().coerceAtLeast(1)
                val img =
                    withContext(NonCancellable + renderDispatcher) {
                        NativeCore.renderTile(session.id, sel.page, sc, x0, y0, w, h, FLAG_SELECTION)
                    }
                if (img == null) {
                    onError(
                        "Couldn't show the selection while moving",
                        IllegalStateException("selection render failed"),
                    )
                } else {
                    floating = Floating(sel.page, floatArrayOf(x0 / sc, y0 / sc, (x0 + w) / sc, (y0 + h) / sc), img)
                }
            } catch (e: Throwable) {
                onError("Couldn't prepare the selection for moving", e)
            }
            host?.requestRender()
        }
    }

    private fun finishDrag(d: Drag, commit: Boolean) {
        drag = null
        val sel = _selection.value?.takeIf { it.page == d.page }
        val page = d.page
        val slot = slotById(page)
        val moved = commit && sel != null && slot != null && (abs(d.dx) >= 0.5f || abs(d.dy) >= 0.5f)
        // keep the dropped image where it landed until tiles with the moved ink arrive
        dropDelta = if (moved) floatArrayOf(d.dx, d.dy) else floatArrayOf(0f, 0f)
        var matrix: FloatArray? = null
        if (moved) {
            val (bx, by) = displayDeltaToBase(slot.info, d.dx, d.dy)
            matrix = floatArrayOf(1f, 0f, 0f, 1f, bx, by)
            selBounds = selBounds?.let { floatArrayOf(it[0] + d.dx, it[1] + d.dy, it[2] + d.dx, it[3] + d.dy) }
            selLoop = selLoop?.let { l -> FloatArray(l.size) { i -> l[i] + if (i % 2 == 0) d.dx else d.dy } }
        }
        // moved: the new bounds; not moved (cancel, tiny drag): back where it started
        if (sel != null) selBounds?.let { b -> _selection.value = selectionInView(sel.page, b) }
        host?.requestRender()
        val prep = dragPrep
        val ids = sel?.ids.orEmpty()
        scope.launch {
            prep?.join()
            try {
                if (matrix != null) session.transform(page, ids, matrix)
            } catch (e: Throwable) {
                onError("Couldn't move the selection", e)
            }
            try {
                session.hide(null, emptyList())
            } catch (e: Throwable) {
                onError("Couldn't restore the selection", e)
            }
            bumpEpoch(page)
            floating?.until = slotById(page)?.let { effRev(it) } ?: 0L
            host?.requestRender()
        }
    }

    // ---------------------------------------------------------------- gestures
    private class Ptr(val kind: PointerKind, var x: Float, var y: Float, val downX: Float, val downY: Float)

    private val ptrs = HashMap<Int, Ptr>()
    private var pinch: FloatArray? = null // startDist, startZoom, docX, docY
    private var panLast: FloatArray? = null
    private val velocity = ArrayDeque<FloatArray>() // t, x, y
    private var gestureStart = 0L
    private var gestureMaxFingers = 0
    private var gestureMoved = false
    private var fling: FloatArray? = null // vx, vy (px/ms)
    private var flingLast = -1L

    /**
     * Feed one pointer event. [samples] holds x, y, pressure, and eventTimeMs for each coalesced or historical sample.
     * The last sample is current.
     * [predicted] uses the same layout and is drawn but never stored.
     */
    fun pointer(id: Int, action: PointerAction, kind: PointerKind, samples: FloatArray, predicted: FloatArray? = null) {
        if (samples.size < 4) return
        val x = samples[samples.size - 4]
        val y = samples[samples.size - 3]
        val p = samples[samples.size - 2]
        val t = samples[samples.size - 1].toLong()
        when (action) {
            PointerAction.Down -> down(id, kind, x, y, p, t)
            PointerAction.Move -> move(id, kind, x, y, t, samples, predicted)
            PointerAction.Up -> up(id, x, y, t, commit = true)
            PointerAction.Cancel -> up(id, x, y, t, commit = false)
        }
    }

    private fun isStylusKind(k: PointerKind) = k == PointerKind.Stylus || k == PointerKind.StylusEraser
    private fun stylusActive() = ptrs.values.any { isStylusKind(it.kind) }

    private fun down(id: Int, kind: PointerKind, x: Float, y: Float, p: Float, t: Long) {
        fling = null
        if (isStylusKind(kind)) {
            if (!stylusSeen) {
                stylusSeen = true
                if (tools.fingerDraws) {
                    tools = tools.copy(fingerDraws = false)
                    onStylusDetected?.invoke()
                }
            }
            // stylus wins: abandon any finger gesture (palm on screen)
            if (ptrs.isNotEmpty()) {
                cancelAll()
                ptrs.clear()
            }
        } else if (stylusActive()) {
            return // palm rejection
        }
        val fingerCount = ptrs.values.count { !isStylusKind(it.kind) } + if (isStylusKind(kind)) 0 else 1
        ptrs[id] = Ptr(kind, x, y, x, y)
        if (ptrs.size == 1) {
            gestureStart = t
            gestureMaxFingers = 0
            gestureMoved = false
        }
        if (!isStylusKind(kind)) gestureMaxFingers = max(gestureMaxFingers, fingerCount)

        if (fingerCount >= 2) {
            // second finger: whatever the first one started becomes a pinch
            endInk(commit = false)
            erasing = null
            eraserCursor = null
            lasso = null
            drag?.let { finishDrag(it, commit = false) }
            startPinch()
            return
        }
        val draws = isStylusKind(kind) || kind == PointerKind.Mouse || tools.fingerDraws
        if (!draws) {
            startPan(x, y, t)
            return
        }
        val s = slotAt(x, y)
        // a selection takes precedence: drag it, or tap outside to dismiss
        val sel = _selection.value
        if (sel != null) {
            if (x in sel.left..sel.right && y in sel.top..sel.bottom) {
                drag = Drag(id, x, y, sel.page)
                beginDragPreview(sel)
                return
            }
            clearSelection()
        }
        if (s == null) {
            if (!isStylusKind(kind)) startPan(x, y, t)
            return
        }
        val eraser = kind == PointerKind.StylusEraser || tools.kind == ToolKind.Eraser
        when {
            eraser -> {
                val e = EraseState(s.info.id, id)
                erasing = e
                // erase batches chain after this so the whole swipe is one undo step
                eraseChain = scope.launch { runCatching { session.gesture(true) } }
                eraseAt(e, s, x, y, t, force = false)
            }

            tools.kind == ToolKind.Lasso -> lasso = Lasso(s.info.id, id).also { it.add(toPageX(s, x), toPageY(s, y)) }
            else -> startInk(s, id, kind, x, y, p, t)
        }
    }

    private fun move(
        id: Int,
        kind: PointerKind,
        x: Float,
        y: Float,
        t: Long,
        samples: FloatArray,
        predicted: FloatArray?,
    ) {
        val ptr = ptrs[id] ?: return
        ptr.x = x
        ptr.y = y
        if (hypot(x - ptr.downX, y - ptr.downY) > TOUCH_SLOP_DP * density) gestureMoved = true
        pinch?.let {
            updatePinch()
            return
        }
        wet?.takeIf { it.pointer == id }?.let {
            moveInk(it, kind, samples, predicted)
            return
        }
        erasing?.takeIf { it.pointer == id }?.let { e ->
            val s = slotById(e.page) ?: return
            eraseAt(e, s, x, y, t, force = false)
            return
        }
        lasso?.takeIf { it.pointer == id }?.let { l ->
            val s = slotById(l.page) ?: return
            l.add(toPageX(s, x), toPageY(s, y))
            host?.requestRender()
            return
        }
        drag?.takeIf { it.pointer == id }?.let { d ->
            d.dx = (x - d.startX) / zoom
            d.dy = (y - d.startY) / zoom
            // move the selection actions with the ink
            selBounds?.let { b ->
                _selection.value = selectionInView(
                    d.page,
                    floatArrayOf(b[0] + d.dx, b[1] + d.dy, b[2] + d.dx, b[3] + d.dy),
                )
            }
            host?.requestRender()
            return
        }
        panLast?.let { last ->
            ox -= (x - last[0]) / zoom
            oy -= (y - last[1]) / zoom
            last[0] = x
            last[1] = y
            velocity.addLast(floatArrayOf(t.toFloat(), x, y))
            while (velocity.size > 2 && t - velocity.first()[0] > 100) velocity.removeFirst()
            clamp()
            host?.requestRender()
        }
    }

    private fun up(id: Int, x: Float, y: Float, t: Long, commit: Boolean) {
        val ptr = ptrs.remove(id) ?: return
        if (pinch != null) {
            if (ptrs.size >= 2) {
                startPinch()
                return
            }
            pinch = null
            if (ptrs.size == 1) {
                val rest = ptrs.values.first()
                startPan(rest.x, rest.y, t)
                return
            }
        }
        wet?.takeIf { it.pointer == id }?.let { endInk(commit) }
        erasing?.takeIf { it.pointer == id }?.let { e ->
            slotById(e.page)?.let { s -> if (commit) eraseAt(e, s, x, y, t, force = true) }
            erasing = null
            eraserCursor = null
            val chain = eraseChain
            scope.launch {
                chain?.join()
                runCatching { session.gesture(false) }
            }
            host?.requestRender()
        }
        lasso?.takeIf { it.pointer == id }?.let {
            if (commit) {
                finishLasso(it)
            } else {
                lasso = null
                host?.requestRender()
            }
        }
        drag?.takeIf { it.pointer == id }?.let { finishDrag(it, commit) }
        if (panLast != null && ptrs.isEmpty()) {
            panLast = null
            startFling(t)
        }
        if (ptrs.isEmpty() && commit && !isStylusKind(ptr.kind) && !gestureMoved && t - gestureStart < TAP_MS) {
            when (gestureMaxFingers) {
                2 -> undo()
                3 -> redo()
            }
        }
    }

    private fun cancelAll() {
        endInk(commit = false)
        erasing?.let { scope.launch { runCatching { session.gesture(false) } } }
        drag?.let { finishDrag(it, commit = false) }
        erasing = null
        eraserCursor = null
        lasso = null
        pinch = null
        panLast = null
        host?.requestRender()
    }

    private fun startPan(x: Float, y: Float, t: Long) {
        panLast = floatArrayOf(x, y)
        velocity.clear()
        velocity.addLast(floatArrayOf(t.toFloat(), x, y))
    }

    private fun startPinch() {
        panLast = null
        val fingers = ptrs.values.filter { !isStylusKind(it.kind) }.take(2)
        if (fingers.size < 2) return
        val cx = (fingers[0].x + fingers[1].x) / 2
        val cy = (fingers[0].y + fingers[1].y) / 2
        val d = max(1f, hypot(fingers[0].x - fingers[1].x, fingers[0].y - fingers[1].y))
        pinch = floatArrayOf(d, zoom, ox + cx / zoom, oy + cy / zoom)
    }

    private fun updatePinch() {
        val pi = pinch ?: return
        val fingers = ptrs.values.filter { !isStylusKind(it.kind) }.take(2)
        if (fingers.size < 2) return
        val cx = (fingers[0].x + fingers[1].x) / 2
        val cy = (fingers[0].y + fingers[1].y) / 2
        val d = max(1f, hypot(fingers[0].x - fingers[1].x, fingers[0].y - fingers[1].y))
        zoom = (pi[1] * d / pi[0]).coerceIn(minZoom, maxZoom)
        // keep the document point that started under the fingers under them
        ox = pi[2] - cx / zoom
        oy = pi[3] - cy / zoom
        clamp()
        host?.requestRender()
    }

    private fun startFling(t: Long) {
        if (velocity.size < 2) return
        val a = velocity.first()
        val b = velocity.last()
        val dt = b[0] - a[0]
        if (dt <= 0 || t - b[0] > 50) return
        val vx = (b[1] - a[1]) / dt
        val vy = (b[2] - a[2]) / dt
        if (hypot(vx, vy) < 0.3f * density) return
        fling = floatArrayOf(vx, vy)
        flingLast = -1L
        host?.startAnimation()
    }

    /** Advances fling scrolling; returns true while more frames are needed. */
    fun animate(nowMs: Long): Boolean {
        val f = fling ?: return false
        if (flingLast < 0) {
            flingLast = nowMs
            return true
        }
        val dt = (nowMs - flingLast).toFloat().coerceIn(0f, 50f)
        flingLast = nowMs
        val prevX = ox
        val prevY = oy
        ox -= f[0] * dt / zoom
        oy -= f[1] * dt / zoom
        clamp()
        val decay = exp(-dt / 325f)
        f[0] *= decay
        f[1] *= decay
        host?.requestRender()
        val stuck = prevX == ox && prevY == oy
        if (stuck || hypot(f[0], f[1]) < 0.02f) {
            fling = null
            return false
        }
        return true
    }

    /** Mouse wheel / trackpad scroll in view px. */
    fun scrollBy(dx: Float, dy: Float) {
        ox += dx / zoom
        oy += dy / zoom
        clamp()
        host?.requestRender()
    }

    fun undo() {
        endInk(commit = false)
        clearSelection()
        scope.launch { runCatching { session.undo() }.onFailure { onError("Couldn't undo", it) } }
    }

    fun redo() {
        clearSelection()
        scope.launch { runCatching { session.redo() }.onFailure { onError("Couldn't redo", it) } }
    }

    fun dispose() {
        wet?.let { NativeCore.inkFree(it.handle) }
        wet = null
        floating?.image?.recycle()
        floating = null
        jobs.values.forEach { it.cancel() }
        jobs.clear()
        cache.clear()
        host = null
    }

    // ---------------------------------------------------------------- rotation mapping (display <-> base)
    private fun baseW(p: PageInfo) = if (p.rotation % 180 == 90) p.height else p.width
    private fun baseH(p: PageInfo) = if (p.rotation % 180 == 90) p.width else p.height

    /** Converts display-space points (x, y at [stride]) to base space in a new array. */
    private fun toBase(p: PageInfo, a: FloatArray, stride: Int): FloatArray {
        if (p.rotation % 360 == 0) return a
        val bw = baseW(p)
        val bh = baseH(p)
        var i = 0
        while (i + 1 < a.size) {
            val dx = a[i]
            val dy = a[i + 1]
            when (p.rotation % 360) {
                90 -> {
                    a[i] = dy
                    a[i + 1] = bh - dx
                }

                180 -> {
                    a[i] = bw - dx
                    a[i + 1] = bh - dy
                }

                270 -> {
                    a[i] = bw - dy
                    a[i + 1] = dx
                }
            }
            i += stride
        }
        return a
    }

    private fun baseToDisplay(p: PageInfo, x: Float, y: Float): Pair<Float, Float> {
        val bw = baseW(p)
        val bh = baseH(p)
        return when (p.rotation % 360) {
            90 -> (bh - y) to x
            180 -> (bw - x) to (bh - y)
            270 -> y to (bw - x)
            else -> x to y
        }
    }

    private fun baseRectToDisplay(p: PageInfo, l: Float, t: Float, r: Float, b: Float): FloatArray {
        val (x0, y0) = baseToDisplay(p, l, t)
        val (x1, y1) = baseToDisplay(p, r, b)
        return floatArrayOf(min(x0, x1), min(y0, y1), max(x0, x1), max(y0, y1))
    }

    private fun displayDeltaToBase(p: PageInfo, dx: Float, dy: Float): Pair<Float, Float> = when (p.rotation % 360) {
        90 -> dy to -dx
        180 -> -dx to -dy
        270 -> -dy to dx
        else -> dx to dy
    }

    // Last in the class on purpose: properties initialize in declaration order and layout() needs them all.
    init {
        layout(session.pages)
        scope.launch {
            try {
                _canPaste.value = session.hasClipboard()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                onError("Couldn't check the clipboard", e)
            }
        }
        scope.launch {
            session.state.collect { st ->
                try {
                    val oldRotation = slots.associate { it.info.id to it.info.rotation }
                    for (p in st.pages) if (oldRotation[p.id]?.let { it != p.rotation } == true) cache.removePage(p.id)
                    if (st.pages.map { it.id to it.width to it.height } !=
                        slots.map { it.info.id to it.info.width to it.info.height }
                    ) {
                        layout(st.pages)
                        clamp()
                    } else {
                        slots = slots.mapIndexed { i, s -> Slot(st.pages[i], s.x, s.y) }
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Throwable) {
                    // the collector must survive, or the canvas stops following edits
                    onError("Couldn't update the page layout", e)
                }
                host?.requestRender()
            }
        }
    }

    companion object {
        const val TILE = 512
        const val GAP = 16f
        const val SMOOTHING = 0.35f
        const val BACKGROUND = 0xFFE5E7EB
        const val TOUCH_SLOP_DP = 10f
        const val TAP_MS = 300L
        const val ERASE_BATCH_MS = 40L
        private val EMPTY = FloatArray(0)

        /** Core tile flag: render only the objects hidden with `nb.hide`, on transparent. */
        private const val FLAG_SELECTION = 4
        private const val MAX_FLOAT_PX = 2048f
    }
}
