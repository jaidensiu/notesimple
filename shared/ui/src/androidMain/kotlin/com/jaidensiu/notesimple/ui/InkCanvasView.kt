package com.jaidensiu.notesimple.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.PorterDuff
import android.graphics.RectF
import android.os.SystemClock
import android.util.Log
import android.view.Choreographer
import android.view.InputDevice
import android.view.MotionEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.widget.FrameLayout
import androidx.graphics.lowlatency.CanvasFrontBufferedRenderer
import androidx.input.motionprediction.MotionEventPredictor
import com.jaidensiu.notesimple.canvas.CanvasEngine
import com.jaidensiu.notesimple.canvas.CanvasHost
import com.jaidensiu.notesimple.canvas.InkDraw
import com.jaidensiu.notesimple.canvas.PointerAction
import com.jaidensiu.notesimple.canvas.PointerKind
import java.util.IdentityHashMap

/**
 * The canvas plus a transparent overlay that shows the stroke being drawn through a front-buffered renderer
 * (written straight to the displayed buffer, skipping a frame or two of latency).
 */
fun inkCanvas(context: Context, engine: CanvasEngine): View {
    val ink = InkCanvasView(context, engine)
    // on top of the window so the canvas below isn't punched out; it never takes touches (not clickable)
    val overlay = SurfaceView(context).apply {
        setZOrderOnTop(true)
        holder.setFormat(PixelFormat.TRANSLUCENT)
    }
    ink.useFrontBuffer(overlay)
    return FrameLayout(context).apply {
        addView(ink, MATCH_PARENT, MATCH_PARENT)
        addView(overlay, MATCH_PARENT, MATCH_PARENT)
    }
}

/**
 * Native ink surface. Input goes straight to the shared [CanvasEngine] (unbuffered for styluses, with
 * historical samples and motion prediction); drawing is a hardware-accelerated replay of the engine's frame.
 * Wet pen ink goes to the front buffer when there is one; highlighters (multiply) need the page below, so the
 * regular view draws them.
 */
