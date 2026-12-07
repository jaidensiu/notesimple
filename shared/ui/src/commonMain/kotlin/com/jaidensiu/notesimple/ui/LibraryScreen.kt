package com.jaidensiu.notesimple.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.NoteAdd
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.DriveFileRenameOutline
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material.icons.rounded.PictureAsPdf
import androidx.compose.material.icons.rounded.Restore
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material.icons.rounded.StarOutline
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.jaidensiu.notesimple.core.NotebookEntry
import com.jaidensiu.notesimple.core.Template
import com.jaidensiu.notesimple.library.LibraryEvent
import com.jaidensiu.notesimple.library.LibraryFilter
import com.jaidensiu.notesimple.library.LibraryUiState
import com.jaidensiu.notesimple.library.LibraryViewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.withContext
import org.jetbrains.compose.resources.ExperimentalResourceApi
import org.jetbrains.compose.resources.decodeToImageBitmap

@Composable
fun LibraryScreen(vm: LibraryViewModel, onOpen: (String) -> Unit) {
    val state by vm.state.collectAsStateWithLifecycle()
    val events by vm.events.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    var showNew by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<NotebookEntry?>(null) }
    var dialogEvent by remember { mutableStateOf<LibraryEvent?>(null) }
    var confirmEmptyTrash by remember { mutableStateOf(false) }

    val pickPdf = rememberPdfPicker(
        onPicked = { files ->
            files.forEachIndexed { i, f ->
                vm.importPdf(
                    f.path,
                    f.name.removeSuffix(".pdf"),
                    open =
                    files.size == 1 && i == 0,
                )
            }
        },
        onError = { dialogEvent = LibraryEvent.Message(it) },
    )

    LaunchedEffect(events) {
        for (e in events) {
            vm.consume(e)
            when (e) {
                is LibraryEvent.Opened -> onOpen(e.id)
                is LibraryEvent.Message -> snackbar.showSnackbar(e.text)
                else -> dialogEvent = e
            }
        }
    }
    val gestureBottom = LibraryBottomGestureInsets.asPaddingValues().calculateBottomPadding()
    val safe = ChromeInsets.asPaddingValues()
    val dir = LocalLayoutDirection.current
    val inTrash = state.filter == LibraryFilter.Trash
    val notebooks = state.visible
    val isEmpty = !state.loading && notebooks.isEmpty()
    val gridPadding = PaddingValues(
        start = safe.calculateStartPadding(dir) + 20.dp,
        end = safe.calculateEndPadding(dir) + 20.dp,
        top = safe.calculateTopPadding() + 12.dp,
        bottom = safe.calculateBottomPadding() + 32.dp,
    )
    val rowSpacing = 26.dp

    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .background(NotesimpleTheme.colors.bg),
    ) {
        val contentHeight = maxHeight - gridPadding.calculateTopPadding() - gridPadding.calculateBottomPadding()
        LazyVerticalGrid(
            columns = GridCells.Adaptive(150.dp),
            modifier = Modifier.fillMaxSize(),
            contentPadding = gridPadding,
            horizontalArrangement = Arrangement.spacedBy(18.dp),
            verticalArrangement = Arrangement.spacedBy(rowSpacing),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }, contentType = "header") {
                Column(Modifier.heightIn(min = if (isEmpty) contentHeight.coerceAtLeast(0.dp) else 0.dp)) {
                    Column(verticalArrangement = Arrangement.spacedBy(rowSpacing)) {
                        Header(
                            state = state,
                            onQuery = vm::setQuery,
                            onFilter = vm::setFilter,
                            onNew = { showNew = true },
                            onImport = pickPdf,
                            onEmptyTrash = { confirmEmptyTrash = true },
                        )
                        if (!state.pdfAvailable) {
                            Banner(
                                "The PDF engine didn't load. Notebooks work, but PDFs can't be opened or imported.",
                            )
                        }
                        state.fatal?.let { Banner("The library couldn't be opened: $it") }
                    }
                    if (isEmpty) {
                        Spacer(Modifier.weight(1f))
                        EmptyState(state.filter, state.query, onNew = { showNew = true })
                        Spacer(Modifier.weight(1f))
                    }
                }
            }
            if (state.loading) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(240.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        CircularProgressIndicator(
                            Modifier.size(28.dp),
                            color = NotesimpleTheme.colors.textSecondary,
                            strokeWidth = 2.5.dp,
                        )
                    }
                }
            } else {
                items(notebooks, key = { it.id }) { nb ->
                    NotebookCard(
                        modifier = Modifier.animateItem(), // cards fade and glide when filtered, added or trashed
                        nb = nb,
                        vm = vm,
                        inTrash = inTrash,
                        saving = nb.id in state.savingNotebooks,
                        onOpen = { if (nb.broken == null && nb.trashed == null) onOpen(nb.id) },
                        onRename = { renaming = nb },
                    )
                }
            }
        }
        if (gestureBottom > 0.dp) {
            // Let cards draw behind the Home indicator while reserving touches that start there.
            Spacer(
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .height(gestureBottom)
                    .pointerInput(Unit) { awaitCancellation() },
            )
        }
        NotesimpleSnackbarHost(
            snackbar,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .windowInsetsPadding(ChromeInsets)
                .padding(bottom = 16.dp),
        )

        val busy = rememberLast(state.busy)
        AnimatedVisibility(visible = state.busy != null, enter = fadeIn(tween(180)), exit = fadeOut(tween(220))) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(NotesimpleTheme.colors.scrim)
                    .pointerInput(Unit) {
                        awaitPointerEventScope { while (true) awaitPointerEvent() }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Row(
                    modifier = Modifier
                        .floating(RoundedCornerShape(18.dp))
                        .padding(horizontal = 22.dp, vertical = 18.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(
                        Modifier.size(22.dp),
                        color = NotesimpleTheme.colors.accent,
                        strokeWidth = 2.5.dp,
                    )
                    Spacer(Modifier.width(14.dp))
                    Text(busy ?: "", style = MaterialTheme.typography.bodyLarge, color = NotesimpleTheme.colors.text)
                }
            }
        }
    }

    if (showNew) {
        NewNotebookDialog(onDismiss = { showNew = false }) { title, template, w, h ->
            showNew = false
            vm.create(title, template, w, h)
        }
    }
    renaming?.let { nb ->
        TextPromptDialog("Rename notebook", nb.title, "Rename", onDismiss = { renaming = null }) {
            vm.rename(nb.id, it)
            renaming = null
        }
    }
    if (confirmEmptyTrash) {
        NotesimpleDialog(
            onDismiss = { confirmEmptyTrash = false },
            title = "Empty trash?",
            message = "Everything in the trash will be deleted for good. This can't be undone.",
            actions = {
                DialogAction("Cancel") { confirmEmptyTrash = false }
                DialogAction("Delete all", destructive = true) {
                    confirmEmptyTrash = false
                    vm.emptyTrash()
                }
            },
        )
    }
    when (val e = dialogEvent) {
        is LibraryEvent.Duplicate -> NotesimpleDialog(
            onDismiss = { dialogEvent = null },
            title = "Already in your library",
            message = "This PDF was imported before. Import another copy?",
            actions = {
                DialogAction("Cancel") { dialogEvent = null }
                DialogAction("Import copy", primary = true) {
                    dialogEvent = null
                    vm.importPdf(e.path, e.title, allowDuplicate = true)
                }
            },
        )

        is LibraryEvent.NeedsPassword -> TextPromptDialog(
            title = if (e.retry) "Wrong password. Try again." else "This PDF is password protected",
            initial = "",
            confirm = "Unlock",
            password = true,
            onDismiss = { dialogEvent = null },
        ) { pw ->
            dialogEvent = null
            vm.importPdf(e.path, e.title, password = pw)
        }

        is LibraryEvent.Message -> NotesimpleDialog(
            onDismiss = { dialogEvent = null },
            title = "Something went wrong",
            message = e.text,
            actions = { DialogAction("OK", primary = true) { dialogEvent = null } },
        )

        else -> {}
    }
}

