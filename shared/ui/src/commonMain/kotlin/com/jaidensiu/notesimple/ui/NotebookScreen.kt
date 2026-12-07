package com.jaidensiu.notesimple.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.NoteAdd
import androidx.compose.material.icons.automirrored.rounded.Redo
import androidx.compose.material.icons.automirrored.rounded.RotateRight
import androidx.compose.material.icons.automirrored.rounded.Undo
import androidx.compose.material.icons.rounded.ArrowBackIosNew
import androidx.compose.material.icons.rounded.BorderColor
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Draw
import androidx.compose.material.icons.rounded.FitScreen
import androidx.compose.material.icons.rounded.Gesture
import androidx.compose.material.icons.rounded.IosShare
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.jaidensiu.notesimple.canvas.CanvasEngine
import com.jaidensiu.notesimple.canvas.SelectionInfo
import com.jaidensiu.notesimple.canvas.ToolKind
import com.jaidensiu.notesimple.canvas.ToolState
import com.jaidensiu.notesimple.notebook.NotebookUi
import com.jaidensiu.notesimple.notebook.NotebookViewModel
import dev.zacsweers.metrox.viewmodel.assistedMetroViewModel
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.delay
import kotlin.math.roundToInt
import kotlin.time.Duration.Companion.milliseconds

private val penColors = listOf(0xFF1F2937, 0xFF2563EB, 0xFFDC2626, 0xFF16A34A, 0xFF9333EA, 0xFFEA580C)
private val highlighterColors = listOf(0xFFFFE066, 0xFF9AE6B4, 0xFF90CDF4, 0xFFFBB6CE, 0xFFFBD38D)
private val penWidths = listOf(1.0f, 1.8f, 3.2f)
private val highlighterWidths = listOf(8f, 14f, 22f)
private val eraserSizes = listOf(6f, 10f, 20f)

// fixed chrome sizes: the canvas insets are computed from these
private val BarHeight = 48.dp
private val BarPad = 8.dp
private val ToolRowHeight = 52.dp
private val OptionsRowHeight = 44.dp
private val ToolsPad = 10.dp