@SuppressLint("ViewConstructor")
class InkCanvasView(context: Context, private val engine: CanvasEngine) :
    View(context),
    CanvasHost {
    private val predictor = MotionEventPredictor.newInstance(this)
    private val tilePaint = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val shadow = Paint().apply { color = 0x1F000000 }
    private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val dash = DashPathEffect(floatArrayOf(12f, 8f), 0f)
    private val rect = RectF()
    private val inkPaths = InkPaths()
    private var front: CanvasFrontBufferedRenderer<InkDraw>? = null

    /** The front buffer shows the wet stroke; the view skips it and commits once the stroke is gone. */
    private var frontActive = false
    private var animating = false
    private val t0 = SystemClock.uptimeMillis()

    init {
        isFocusable = true
        engine.host = this
    }

    fun useFrontBuffer(overlay: SurfaceView) {
        front = try {
            CanvasFrontBufferedRenderer(
                overlay,
                object : CanvasFrontBufferedRenderer.Callback<InkDraw> {
                    private val paths = InkPaths() // render thread only
                    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
                    override fun onDrawFrontBufferedLayer(
                        canvas: Canvas,
                        bufferWidth: Int,
                        bufferHeight: Int,
                        param: InkDraw,
                    ) {
                        // the front buffer keeps its pixels: redraw the whole stroke so retracted predictions vanish
                        canvas.drawColor(0, PorterDuff.Mode.CLEAR)
                        paths.draw(canvas, param, paint)
                        paths.endFrame()
                    }

                    override fun onDrawMultiBufferedLayer(
                        canvas: Canvas,
                        bufferWidth: Int,
                        bufferHeight: Int,
                        params: Collection<InkDraw>,
                    ) {
                        // finished ink is drawn by the view below (pending, then tiles): keep this layer empty
                        canvas.drawColor(0, PorterDuff.Mode.CLEAR)
                        paths.endFrame()
                    }
                },
            )
        } catch (e: Throwable) {
            Log.w("InkCanvasView", "front-buffered ink unavailable, drawing wet ink in the view", e)
            null
        }
    }

    override fun requestRender() {
        val fb = front
        if (fb != null) {
            val w = engine.wetDraw()
            if (w != null && !w.multiply) {
                frontActive = true
                fb.renderFrontBufferedLayer(w)
            }
        }
        postInvalidateOnAnimation()
    }

    override fun startAnimation() {
        if (animating) return
        animating = true
        // vsync time, not "now": steps match what's displayed, so flings don't stutter
        val choreographer = Choreographer.getInstance()
        choreographer.postFrameCallback(object : Choreographer.FrameCallback {
            override fun doFrame(frameTimeNanos: Long) {
                if (engine.animate(frameTimeNanos / 1_000_000)) {
                    choreographer.postFrameCallback(this)
                } else {
                    animating =
                        false
                }
            }
        })
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        engine.setViewSize(w.toFloat(), h.toFloat(), resources.displayMetrics.density)
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        if (engine.host === this) engine.host = null
        front?.release(true)
        front = null
        frontActive = false
    }

    private fun kindOf(ev: MotionEvent, i: Int) = when (ev.getToolType(i)) {
        MotionEvent.TOOL_TYPE_STYLUS -> if (ev.buttonState and MotionEvent.BUTTON_STYLUS_PRIMARY !=
            0
        ) {
            PointerKind.StylusEraser
        } else {
            PointerKind.Stylus
        }

        MotionEvent.TOOL_TYPE_ERASER -> PointerKind.StylusEraser
        MotionEvent.TOOL_TYPE_MOUSE -> PointerKind.Mouse
        else -> PointerKind.Finger
    }

    private fun sample(ev: MotionEvent, i: Int) = floatArrayOf(
        ev.getX(i),
        ev.getY(i),
        ev.getPressure(i),
        (
            ev.eventTime -
                t0
            ).toFloat(),
    )

    private fun samplesWithHistory(ev: MotionEvent, i: Int): FloatArray {
        val n = ev.historySize
        val out = FloatArray((n + 1) * 4)
        for (h in 0 until n) {
            out[h * 4] = ev.getHistoricalX(i, h)
            out[h * 4 + 1] = ev.getHistoricalY(i, h)
            out[h * 4 + 2] = ev.getHistoricalPressure(i, h)
            out[h * 4 + 3] = (ev.getHistoricalEventTime(h) - t0).toFloat()
        }
        out[n * 4] = ev.getX(i)
        out[n * 4 + 1] = ev.getY(i)
        out[n * 4 + 2] = ev.getPressure(i)
        out[n * 4 + 3] = (ev.eventTime - t0).toFloat()
        return out
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(ev: MotionEvent): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_DOWN) {
            parent?.requestDisallowInterceptTouchEvent(true)
            // styluses report at up to 240 Hz; don't batch them to the frame rate
            if (ev.getToolType(0) == MotionEvent.TOOL_TYPE_STYLUS) requestUnbufferedDispatch(ev)
        }
        predictor.record(ev)
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val i = ev.actionIndex
                engine.pointer(ev.getPointerId(i), PointerAction.Down, kindOf(ev, i), sample(ev, i))
            }

            MotionEvent.ACTION_MOVE -> {
                val predicted = if (ev.pointerCount == 1) predictor.predict() else null
                for (i in 0 until ev.pointerCount) {
                    val p = predicted?.let { pe ->
                        FloatArray(4).also {
                            it[0] = pe.getX(0)
                            it[1] = pe.getY(0)
                            it[2] = pe.getPressure(0)
                            it[3] = (pe.eventTime - t0).toFloat()
                        }
                    }
                    engine.pointer(ev.getPointerId(i), PointerAction.Move, kindOf(ev, i), samplesWithHistory(ev, i), p)
                }
                predicted?.recycle()
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val i = ev.actionIndex
                engine.pointer(ev.getPointerId(i), PointerAction.Up, kindOf(ev, i), sample(ev, i))
            }

            MotionEvent.ACTION_CANCEL -> for (i in 0 until ev.pointerCount) {
                engine.pointer(ev.getPointerId(i), PointerAction.Cancel, kindOf(ev, i), sample(ev, i))
            }
        }
        return true
    }

    override fun onGenericMotionEvent(ev: MotionEvent): Boolean {
        if (ev.isFromSource(InputDevice.SOURCE_CLASS_POINTER) && ev.actionMasked == MotionEvent.ACTION_SCROLL) {
            val step = 64f * resources.displayMetrics.density
            engine.scrollBy(
                -ev.getAxisValue(MotionEvent.AXIS_HSCROLL) * step,
                -ev.getAxisValue(MotionEvent.AXIS_VSCROLL) * step,
            )
            return true
        }
        return super.onGenericMotionEvent(ev)
    }

    override fun onDraw(canvas: Canvas) {
        val f = engine.frame()
        canvas.drawColor(f.background.toInt())
        val d = resources.displayMetrics.density
        for (p in f.pages) {
            canvas.drawRect(p.left + d, p.top + 2 * d, p.right + d, p.bottom + 2 * d, shadow)
            fill.color = p.paper.toInt()
            fill.blendMode = null
            canvas.drawRect(p.left, p.top, p.right, p.bottom, fill)
            for (t in p.tiles) {
                rect.set(t.left, t.top, t.right, t.bottom)
                canvas.drawBitmap(t.image.bitmap, null, rect, tilePaint)
            }
        }
        f.floating?.let { t ->
            rect.set(t.left, t.top, t.right, t.bottom)
            canvas.drawBitmap(t.image.bitmap, null, rect, tilePaint)
        }
        for (ink in f.inks) inkPaths.draw(canvas, ink, fill)
        val wet = f.wet
        if (wet != null && !(frontActive && !wet.multiply)) inkPaths.draw(canvas, wet, fill)
        inkPaths.endFrame()
        fill.blendMode = null
        if (frontActive && (wet == null || wet.multiply)) {
            // the view now shows the finished stroke (pending ink); hide the front buffer after this frame lands
            frontActive = false
            postOnAnimation { front?.commit() }
        }
        line.strokeWidth = 1.5f * d
        f.lasso?.let { pts ->
            if (pts.size >= 4) {
                val path = Path().apply {
                    moveTo(pts[0], pts[1])
                    var i = 2
                    while (i + 1 < pts.size) {
                        lineTo(pts[i], pts[i + 1])
                        i += 2
                    }
                }
                line.color = 0xFF2F5BEA.toInt()
                line.pathEffect = dash
                canvas.drawPath(path, line)
            }
        }
        f.selection?.let { s ->
            line.color = 0xFF2F5BEA.toInt()
            line.pathEffect = dash
            canvas.drawRect(s[0], s[1], s[2], s[3], line)
        }
        f.cursor?.let { c ->
            line.color = 0x99000000.toInt()
            line.pathEffect = null
            canvas.drawCircle(c[0], c[1], c[2], line)
        }
        line.pathEffect = null
    }
}

