package com.jaidensiu.notesimple.library

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.jaidensiu.notesimple.core.Core
import com.jaidensiu.notesimple.core.CoreException
import com.jaidensiu.notesimple.core.Listing
import com.jaidensiu.notesimple.core.NativeCore
import com.jaidensiu.notesimple.core.NotebookEntry
import com.jaidensiu.notesimple.core.SearchHit
import com.jaidensiu.notesimple.core.Template
import com.jaidensiu.notesimple.di.CoreStartup
import dev.zacsweers.metro.AppScope
import dev.zacsweers.metro.ContributesIntoMap
import dev.zacsweers.metro.Inject
import dev.zacsweers.metrox.viewmodel.ViewModelKey
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlin.time.Duration.Companion.milliseconds

enum class LibraryFilter { All, Favorites, Trash }

data class LibraryUiState(
    val loading: Boolean = true,
    val listing: Listing = Listing(),
    val filter: LibraryFilter = LibraryFilter.All,
    val folder: String? = null,
    val query: String = "",
    val hits: List<SearchHit> = emptyList(),
    val busy: String? = null,
    val savingNotebooks: Set<String> = emptySet(),
    val pdfAvailable: Boolean = true,
    /** Fatal startup failure (library could not be opened). */
    val fatal: String? = null,
) {
    val visible: List<NotebookEntry>
        get() {
            val all = listing.notebooks
            val base = when (filter) {
                LibraryFilter.Trash -> all.filter { it.trashed != null }
                LibraryFilter.Favorites -> all.filter { it.trashed == null && it.favorite }
                LibraryFilter.All -> all.filter { it.trashed == null && (folder == null || it.folder == folder) }
            }
            val q = query.trim()
            if (q.isEmpty()) return base.sortedByDescending { it.modified }
            val hitIds = hits.mapTo(HashSet()) { it.notebook }
            return base.filter { it.title.contains(q, ignoreCase = true) || it.id in hitIds }
                .sortedByDescending { it.modified }
        }
}

sealed interface LibraryEvent {
    data class Opened(val id: String) : LibraryEvent
    data class Message(val text: String) : LibraryEvent

    /** Import found an existing copy; the UI asks whether to import again. */
    data class Duplicate(val path: String, val title: String?) : LibraryEvent
    data class NeedsPassword(val path: String, val title: String?, val retry: Boolean) : LibraryEvent
}