@Composable
private fun Header(
    state: LibraryUiState,
    onQuery: (String) -> Unit,
    onFilter: (LibraryFilter) -> Unit,
    onNew: () -> Unit,
    onImport: () -> Unit,
    onEmptyTrash: () -> Unit,
) {
    val actionSize = 40.dp
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 8.dp)
                .heightIn(min = actionSize),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                when (state.filter) {
                    LibraryFilter.All -> "Library"
                    LibraryFilter.Favorites -> "Favorites"
                    LibraryFilter.Trash -> "Trash"
                },
                style = MaterialTheme.typography.displaySmall,
                color = NotesimpleTheme.colors.text,
                modifier = Modifier.weight(1f),
            )
            if (state.filter != LibraryFilter.Trash) {
                IconBtn(
                    Icons.Rounded.PictureAsPdf,
                    "Import PDF",
                    enabled = state.pdfAvailable,
                    size = actionSize,
                    onClick = onImport,
                )
                Spacer(Modifier.width(6.dp))
                PillButton("New", icon = Icons.Rounded.Add, style = PillStyle.Primary, onClick = onNew)
            }
        }
        val query = rememberTextFieldState(state.query)
        LaunchedEffect(query) { snapshotFlow { query.text.toString() }.collect { onQuery(it) } }
        SearchField(query, placeholder = "Search notebooks", modifier = Modifier.fillMaxWidth())
        Segmented(
            options = listOf("All", "Favorites", "Trash"),
            selected = state.filter.ordinal,
            modifier = Modifier.fillMaxWidth(),
        ) { onFilter(LibraryFilter.entries[it]) }
        if (state.filter == LibraryFilter.Trash && state.visible.isNotEmpty()) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "Notebooks are deleted after 30 days in the trash.",
                    style = MaterialTheme.typography.bodySmall,
                    color = NotesimpleTheme.colors.textSecondary,
                    modifier = Modifier.weight(1f),
                )
                PillButton("Empty trash", style = PillStyle.Danger, onClick = onEmptyTrash)
            }
        }
    }
}

