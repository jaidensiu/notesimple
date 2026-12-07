package com.jaidensiu.notesimple.ui

import com.jaidensiu.notesimple.canvas.CanvasEngine
import com.jaidensiu.notesimple.canvas.CanvasHost
import com.jaidensiu.notesimple.canvas.Frame
import com.jaidensiu.notesimple.canvas.PointerAction
import com.jaidensiu.notesimple.canvas.PointerKind
import com.jaidensiu.notesimple.core.PlatformImage
import kotlinx.cinterop.BetaInteropApi
import kotlinx.cinterop.CValue
import kotlinx.cinterop.ObjCAction
import kotlinx.cinterop.useContents
import platform.CoreFoundation.CFRetain
import platform.CoreGraphics.CGPathAddLineToPoint
import platform.CoreGraphics.CGPathCloseSubpath
import platform.CoreGraphics.CGPathCreateMutable
import platform.CoreGraphics.CGPathMoveToPoint
import platform.CoreGraphics.CGPathRelease
import platform.CoreGraphics.CGRectMake
import platform.Foundation.CFBridgingRelease
import platform.Foundation.NSRunLoop
import platform.Foundation.NSRunLoopCommonModes
import platform.Foundation.NSSelectorFromString
import platform.QuartzCore.CADisplayLink
import platform.QuartzCore.CAFrameRateRangeMake
import platform.QuartzCore.CALayer
import platform.QuartzCore.CAShapeLayer
import platform.QuartzCore.CATransaction
import platform.QuartzCore.kCAFillRuleNonZero
import platform.UIKit.UIColor
import platform.UIKit.UIEvent
import platform.UIKit.UIScreen
import platform.UIKit.UITouch
import platform.UIKit.UITouchTypeIndirect
import platform.UIKit.UITouchTypeIndirectPointer
import platform.UIKit.UITouchTypePencil
import platform.UIKit.UIView
import platform.darwin.NSObject

/** Display-link trampoline: CADisplayLink needs an Objective-C target/selector. */
private class LinkTarget(private val tick: () -> Unit) : NSObject() {
    @OptIn(BetaInteropApi::class)
    @ObjCAction
    fun onTick(link: CADisplayLink) = tick()
}

/**
 * Native UIKit ink surface. Touches (with Apple Pencil coalesced + predicted samples) go to the shared engine;
 * frames are composited as CALayers: one layer per tile, CAShapeLayers for ink and overlays.
 * The engine works in physical pixels, so view points are multiplied by the screen scale.
 */
class InkCanvasUIView(private val engine: CanvasEngine) : UIView(frame = CGRectMake(0.0, 0.0, 0.0, 0.0)) {
    // a UIView subclass can't also implement a Kotlin interface
    private val host = object : CanvasHost {
        override fun requestRender() = this@InkCanvasUIView.requestFrame()
        override fun startAnimation() = this@InkCanvasUIView.startAnimating()
    }
    private val ids = HashMap<UITouch, Int>()
    private var nextId = 1
    private var needsFrame = true
    private var animating = false
    private val t0 = platform.Foundation.NSProcessInfo.processInfo.systemUptime
    private val link: CADisplayLink = CADisplayLink.displayLinkWithTarget(
        LinkTarget {
            tick()
        },
        NSSelectorFromString("onTick:"),
    )

    private val pageLayers = HashMap<String, CALayer>()
    private val tileLayers = HashMap<String, CALayer>()
    private val tileImages = HashMap<String, PlatformImage>()
    private var lastBackground = 0L
    private val inkLayers = ArrayList<CAShapeLayer>()
    private val floatingLayer = CALayer().also {
        it.hidden = true
        layer.addSublayer(it)
    }
    private var floatingImage: PlatformImage? = null
    private val lassoLayer = overlay(dashed = true)
    private val selectionLayer = overlay(dashed = true)
    private val cursorLayer = overlay(dashed = false)

    init {
        // A UIView that doesn't draw itself keeps contentScaleFactor at 1, which made the engine work in points:
        // tiles and ink rendered at 1x on Retina. Use the screen's real scale.
        applyScale(UIScreen.mainScreen.scale)
        multipleTouchEnabled = true
        backgroundColor = UIColor.colorWithRed(0.898, green = 0.906, blue = 0.922, alpha = 1.0)
        link.paused = true
        // without this, display links stay at 60 Hz on 120 Hz iPads and panning judders
        link.preferredFrameRateRange = CAFrameRateRangeMake(60f, 120f, 120f)
        link.addToRunLoop(NSRunLoop.mainRunLoop, NSRunLoopCommonModes)
        engine.host = host
    }

    private fun overlay(dashed: Boolean) = CAShapeLayer().apply {
        fillColor = null
        strokeColor = UIColor.colorWithRed(0.18, green = 0.36, blue = 0.92, alpha = 1.0).CGColor
        lineWidth = 1.5
        if (dashed) lineDashPattern = listOf(6, 4)
        zPosition = 1_000_000.0
        contentsScale = this@InkCanvasUIView.contentScaleFactor
    }.also { layer.addSublayer(it) }

