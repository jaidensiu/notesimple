package com.jaidensiu.notesimple.library

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.jaidensiu.notesimple.core.Core
import com.jaidensiu.notesimple.core.CoreException
import com.jaidensiu.notesimple.core.CoreJson
import com.jaidensiu.notesimple.core.CoreMethod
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
import kotlinx.coroutines.currentCoroutineContext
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
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlin.time.Duration.Companion.milliseconds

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
    private val thumbs = HashMap<String, ByteArray>()

    init {
        viewModelScope.launch { refreshListing() }
    }

    fun consume(e: LibraryEvent) {
        _events.update { it - e }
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

    fun setFilter(f: LibraryFilter) {
        _state.update { it.copy(filter = f) }
    }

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
                core.call<List<SearchHit>>(CoreMethod.LibrarySearch) {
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

    fun create(title: String, template: Template, width: Float, height: Float) {
        operation(null, "Couldn't create notebook") {
            val meta = core.call<NotebookEntry>(CoreMethod.LibraryCreate) {
                put("title", title.ifBlank { "Untitled" })
                put(
                    "template",
                    CoreJson.encodeToJsonElement(Template.serializer(), template),
                )
                put("width", width)
                put("height", height)
            }
            emit(LibraryEvent.Opened(meta.id))
        }
    }

    /** [path] is a local file the app may read (picker results are copied into the cache first). */
    fun importPdf(path: String, title: String?, allowDuplicate: Boolean = false, open: Boolean = true) {
        operation("Importing…", "Import failed") {
            try {
                val meta = core.call<NotebookEntry>(CoreMethod.LibraryImportPdf) {
                    put("path", path)
                    if (title != null) put("title", title)
                    put("allow_duplicate", allowDuplicate)
                }
                if (open) emit(LibraryEvent.Opened(meta.id))
            } catch (e: CoreException) {
                when (e.code) {
                    "duplicate" -> emit(LibraryEvent.Duplicate(path, title))
                    "password" -> emit(LibraryEvent.PasswordProtected)
                    else -> throw e
                }
            }
        }
    }

    fun rename(id: String, title: String) {
        operation(null, "Couldn't rename") {
            core.raw(
                CoreMethod.LibraryRename,
                jsonObject {
                    put("id", id)
                    put("title", title)
                },
            )
        }
    }

    fun setFavorite(id: String, favorite: Boolean) {
        operation(null, "Couldn't update") {
            core.raw(
                CoreMethod.LibraryUpdate,
                jsonObject {
                    put("id", id)
                    put("favorite", favorite)
                },
            )
        }
    }

    fun trash(ids: List<String>) {
        operation(null, "Couldn't move to trash") {
            core.raw(
                CoreMethod.LibraryTrash,
                jsonObject { putJsonArray("ids") { ids.forEach { add(it) } } },
            )
        }
    }

    fun restore(ids: List<String>) {
        operation(null, "Couldn't restore") {
            core.raw(
                CoreMethod.LibraryRestore,
                jsonObject { putJsonArray("ids") { ids.forEach { add(it) } } },
            )
        }
    }

    fun purge(ids: List<String>) {
        operation("Deleting…", "Couldn't delete") {
            core.raw(
                CoreMethod.LibraryPurge,
                jsonObject { putJsonArray("ids") { ids.forEach { add(it) } } },
            )
        }
    }

    fun emptyTrash() {
        operation("Emptying trash…", "Couldn't empty trash") {
            core.raw(CoreMethod.LibraryEmptyTrash)
        }
    }

    fun duplicate(id: String) {
        operation("Duplicating…", "Couldn't duplicate") {
            core.raw(CoreMethod.LibraryDuplicate, jsonObject { put("id", id) })
        }
    }

    /** PNG cover thumbnail; cached in memory by id + revision, and on disk by the core. */
    suspend fun thumbnail(entry: NotebookEntry, width: Int): ByteArray? {
        val key = "${entry.id}-${entry.revision}-${entry.modified}-$width"
        thumbs[key]?.let { return it }
        val png = withContext(io) { NativeCore.thumbnail(entry.id, "", width) } ?: return null
        if (thumbs.size > 200) {
            thumbs.clear()
        }
        thumbs[key] = png
        return png
    }

    private suspend fun refreshListing() {
        listingMutex.withLock {
            try {
                val info = startup.ready()
                val listing = core.call<Listing>(CoreMethod.LibraryList)
                _state.update { it.copy(loading = false, listing = listing, pdfAvailable = info.pdf, fatal = null) }
            } catch (e: Exception) {
                if (e is CancellationException) {
                    currentCoroutineContext().ensureActive()
                }
                if (_state.value.loading) {
                    _state.update { it.copy(loading = false, fatal = e.message ?: e.toString()) }
                } else {
                    emit(LibraryEvent.Message("Couldn't refresh the library: ${e.message}"))
                }
            }
        }
    }

    private fun emit(e: LibraryEvent) {
        _events.update { it + e }
    }

    private fun operation(label: String?, failure: String, block: suspend () -> Unit) {
        viewModelScope.launch {
            if (label != null) {
                _state.update { it.copy(busy = label) }
            }
            try {
                block()
            } catch (e: Throwable) {
                if (e is CancellationException) {
                    ensureActive()
                }
                emit(LibraryEvent.Message("$failure: ${(e as? CoreException)?.message ?: e.message}"))
            } finally {
                if (label != null) _state.update { it.copy(busy = null) }
                refreshListing()
            }
        }
    }

    private fun jsonObject(b: JsonObjectBuilder.() -> Unit): JsonObject = buildJsonObject(b)
}