@Composable
private fun Banner(text: String) {
    Text(
        text,
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(NotesimpleTheme.colors.danger.copy(alpha = 0.12f))
            .padding(14.dp),
        color = NotesimpleTheme.colors.danger,
        style = MaterialTheme.typography.bodyMedium,
    )
}

@Composable
private fun EmptyState(filter: LibraryFilter, query: String, onNew: () -> Unit) {
    val (title, body) = when {
        query.isNotBlank() -> "No results" to "Nothing matches “$query”."
        filter == LibraryFilter.Trash -> "Trash is empty" to "Notebooks you delete stay here for 30 days."
        filter == LibraryFilter.Favorites -> "No favorites yet" to "Tap a notebook’s star in All to keep it here."
        else -> "Start writing" to "Create a notebook, or import a PDF to annotate."
    }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(
            modifier = Modifier
                .size(72.dp)
                .clip(CircleShape)
                .background(NotesimpleTheme.colors.fill),
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Rounded.Description, null, Modifier.size(32.dp), tint = NotesimpleTheme.colors.textSecondary)
        }
        Spacer(Modifier.height(16.dp))
        Text(title, style = MaterialTheme.typography.titleMedium, color = NotesimpleTheme.colors.text)
        Spacer(Modifier.height(4.dp))
        Text(
            body,
            style = MaterialTheme.typography.bodyMedium,
            color = NotesimpleTheme.colors.textSecondary,
            textAlign = TextAlign.Center,
        )
        if (filter == LibraryFilter.All && query.isBlank()) {
            Spacer(Modifier.height(20.dp))
            PillButton(
                "New notebook",
                icon = Icons.AutoMirrored.Rounded.NoteAdd,
                style = PillStyle.Primary,
                onClick = onNew,
            )
        }
    }
}