    private val scale get() = contentScaleFactor

    private fun requestFrame() {
        needsFrame = true
        link.paused = false
    }

    private fun startAnimating() {
        animating = true
        link.paused = false
    }

    private fun tick() {
        if (animating) animating = engine.animate((link.targetTimestamp * 1000).toLong())
        if (needsFrame) {
            needsFrame = false
            render(engine.frame())
        }
        if (!animating && !needsFrame) link.paused = true
    }

    override fun didMoveToWindow() {
        super.didMoveToWindow()
        window?.screen?.scale?.let { if (it != contentScaleFactor) applyScale(it) }
    }

    private fun applyScale(s: Double) {
        contentScaleFactor = s
        for (l in listOf(lassoLayer, selectionLayer, cursorLayer) + inkLayers) l.contentsScale = s
        setNeedsLayout() // re-sends the size in pixels at the new scale
        requestFrame()
    }

    override fun layoutSubviews() {
        super.layoutSubviews()
        bounds.useContents {
            engine.setViewSize((size.width * scale).toFloat(), (size.height * scale).toFloat(), scale.toFloat())
        }
    }

    /** Breaks the display-link retain cycle; called when Compose releases the view. */
    fun dispose() {
        link.invalidate()
        if (engine.host === host) engine.host = null
    }

    // ------------------------------------------------------------ touches
    private fun kindOf(t: UITouch) = when (t.type) {
        UITouchTypePencil -> PointerKind.Stylus
        UITouchTypeIndirectPointer, UITouchTypeIndirect -> PointerKind.Mouse
        else -> PointerKind.Finger
    }

    private fun samplesOf(list: List<UITouch>): FloatArray {
        val out = FloatArray(list.size * 4)
        list.forEachIndexed { i, t ->
            t.preciseLocationInView(this).useContents {
                out[i * 4] = (x * scale).toFloat()
                out[i * 4 + 1] = (y * scale).toFloat()
            }
            val maxF = t.maximumPossibleForce
            out[i * 4 + 2] = if (t.type == UITouchTypePencil && maxF > 0) (t.force / maxF).toFloat() else 0.5f
            out[i * 4 + 3] = ((t.timestamp - t0) * 1000).toFloat()
        }
        return out
    }

    private fun handle(touches: Set<*>, event: UIEvent?, action: PointerAction) {
        for (any in touches) {
            val t = any as? UITouch ?: continue
            val id = if (action == PointerAction.Down) nextId++.also { ids[t] = it } else ids[t] ?: continue
            val kind = kindOf(t)
            if (action == PointerAction.Move) {
                @Suppress("UNCHECKED_CAST")
                val coalesced =
                    (event?.coalescedTouchesForTouch(t) as? List<UITouch>)?.takeIf { it.isNotEmpty() } ?: listOf(t)

                @Suppress("UNCHECKED_CAST")
                val predicted = (event?.predictedTouchesForTouch(t) as? List<UITouch>)?.takeIf { it.isNotEmpty() }
                engine.pointer(id, action, kind, samplesOf(coalesced), predicted?.let { samplesOf(it) })
            } else {
                engine.pointer(id, action, kind, samplesOf(listOf(t)))
            }
            if (action == PointerAction.Up || action == PointerAction.Cancel) ids.remove(t)
        }
    }

    override fun touchesBegan(touches: Set<*>, withEvent: UIEvent?) = handle(touches, withEvent, PointerAction.Down)
    override fun touchesMoved(touches: Set<*>, withEvent: UIEvent?) = handle(touches, withEvent, PointerAction.Move)
    override fun touchesEnded(touches: Set<*>, withEvent: UIEvent?) = handle(touches, withEvent, PointerAction.Up)
    override fun touchesCancelled(touches: Set<*>, withEvent: UIEvent?) =
        handle(touches, withEvent, PointerAction.Cancel)

    // ------------------------------------------------------------ drawing
    private fun color(argb: Long) = UIColor.colorWithRed(
        ((argb shr 16) and 0xFF) / 255.0,
        green = ((argb shr 8) and 0xFF) / 255.0,
        blue = (argb and 0xFF) / 255.0,
        alpha = ((argb shr 24) and 0xFF) / 255.0,
    )

    private fun rect(l: Float, t: Float, r: Float, b: Float): CValue<platform.CoreGraphics.CGRect> = CGRectMake(
        l / scale,
        t / scale,
        (r - l) / scale,
        (b - t) / scale,
    )