@Inject
@ViewModelKey
@ContributesIntoMap(AppScope::class)
class LibraryViewModel(private val core: Core, private val startup: CoreStartup, private val io: CoroutineDispatcher) :
    ViewModel() {
    private val _state = MutableStateFlow(LibraryUiState())
    val state: StateFlow<LibraryUiState> = _state.asStateFlow()
    private val _events = MutableStateFlow<List<LibraryEvent>>(emptyList())
    val events: StateFlow<List<LibraryEvent>> = _events.asStateFlow()
    private var searchJob: Job? = null
    private val listingMutex = Mutex()

    init {
        viewModelScope.launch { refreshListing() }
    }

    fun consume(e: LibraryEvent) = _events.update { it - e }
    private fun emit(e: LibraryEvent) = _events.update { it + e }

    private suspend fun refreshListing() = listingMutex.withLock {
        try {
            val info = startup.ready()
            val listing = core.call<Listing>("library.list")
            _state.update { it.copy(loading = false, listing = listing, pdfAvailable = info.pdf, fatal = null) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (_state.value.loading) {
                _state.update { it.copy(loading = false, fatal = e.message ?: e.toString()) }
            } else {
                emit(LibraryEvent.Message("Couldn't refresh the library: ${e.message}"))
            }
        }
    }

    fun notebookSaving(id: String, save: Deferred<String?>) {
        _state.update { it.copy(savingNotebooks = it.savingNotebooks + id) }
        viewModelScope.launch {
            try {
                save.await()?.let { emit(LibraryEvent.Message(it)) }
                refreshListing()
            } finally {
                _state.update { it.copy(savingNotebooks = it.savingNotebooks - id) }
            }
        }
    }

    fun setFilter(f: LibraryFilter, folder: String? = null) = _state.update { it.copy(filter = f, folder = folder) }

    fun setQuery(q: String) {
        _state.update { it.copy(query = q) }
        searchJob?.cancel()
        if (q.isBlank()) {
            _state.update { it.copy(hits = emptyList()) }
            return
        }
        searchJob = viewModelScope.launch {
            delay(200.milliseconds)
            val hits = runCatching {
                core.call<List<SearchHit>>("library.search") {
                    put("query", q)
                    put("limit", 200)
                }
            }
                .onFailure {
                    if (it is CancellationException) {
                        ensureActive()
                    }
                }
                .getOrElse {
                    emit(LibraryEvent.Message("Search failed: ${it.message}"))
                    emptyList()
                }
            _state.update { it.copy(hits = hits) }
        }
    }

    private fun op(label: String?, failure: String, block: suspend () -> Unit) {
        viewModelScope.launch {
            if (label != null) _state.update { it.copy(busy = label) }
            try {
                block()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                emit(LibraryEvent.Message("$failure: ${(e as? CoreException)?.message ?: e.message}"))
            } finally {
                if (label != null) _state.update { it.copy(busy = null) }
                refreshListing()
            }
        }
    }

    fun create(title: String, template: Template, width: Float, height: Float) = op(null, "Couldn't create notebook") {
        val meta = core.call<NotebookEntry>("library.create") {
            put("title", title.ifBlank { "Untitled" })
            put("folder", _state.value.folder ?: "")
            put("template", com.jaidensiu.notesimple.core.CoreJson.encodeToJsonElement(Template.serializer(), template))
            put("width", width)
            put("height", height)
        }
        emit(LibraryEvent.Opened(meta.id))
    }

    /** [path] is a local file the app may read (picker results are copied into the cache first). */
    fun importPdf(
        path: String,
        title: String?,
        password: String? = null,
        allowDuplicate: Boolean = false,
        open: Boolean = true,
    ) = op("Importing…", "Import failed") {
        try {
            val meta = core.call<NotebookEntry>("library.import_pdf") {
                put("path", path)
                if (title != null) put("title", title)
                put("folder", _state.value.folder ?: "")
                if (password != null) put("password", password)
                put("allow_duplicate", allowDuplicate)
            }
            if (open) emit(LibraryEvent.Opened(meta.id))
        } catch (e: CoreException) {
            when (e.code) {
                "duplicate" -> emit(LibraryEvent.Duplicate(path, title))
                "password" -> emit(LibraryEvent.NeedsPassword(path, title, retry = password != null))
                else -> throw e
            }
        }
    }

    fun rename(id: String, title: String) = op(null, "Couldn't rename") {
        core.raw(
            "library.rename",
            obj {
                put("id", id)
                put("title", title)
            },
        )
    }

    fun setFavorite(id: String, favorite: Boolean) = op(null, "Couldn't update") {
        core.raw(
            "library.update",
            obj {
                put("id", id)
                put("favorite", favorite)
            },
        )
    }

    fun trash(ids: List<String>) = op(null, "Couldn't move to trash") {
        core.raw(
            "library.trash",
            obj { putJsonArray("ids") { ids.forEach { add(it) } } },
        )
    }

    fun restore(ids: List<String>) = op(null, "Couldn't restore") {
        core.raw(
            "library.restore",
            obj { putJsonArray("ids") { ids.forEach { add(it) } } },
        )
    }

    fun purge(ids: List<String>) = op("Deleting…", "Couldn't delete") {
        core.raw(
            "library.purge",
            obj { putJsonArray("ids") { ids.forEach { add(it) } } },
        )
    }

    fun emptyTrash() = op("Emptying trash…", "Couldn't empty trash") { core.raw("library.empty_trash") }
    fun duplicate(id: String) =
        op("Duplicating…", "Couldn't duplicate") { core.raw("library.duplicate", obj { put("id", id) }) }

    private val thumbs = HashMap<String, ByteArray>()

    /** PNG cover thumbnail; cached in memory by id + revision, and on disk by the core. */
    suspend fun thumbnail(entry: NotebookEntry, width: Int): ByteArray? {
        val key = "${entry.id}-${entry.revision}-${entry.modified}-$width"
        thumbs[key]?.let { return it }
        val png = withContext(io) { NativeCore.thumbnail(entry.id, "", width) } ?: return null
        if (thumbs.size > 200) thumbs.clear()
        thumbs[key] = png
        return png
    }

    private fun obj(b: JsonObjectBuilder.() -> Unit) = buildJsonObject(b)
}