@OptIn(ExperimentalResourceApi::class)
@Composable
private fun NotebookCard(
    nb: NotebookEntry,
    vm: LibraryViewModel,
    inTrash: Boolean,
    saving: Boolean,
    onOpen: () -> Unit,
    onRename: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var menu by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    val coverKey = "${nb.revision}-${nb.modified}"
    var cover by remember(nb.id, coverKey) { mutableStateOf(Covers[nb.id]) }
    var previewFailed by remember(nb.id, coverKey) { mutableStateOf(false) }
    val loadingPreview = nb.broken == null && !previewFailed && cover?.key != coverKey
    LaunchedEffect(nb.id, coverKey, saving, nb.broken) {
        if (saving || !loadingPreview) return@LaunchedEffect
        val image = try {
            vm.thumbnail(nb, 360)?.let { png -> withContext(Dispatchers.Default) { png.decodeToImageBitmap() } }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            null
        }
        if (image == null) {
            previewFailed = true
        } else {
            cover = CachedCover(coverKey, image).also { Covers.put(nb.id, it) }
        }
    }
    val shape = RoundedCornerShape(12.dp)
    Column(modifier) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .aspectRatio(0.75f)
                .shadow(
                    6.dp,
                    shape,
                    ambientColor = Color.Black.copy(alpha = 0.06f),
                    spotColor = Color.Black.copy(alpha = 0.14f),
                )
                .clip(shape)
                .background(Color.White) // paper stays white in dark mode
                .border(0.5.dp, NotesimpleTheme.colors.hairline, shape),
        ) {
            val t = cover?.image
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .pressable(
                        enabled = !saving,
                        label = "Open ${nb.title}",
                        pressScale = 0.97f,
                        onLongClick = { menu = true },
                        onClick = onOpen,
                    ),
                contentAlignment = Alignment.Center,
            ) {
                // Cached covers show at once. The first loaded cover fades in.
                val coverAlpha by animateFloatAsState(if (t != null) 1f else 0f, tween(220))
                when {
                    nb.broken != null -> Text(
                        "Can't be opened",
                        color = NotesimpleTheme.colors.danger,
                        style = MaterialTheme.typography.labelMedium,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(12.dp),
                    )

                    t != null -> Image(
                        t,
                        null,
                        modifier = Modifier
                            .fillMaxSize()
                            .graphicsLayer {
                                alpha = coverAlpha
                            },
                        contentScale = ContentScale.Fit,
                    )
                }
            }
            if (saving || loadingPreview) {
                LinearProgressIndicator(
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .semantics { contentDescription = "Updating notebook preview" },
                    color = NotesimpleTheme.colors.accent,
                    trackColor = NotesimpleTheme.colors.fill,
                )
            } else if (previewFailed && nb.broken == null) {
                Text(
                    if (t == null) "Preview unavailable" else "Couldn't update preview",
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .background(NotesimpleTheme.colors.surface)
                        .padding(6.dp),
                    color = NotesimpleTheme.colors.textSecondary,
                    style = MaterialTheme.typography.labelMedium,
                )
            }
            if (!inTrash) {
                IconBtn(
                    icon = if (nb.favorite) Icons.Rounded.Star else Icons.Rounded.StarOutline,
                    label = if (nb.favorite) "Remove ${nb.title} from favorites" else "Add ${nb.title} to favorites",
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(4.dp)
                        .background(Color(0xE6FFFFFF), CircleShape),
                    enabled = !saving,
                    tint = if (nb.favorite) Color(0xFF9E6D00) else Color(0xFF59554E),
                    size = 48.dp,
                ) { vm.setFavorite(nb.id, !nb.favorite) }
            }
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 10.dp),
        ) {
            Column(
                modifier = Modifier
                    .weight(1f)
                    .padding(top = 2.dp),
            ) {
                Text(
                    nb.title.ifBlank {
                        "Untitled"
                    },
                    style = MaterialTheme.typography.titleSmall,
                    color = NotesimpleTheme.colors.text,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    if (nb.broken != null) "Damaged" else "${nb.pageCount} page${if (nb.pageCount == 1) "" else "s"}",
                    style = MaterialTheme.typography.bodySmall,
                    color = NotesimpleTheme.colors.textSecondary,
                )
            }
            Box {
                IconBtn(
                    Icons.Rounded.MoreHoriz,
                    "Options for ${nb.title}",
                    size = 32.dp,
                    enabled = !saving,
                    tint = NotesimpleTheme.colors.textSecondary,
                ) {
                    menu =
                        true
                }
                NotesimpleMenu(expanded = menu, onDismiss = { menu = false }) {
                    if (inTrash) {
                        NotesimpleMenuItem("Restore", Icons.Rounded.Restore) {
                            menu = false
                            vm.restore(listOf(nb.id))
                        }
                        NotesimpleMenuDivider()
                        NotesimpleMenuItem("Delete forever", Icons.Rounded.DeleteOutline, destructive = true) {
                            menu = false
                            confirmDelete = true
                        }
                    } else {
                        NotesimpleMenuItem("Rename", Icons.Rounded.DriveFileRenameOutline) {
                            menu = false
                            onRename()
                        }
                        NotesimpleMenuItem("Duplicate", Icons.Rounded.ContentCopy) {
                            menu = false
                            vm.duplicate(nb.id)
                        }
                        NotesimpleMenuDivider()
                        NotesimpleMenuItem("Move to trash", Icons.Rounded.DeleteOutline, destructive = true) {
                            menu = false
                            vm.trash(listOf(nb.id))
                        }
                    }
                }
            }
        }
    }
    if (confirmDelete) {
        NotesimpleDialog(
            onDismiss = { confirmDelete = false },
            title = "Delete “${nb.title}” forever?",
            message = "This can't be undone.",
            actions = {
                DialogAction("Cancel") { confirmDelete = false }
                DialogAction("Delete", destructive = true) {
                    confirmDelete = false
                    vm.purge(listOf(nb.id))
                }
            },
        )
    }
}