@Composable
fun NotebookScreen(notebookId: String, onBack: () -> Unit, onSaving: (Deferred<String?>) -> Unit) {
    val vm = assistedMetroViewModel<NotebookViewModel, NotebookViewModel.Factory>(key = notebookId) {
        create(notebookId, onSaving)
    }
    val ui by vm.ui.collectAsStateWithLifecycle()
    val engine by vm.engine.collectAsStateWithLifecycle()
    val exported by vm.exported.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    val share = rememberFileSharer()
    var confirmDeletePage by remember { mutableStateOf(false) }
    val density = LocalDensity.current

    // The canvas runs full-bleed under the floating bars. Their heights are fixed, so the space they cover is known
    // during composition and reaches the engine before the canvas first lays out (measuring would land a frame
    // late and make the page jump).
    val safe = ChromeInsets.asPaddingValues()
    val showTools = engine != null && !ui.readOnly
    val topInset = with(density) { (safe.calculateTopPadding() + BarPad * 2 + BarHeight).toPx() }
    val bottomInset = with(density) {
        if (showTools) {
            (safe.calculateBottomPadding() + ToolsPad * 2 + ToolRowHeight + 8.dp + OptionsRowHeight).toPx()
        } else {
            safe.calculateBottomPadding().toPx()
        }
    }
    SideEffect { engine?.setInsets(topInset, bottomInset) }

    LaunchedEffect(ui.message) {
        ui.message?.let {
            snackbar.showSnackbar(it)
            vm.message(null)
        }
    }
    LaunchedEffect(exported) {
        exported?.let { r ->
            vm.consumeExport()
            share(r.path, "application/pdf")
            if (r.warnings.isNotEmpty()) snackbar.showSnackbar(exportWarning(r.warnings))
        }
    }
    // read here: theme colors aren't readable inside LaunchedEffect
    val canvasColor = NotesimpleTheme.colors.canvas
    LaunchedEffect(engine, canvasColor) { engine?.background = canvasColor.toArgb().toLong() and 0xFFFFFFFFL }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(NotesimpleTheme.colors.canvas),
    ) {
        val e = engine
        when {
            ui.error != null -> ErrorState(ui.error ?: "", onBack, Modifier.align(Alignment.Center))
            ui.loading || e == null -> CircularProgressIndicator(
                modifier = Modifier
                    .align(Alignment.Center)
                    .size(28.dp),
                color = NotesimpleTheme.colors.textSecondary,
                strokeWidth = 2.5.dp,
            )

            else -> CanvasView(e, Modifier.fillMaxSize())
        }

        if (e != null) SelectionActions(e, topInset, bottomInset)

        TopBar(
            ui = ui,
            engine = e,
            onBack = onBack,
            onUndo = vm::undo,
            onRedo = vm::redo,
            onExport = { vm.export() },
            onAddPage = vm::addPageAfterCurrent,
            onRotate = vm::rotateCurrentPage,
            onDeletePage = { confirmDeletePage = true },
            modifier = Modifier
                .align(Alignment.TopCenter)
                .windowInsetsPadding(ChromeInsets.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .padding(horizontal = 12.dp, vertical = BarPad),
        )

        // status line under the top bar: one-time notice, then the zoom level
        Column(
            modifier = Modifier
                .align(Alignment.TopCenter)
                .padding(
                    top = with(density) {
                        topInset.toDp()
                    },
                )
                .padding(horizontal = 16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val notice = rememberLast(ui.notice)
            AnimatedVisibility(
                visible = ui.notice != null,
                enter = fadeIn(tween(200)) + slideInVertically(Motion.standard()) { -it / 2 },
                exit = fadeOut(tween(160)) + slideOutVertically(Motion.standard()) { -it / 2 },
            ) { Notice(notice ?: "", vm::dismissNotice) }
            if (e != null) ZoomBadge(e)
        }

        if (showTools) {
            Tools(
                t = ui.tools,
                onChange = vm::setTools,
                canPaste = e?.canPaste?.collectAsState()?.value == true,
                onPaste = { e?.paste() },
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .windowInsetsPadding(ChromeInsets.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))
                    .padding(horizontal = 12.dp, vertical = ToolsPad),
            )
        }

        NotesimpleSnackbarHost(
            snackbar,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(
                    bottom = with(density) {
                        bottomInset.toDp()
                    },
                ),
        )
    }

    if (confirmDeletePage) {
        NotesimpleDialog(
            onDismiss = { confirmDeletePage = false },
            title = "Delete this page?",
            message = "You can undo this.",
            actions = {
                DialogAction("Cancel") { confirmDeletePage = false }
                DialogAction("Delete", destructive = true) {
                    confirmDeletePage = false
                    vm.deleteCurrentPage()
                }
            },
        )
    }
}

private fun exportWarning(w: List<String>): String = when {
    "signature_invalidated" in w -> "Exported. The original PDF's digital signature no longer applies."
    "rasterized" in w ->
        "Exported as page images: the PDF engine isn't available on this device, so text isn't selectable."

    w.any { it.startsWith("glyphs_missing") } -> "Exported. Some text characters aren't in the bundled font."
    else -> "Exported with warnings: ${w.joinToString()}"
}