    private fun render(f: Frame) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if (f.background != lastBackground) {
            backgroundColor = color(f.background)
            lastBackground = f.background
        }
        var z = 0.0
        val livePages = HashSet<String>()
        val liveTiles = HashSet<String>()
        for (p in f.pages) {
            livePages += p.id
            val pl = pageLayers.getOrPut(p.id) {
                CALayer().apply {
                    shadowOpacity = 0.12f
                    shadowRadius = 2.0
                    layer.addSublayer(this)
                }
            }
            pl.frame = rect(p.left, p.top, p.right, p.bottom)
            pl.backgroundColor = color(p.paper).CGColor
            pl.zPosition = z++
            for (t in p.tiles) {
                liveTiles += t.key
                val tl = tileLayers.getOrPut(t.key) { CALayer().also { layer.addSublayer(it) } }
                if (tileImages[t.key] !== t.image) {
                    // a CGImageRef must be bridged to an ObjC object; assigning the raw pointer draws nothing
                    tl.contents = t.image.image?.let { CFBridgingRelease(CFRetain(it)) }
                    tileImages[t.key] = t.image
                }
                tl.frame = rect(t.left, t.top, t.right, t.bottom)
                tl.zPosition = z++
            }
        }
        pageLayers.keys.filter { it !in livePages }.forEach { pageLayers.remove(it)?.removeFromSuperlayer() }
        tileLayers.keys.filter { it !in liveTiles }.forEach {
            tileLayers.remove(it)?.removeFromSuperlayer()
            tileImages.remove(it)
        }

        // the selection being dragged: above the pages, below ink
        val fl = f.floating
        floatingLayer.hidden = fl == null
        if (fl != null) {
            if (floatingImage !== fl.image) {
                floatingLayer.contents = fl.image.image?.let { CFBridgingRelease(CFRetain(it)) }
                floatingImage = fl.image
            }
            floatingLayer.frame = rect(fl.left, fl.top, fl.right, fl.bottom)
            floatingLayer.zPosition = z++
        } else if (floatingImage != null) {
            floatingLayer.contents = null
            floatingImage = null
        }

        // ink (pending strokes, then the wet one on top): reuse shape layers in order
        val inks = f.wet?.let { f.inks + it } ?: f.inks
        while (inkLayers.size < inks.size) {
            inkLayers += CAShapeLayer().apply {
                fillRule = kCAFillRuleNonZero
                contentsScale = scale
                layer.addSublayer(this)
            }
        }
        for ((i, ink) in inks.withIndex()) {
            val sl = inkLayers[i]
            sl.hidden = false
            sl.fillColor = color(ink.color).CGColor
            // set only on change: reassigning the filter every frame re-creates its render pass and flickers
            if ((sl.compositingFilter != null) != ink.multiply) {
                sl.compositingFilter = if (ink.multiply) "multiplyBlendMode" else null
            }
            sl.zPosition = z++
            setPath(sl, ink.parts, ink.originX, ink.originY, ink.scale)
        }
        for (i in inks.size until inkLayers.size) inkLayers[i].hidden = true

        lassoLayer.hidden = f.lasso == null
        f.lasso?.let { pts -> setPolyline(lassoLayer, pts) }
        selectionLayer.hidden = f.selection == null
        f.selection?.let { s ->
            setPolyline(selectionLayer, s)
        }
        cursorLayer.hidden = f.cursor == null
        f.cursor?.let { c ->
            val n = 32
            val pts = FloatArray((n + 1) * 2) { k ->
                val a = (k / 2) * 2 * kotlin.math.PI / n
                if (k % 2 ==
                    0
                ) {
                    c[0] + c[2] * kotlin.math.cos(a).toFloat()
                } else {
                    c[1] + c[2] * kotlin.math.sin(a).toFloat()
                }
            }
            setPolyline(cursorLayer, pts)
        }
        CATransaction.commit()
    }

    /** All parts go into one path so the non-zero fill unions them (no double-dark overlaps for highlighters). */
    private fun setPath(sl: CAShapeLayer, parts: List<FloatArray>, ox: Float, oy: Float, s: Float) {
        val k = s / scale
        val path = CGPathCreateMutable()
        for (polys in parts) {
            if (polys.isEmpty()) continue
            val count = polys[0].toInt()
            var i = 1
            loop@ for (c in 0 until count) {
                if (i >= polys.size) break
                val len = polys[i++].toInt()
                for (j in 0 until len) {
                    if (i + 1 >= polys.size) break@loop
                    val x = ox / scale + polys[i] * k
                    val y = oy / scale + polys[i + 1] * k
                    if (j == 0) CGPathMoveToPoint(path, null, x, y) else CGPathAddLineToPoint(path, null, x, y)
                    i += 2
                }
                CGPathCloseSubpath(path)
            }
        }
        sl.path = path
        CGPathRelease(path)
    }

    private fun setPolyline(sl: CAShapeLayer, pts: FloatArray) {
        val path = CGPathCreateMutable()
        var i = 0
        while (i + 1 < pts.size) {
            val x = pts[i] / scale
            val y = pts[i + 1] / scale
            if (i == 0) CGPathMoveToPoint(path, null, x, y) else CGPathAddLineToPoint(path, null, x, y)
            i += 2
        }
        sl.path = path
        CGPathRelease(path)
    }
}