/** Decoded covers outlive the screen, so coming back to the library doesn't flash spinners. Main thread only. */
private object Covers {
    private val map = LinkedHashMap<String, CachedCover>()
    operator fun get(id: String): CachedCover? = map[id]
    fun put(id: String, cover: CachedCover) {
        map[id] = cover
        if (map.size > 150) map.remove(map.keys.first())
    }
}

private data class CachedCover(val key: String, val image: ImageBitmap)

private data class PaperSize(val label: String, val w: Float, val h: Float)

private val paperSizes =
    listOf(PaperSize("Letter", 612f, 792f), PaperSize("A4", 595f, 842f), PaperSize("A5", 420f, 595f))
private val templates = listOf(
    "blank" to "Blank",
    "ruled" to "Ruled",
    "grid" to "Grid",
    "dotted" to "Dotted",
    "cornell" to "Cornell",
)

@Composable
private fun NewNotebookDialog(onDismiss: () -> Unit, onCreate: (String, Template, Float, Float) -> Unit) {
    val title = rememberTextFieldState()
    var template by remember { mutableStateOf("blank") }
    var size by remember { mutableStateOf(paperSizes.first { it.label == "Letter" }) }
    val create = {
        onCreate(title.text.toString().trim().ifEmpty { "Untitled" }, Template(style = template), size.w, size.h)
    }
    NotesimpleDialog(
        onDismiss = onDismiss,
        title = "New notebook",
        actions = {
            DialogAction("Cancel", onClick = onDismiss)
            DialogAction("Create", primary = true, onClick = create)
        },
    ) {
        // No auto-focus: the title is optional, and raising the keyboard while the dialog appears stalled the main
        // thread on iOS. The done key just closes the keyboard: paper and size are still to pick.
        NotesimpleTextField(title, placeholder = "Untitled")
        Text(
            "Paper",
            style = MaterialTheme.typography.labelMedium,
            color = NotesimpleTheme.colors.textSecondary,
            modifier = Modifier.padding(top = 4.dp),
        )
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            templates.forEach { (id, label) -> PaperOption(id, label, template == id) { template = id } }
        }
        Text(
            "Size",
            style = MaterialTheme.typography.labelMedium,
            color = NotesimpleTheme.colors.textSecondary,
            modifier = Modifier.padding(top = 4.dp),
        )
        Segmented(paperSizes.map { it.label }, paperSizes.indexOf(size), Modifier.fillMaxWidth()) {
            size =
                paperSizes[it]
        }
    }
}