@Composable
private fun TopBar(
    ui: NotebookUi,
    engine: CanvasEngine?,
    onBack: () -> Unit,
    onUndo: () -> Unit,
    onRedo: () -> Unit,
    onExport: () -> Unit,
    onAddPage: () -> Unit,
    onRotate: () -> Unit,
    onDeletePage: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var more by remember { mutableStateOf(false) }
    Row(
        modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier = Modifier
                .weight(1f, fill = false)
                .height(BarHeight)
                .floating(CircleShape)
                .padding(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconBtn(Icons.Rounded.ArrowBackIosNew, "Back to library", onClick = onBack)
            Column(Modifier.padding(start = 2.dp, end = 14.dp)) {
                Text(
                    ui.title.ifBlank {
                        "Untitled"
                    },
                    style = MaterialTheme.typography.titleSmall,
                    color = NotesimpleTheme.colors.text,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (ui.pageCount > 0) {
                    val page = engine?.currentPage?.collectAsState()?.value ?: 0
                    Text(
                        "Page ${page + 1} of ${ui.pageCount}",
                        style = MaterialTheme.typography.labelSmall,
                        color = NotesimpleTheme.colors.textSecondary,
                        maxLines = 1,
                    )
                }
            }
        }
        Spacer(Modifier.width(8.dp))
        Row(
            modifier = Modifier
                .height(BarHeight)
                .floating(CircleShape)
                .padding(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconBtn(Icons.AutoMirrored.Rounded.Undo, "Undo", enabled = ui.canUndo && !ui.readOnly, onClick = onUndo)
            IconBtn(Icons.AutoMirrored.Rounded.Redo, "Redo", enabled = ui.canRedo && !ui.readOnly, onClick = onRedo)
            if (ui.exporting) {
                Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator(
                        Modifier.size(18.dp),
                        color = NotesimpleTheme.colors.accent,
                        strokeWidth = 2.dp,
                    )
                }
            } else {
                IconBtn(Icons.Rounded.IosShare, "Export PDF", enabled = engine != null, onClick = onExport)
            }
            Box {
                IconBtn(Icons.Rounded.MoreHoriz, "More", onClick = { more = true })
                NotesimpleMenu(expanded = more, onDismiss = { more = false }) {
                    NotesimpleMenuItem(
                        "Add page after this one",
                        Icons.AutoMirrored.Rounded.NoteAdd,
                        enabled = !ui.readOnly,
                    ) {
                        more = false
                        onAddPage()
                    }
                    NotesimpleMenuItem("Rotate page", Icons.AutoMirrored.Rounded.RotateRight, enabled = !ui.readOnly) {
                        more = false
                        onRotate()
                    }
                    NotesimpleMenuItem("Fit width", Icons.Rounded.FitScreen, enabled = engine != null) {
                        more = false
                        engine?.resetZoom()
                    }
                    NotesimpleMenuDivider()
                    NotesimpleMenuItem(
                        "Delete page",
                        Icons.Rounded.DeleteOutline,
                        destructive = true,
                        enabled =
                        !ui.readOnly && ui.pageCount > 1,
                    ) {
                        more = false
                        onDeletePage()
                    }
                }
            }
        }
    }
}

@Composable
private fun ErrorState(message: String, onBack: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .padding(32.dp)
            .widthIn(max = 420.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            "This notebook couldn't be opened",
            style = MaterialTheme.typography.titleMedium,
            color = NotesimpleTheme.colors.text,
        )
        Spacer(Modifier.height(6.dp))
        Text(message, style = MaterialTheme.typography.bodyMedium, color = NotesimpleTheme.colors.textSecondary)
        Spacer(Modifier.height(18.dp))
        PillButton("Back to library", style = PillStyle.Primary, onClick = onBack)
    }
}

@Composable
private fun Notice(text: String, onDismiss: () -> Unit) {
    Row(
        modifier = Modifier
            .widthIn(max = 560.dp)
            .floating(RoundedCornerShape(25.dp))
            .padding(start = 16.dp, end = 6.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text,
            Modifier.weight(1f, fill = false),
            style = MaterialTheme.typography.bodyMedium,
            color = NotesimpleTheme.colors.text,
        )
        Spacer(Modifier.width(8.dp))
        PillButton("OK", style = PillStyle.Plain, onClick = onDismiss)
    }
}

@Composable
private fun ZoomBadge(engine: CanvasEngine) {
    val zoom by engine.zoomPercent.collectAsState()
    var visible by remember { mutableStateOf(false) }
    val seen = remember { intArrayOf(-1) } // skip the first value: no badge just for opening the notebook
    LaunchedEffect(zoom) {
        if (seen[0] == -1) {
            seen[0] = zoom
            return@LaunchedEffect
        }
        // shown while zooming, gone shortly after (restarts on every change, so it stays up mid-pinch)
        visible = true
        delay(1200.milliseconds)
        visible = false
    }
    AnimatedVisibility(
        visible = visible,
        enter = fadeIn(tween(120)) + scaleIn(Motion.standard(), initialScale = 0.9f),
        exit = fadeOut(tween(350)),
    ) {
        Text(
            "$zoom%",
            modifier = Modifier
                .clip(CircleShape)
                .background(NotesimpleTheme.colors.inverse)
                .pressable(label = "Fit width") {
                    engine.resetZoom()
                }
                .padding(horizontal = 12.dp, vertical = 5.dp),
            color = NotesimpleTheme.colors.onInverse,
            style = MaterialTheme.typography.labelMedium,
        )
    }
}