/** Fills [InkDraw]s, caching one Path per (immutable) part by identity; entries unused for a frame are dropped. */
private class InkPaths {
    private var cache = IdentityHashMap<FloatArray, Path>()
    private var used = IdentityHashMap<FloatArray, Path>()
    private val combined = Path().apply { fillType = Path.FillType.WINDING }

    fun draw(canvas: Canvas, ink: InkDraw, paint: Paint) {
        combined.rewind()
        for (part in ink.parts) {
            val p = used[part] ?: cache[part] ?: buildPath(part)
            used[part] = p
            combined.addPath(p)
        }
        paint.color = ink.color.toInt()
        paint.blendMode = if (ink.multiply) BlendMode.MULTIPLY else null
        canvas.save()
        canvas.translate(ink.originX, ink.originY)
        canvas.scale(ink.scale, ink.scale)
        canvas.drawPath(combined, paint)
        canvas.restore()
    }

    fun endFrame() {
        val old = cache
        cache = used
        used = old.also { it.clear() }
    }

    private fun buildPath(polys: FloatArray): Path {
        val path = Path()
        if (polys.isEmpty()) return path
        val count = polys[0].toInt()
        var i = 1
        repeat(count) {
            if (i >= polys.size) return path
            val len = polys[i++].toInt()
            for (k in 0 until len) {
                if (i + 1 >= polys.size) return path
                if (k == 0) path.moveTo(polys[i], polys[i + 1]) else path.lineTo(polys[i], polys[i + 1])
                i += 2
            }
            path.close()
        }
        return path
    }
}