/** A tiny drawing of the page pattern, so the choice is visual. */
@Composable
private fun PaperOption(style: String, label: String, selected: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(8.dp)
    Column(Modifier.pressable(label = label, onClick = onClick), horizontalAlignment = Alignment.CenterHorizontally) {
        Canvas(
            modifier = Modifier
                .size(width = 54.dp, height = 70.dp)
                .clip(shape)
                .background(Color.White)
                .border(
                    if (selected) 2.dp else 0.5.dp,
                    if (selected) NotesimpleTheme.colors.accent else NotesimpleTheme.colors.hairline,
                    shape,
                ),
        ) {
            val line = Color(0xFFB8C4D9)
            val step = size.height / 9f
            when (style) {
                "ruled" -> for (i in 2..8) drawLine(line, Offset(5f, i * step), Offset(size.width - 5f, i * step), 1.5f)
                "grid" -> {
                    var x = step / 2
                    while (x < size.width) {
                        drawLine(line, Offset(x, 0f), Offset(x, size.height), 1f)
                        x += step
                    }
                    var y = step / 2
                    while (y < size.height) {
                        drawLine(line, Offset(0f, y), Offset(size.width, y), 1f)
                        y += step
                    }
                }

                "dotted" -> {
                    var y = step / 2
                    while (y < size.height) {
                        var x = step / 2
                        while (x < size.width) {
                            drawCircle(line, 1.8f, Offset(x, y))
                            x += step
                        }
                        y += step
                    }
                }

                "cornell" -> {
                    for (i in 2..7) {
                        drawLine(
                            line,
                            Offset(size.width * 0.3f, i * step),
                            Offset(size.width - 5f, i * step),
                            1.5f,
                        )
                    }
                    drawLine(
                        Color(0xFFE3A0A0),
                        Offset(size.width * 0.3f, step),
                        Offset(size.width * 0.3f, step * 7.5f),
                        1.5f,
                    )
                    drawLine(line, Offset(0f, step * 7.5f), Offset(size.width, step * 7.5f), 1.5f)
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = if (selected) NotesimpleTheme.colors.accent else NotesimpleTheme.colors.textSecondary,
        )
    }
}

@Composable
fun TextPromptDialog(
    title: String,
    initial: String,
    confirm: String,
    password: Boolean = false,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
) {
    val text = rememberTextFieldState(initial)
    NotesimpleDialog(
        onDismiss = onDismiss,
        title = title,
        actions = {
            DialogAction("Cancel", onClick = onDismiss)
            DialogAction(confirm, primary = true, enabled = text.text.isNotBlank()) { onConfirm(text.text.toString()) }
        },
    ) {
        NotesimpleTextField(text, password = password, autoFocus = true, onDone = {
            if (text.text.isNotBlank()) onConfirm(text.text.toString())
        })
    }
}