/** Tool row, with the active tool's options in a smaller pill above it (fits phones without sideways scrolling). */
@Composable
private fun Tools(
    t: ToolState,
    onChange: (ToolState) -> Unit,
    canPaste: Boolean,
    onPaste: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        // fixed width: sized to its widest child, hiding a wide options pill would re-center (shift) the tool row
        modifier = modifier
            .widthIn(max = 640.dp)
            .fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // tapping the active tool again hides or shows its options; other tools keep them as they are
        val pick = { kind: ToolKind ->
            onChange(if (kind == t.kind) t.copy(optionsOpen = !t.optionsOpen) else t.copy(kind = kind))
        }
        AnimatedVisibility(
            visible = t.optionsOpen,
            enter = slideInVertically(Motion.standard()) { it / 3 },
            exit = slideOutVertically(tween(120)) { it / 3 },
        ) {
            // the fade goes through floating() so the shadow fades with the pill instead of being clipped
            val alpha by transition.animateFloat(
                transitionSpec = { if (targetState == EnterExitState.Visible) tween(180) else tween(120) },
                label = "toolOptionsAlpha",
            ) { if (it == EnterExitState.Visible) 1f else 0f }
            // the options pill cross-fades its contents and springs to the new width when the tool changes
            AnimatedContent(
                targetState = t.kind,
                transitionSpec = {
                    val enter = fadeIn(tween(180, delayMillis = 60)) + slideInVertically(Motion.standard()) { it / 3 }
                    val size = SizeTransform(clip = false) { _, _ -> Motion.standard() }
                    enter togetherWith fadeOut(tween(90)) using size
                },
                modifier = Modifier
                    .height(OptionsRowHeight)
                    .floating(CircleShape, alpha = alpha),
                label = "toolOptions",
            ) { kind ->
                Row(
                    modifier = Modifier
                        .fillMaxHeight()
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(2.dp),
                ) { ToolOptions(kind, t, onChange, canPaste, onPaste) }
            }
        }
        Row(
            modifier = Modifier
                .height(ToolRowHeight)
                .floating(CircleShape)
                .padding(4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            IconBtn(Icons.Rounded.Draw, "Pen", selected = t.kind == ToolKind.Pen, size = 44.dp) {
                pick(ToolKind.Pen)
            }
            IconBtn(Icons.Rounded.BorderColor, "Highlighter", selected = t.kind == ToolKind.Highlighter, size = 44.dp) {
                pick(ToolKind.Highlighter)
            }
            IconBtn(EraserIcon, "Eraser", selected = t.kind == ToolKind.Eraser, size = 44.dp) {
                pick(ToolKind.Eraser)
            }
            IconBtn(Icons.Rounded.Gesture, "Lasso select", selected = t.kind == ToolKind.Lasso, size = 44.dp) {
                pick(ToolKind.Lasso)
            }
            VDivider()
            IconBtn(
                FingerDrawIcon,
                if (t.fingerDraws) "Finger draws. Tap so fingers scroll." else "Finger scrolls. Tap so fingers draw.",
                selected = t.fingerDraws,
                size = 44.dp,
            ) { onChange(t.copy(fingerDraws = !t.fingerDraws)) }
        }
    }
}

@Composable
private fun ToolOptions(
    kind: ToolKind,
    t: ToolState,
    onChange: (ToolState) -> Unit,
    canPaste: Boolean,
    onPaste: () -> Unit,
) {
    when (kind) {
        ToolKind.Pen -> {
            penColors.forEach { col ->
                Swatch(col, t.pen.color == col) { onChange(t.copy(pen = t.pen.copy(color = col))) }
            }
            VDivider()
            penWidths.forEach { w ->
                WidthDot(w, t.pen.width == w, 1f, t.pen.color) { onChange(t.copy(pen = t.pen.copy(width = w))) }
            }
        }

        ToolKind.Highlighter -> {
            highlighterColors.forEach { col ->
                Swatch(col, t.highlighter.color == col) {
                    onChange(t.copy(highlighter = t.highlighter.copy(color = col)))
                }
            }
            VDivider()
            highlighterWidths.forEach { w ->
                WidthDot(w, t.highlighter.width == w, 0.25f, t.highlighter.color) {
                    onChange(t.copy(highlighter = t.highlighter.copy(width = w)))
                }
            }
        }

        ToolKind.Eraser -> {
            val mode = if (t.pixelEraser) 1 else 0
            Segmented(listOf("Stroke", "Partial"), mode, Modifier.width(168.dp), radius = 18.dp) {
                onChange(t.copy(pixelEraser = it == 1))
            }
            VDivider()
            eraserSizes.forEach { s ->
                WidthDot(s, t.eraserSize == s, 0.35f, null) { onChange(t.copy(eraserSize = s)) }
            }
        }

        ToolKind.Lasso -> {
            IconBtn(LassoLoopIcon, "Outline with the loop", selected = !t.lassoBox, size = 36.dp) {
                onChange(t.copy(lassoBox = false))
            }
            IconBtn(LassoBoxIcon, "Outline with a box", selected = t.lassoBox, size = 36.dp) {
                onChange(t.copy(lassoBox = true))
            }
            VDivider()
            IconBtn(Icons.Rounded.ContentPaste, "Paste", enabled = canPaste, size = 36.dp, onClick = onPaste)
        }
    }
}

@Composable
private fun Swatch(color: Long, selected: Boolean, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .size(36.dp)
            .pressable(label = "Color", onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        if (selected) {
            Box(
                modifier = Modifier
                    .size(32.dp)
                    .border(2.dp, NotesimpleTheme.colors.accent, CircleShape),
            )
        }
        Box(
            modifier = Modifier
                .size(24.dp)
                .clip(CircleShape)
                .background(Color(color))
                .border(0.5.dp, NotesimpleTheme.colors.hairline, CircleShape),
        )
    }
}

@Composable
private fun WidthDot(width: Float, selected: Boolean, visualScale: Float, color: Long?, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .size(36.dp)
            .clip(CircleShape)
            .background(if (selected) NotesimpleTheme.colors.accentSoft else Color.Transparent)
            .pressable(label = "Size", onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        val d = (width * 2.2f * visualScale + 3f).coerceAtMost(22f)
        Box(
            modifier = Modifier
                .size(d.dp)
                .clip(CircleShape)
                .background(color?.let { Color(it) } ?: NotesimpleTheme.colors.text),
        )
    }
}

/** Floats next to the selection: centered above it, or below when there's no room, always on screen. */
@Composable
private fun SelectionActions(engine: CanvasEngine, topInset: Float, bottomInset: Float) {
    val sel by engine.selection.collectAsState()
    val s: SelectionInfo = rememberLast(sel) ?: return
    AnimatedVisibility(visible = sel != null, enter = fadeIn(tween(160)), exit = fadeOut(tween(120))) {
        Row(
            modifier = Modifier
                .layout { measurable, constraints ->
                    val p = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0))
                    val gap = 12.dp.roundToPx()
                    val w = constraints.maxWidth
                    val h = constraints.maxHeight
                    val x = ((s.left + s.right) / 2 - p.width / 2f).roundToInt().coerceIn(
                        gap,
                        (w - p.width - gap).coerceAtLeast(gap),
                    )
                    val above = s.top.roundToInt() - gap - p.height
                    val y = if (above >=
                        topInset
                    ) {
                        above
                    } else {
                        (s.bottom.roundToInt() + gap).coerceAtMost(
                            (h - bottomInset - p.height).roundToInt(),
                        ).coerceAtLeast(topInset.roundToInt())
                    }
                    layout(w, h) { p.place(x, y) }
                }
                .floating(CircleShape)
                .padding(2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconBtn(Icons.Rounded.ContentCopy, "Copy selection") { engine.copySelection() }
            IconBtn(Icons.Rounded.DeleteOutline, "Delete selection", tint = NotesimpleTheme.colors.danger) {
                engine.deleteSelection()
            }
            VDivider()
            PillButton("Done", Modifier.height(40.dp), style = PillStyle.Plain) { engine.clearSelection() }
        }
    }
}
