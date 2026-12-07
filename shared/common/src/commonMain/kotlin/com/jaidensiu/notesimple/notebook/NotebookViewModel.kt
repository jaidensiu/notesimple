package com.jaidensiu.notesimple.notebook

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.jaidensiu.notesimple.canvas.CanvasEngine
import com.jaidensiu.notesimple.canvas.ToolState
import com.jaidensiu.notesimple.core.Core
import com.jaidensiu.notesimple.core.CoreJson
import com.jaidensiu.notesimple.core.CoreMethod
import com.jaidensiu.notesimple.core.ExportOptions
import com.jaidensiu.notesimple.core.ExportResult
import com.jaidensiu.notesimple.di.AppPlatform
import com.jaidensiu.notesimple.di.AppScopeHolder
import com.jaidensiu.notesimple.di.CoreStartup
import dev.zacsweers.metro.AppScope
import dev.zacsweers.metro.Assisted
import dev.zacsweers.metro.AssistedFactory
import dev.zacsweers.metro.AssistedInject
import dev.zacsweers.metro.ContributesIntoMap
import dev.zacsweers.metrox.viewmodel.ManualViewModelAssistedFactory
import dev.zacsweers.metrox.viewmodel.ManualViewModelAssistedFactoryKey
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject

data class NotebookUi(
    val loading: Boolean = true,
    val error: String? = null,
    val title: String = "",
    val readOnly: Boolean = false,
    val pageCount: Int = 0,
    val canUndo: Boolean = false,
    val canRedo: Boolean = false,
    val tools: ToolState = ToolState(),
    val exporting: Boolean = false,
    /** Warning shown once on open (e.g. opened on another device, recovered edits). */
    val notice: String? = null,
    val message: String? = null,
)

@AssistedInject
class NotebookViewModel(
    @Assisted val notebookId: String,
    @Assisted private val onSaving: (Deferred<String?>) -> Unit,
    private val core: Core,
    private val startup: CoreStartup,
    private val platform: AppPlatform,
    private val app: AppScopeHolder,
) : ViewModel() {
    private val _ui = MutableStateFlow(NotebookUi())
    val ui: StateFlow<NotebookUi> = _ui.asStateFlow()
    private val _engine = MutableStateFlow<CanvasEngine?>(null)
    val engine: StateFlow<CanvasEngine?> = _engine.asStateFlow()
    private val _exported = MutableStateFlow<ExportResult?>(null)

    /** Last finished export, for the UI to share; cleared with [consumeExport]. */
    val exported: StateFlow<ExportResult?> = _exported.asStateFlow()
    private var session: NotebookSession? = null
    private val renderDispatcher = Dispatchers.Default.limitedParallelism(2)

    init {
        viewModelScope.launch {
            try {
                startup.ready()
                val tools = loadTools()
                _ui.update { it.copy(tools = tools) }
                // saves run one after another, so a quick run of taps can't land out of order
                launch { _ui.map { it.tools }.distinctUntilChanged().drop(1).collect { saveTools(it) } }
                val s = NotebookSession.open(core, notebookId)
                session = s
                val st = s.state.value
                val e = CanvasEngine(viewModelScope, s, renderDispatcher, platform.tileCacheBytes) { what, err ->
                    // Full trace for the Xcode console and logcat.
                    println("Notesimple error: $what\n${err.stackTraceToString()}")
                    message("$what: ${err.message ?: err::class.simpleName}")
                }
                e.restorePosition(st.meta.lastPage, st.meta.lastZoom)
                e.tools = _ui.value.tools
                e.onStylusDetected = { _ui.update { it.copy(tools = e.tools) } }
                _engine.value = e
                val elsewhere = st.elsewhere
                val notice = when {
                    elsewhere != null ->
                        "This notebook was recently open on ${elsewhere.device}. " +
                            "Edits from both devices may conflict."

                    st.recovered > 0 -> "Recovered ${st.recovered} unsaved edits."
                    st.corrupt.isNotEmpty() ->
                        "${st.corrupt.size} damaged page(s) were set aside; the rest opened normally."

                    st.readOnly -> "Created by a newer version. Opened read-only."
                    else -> null
                }
                _ui.update { it.copy(loading = false, notice = notice) }
                s.state.collect { cur ->
                    _ui.update {
                        it.copy(
                            title = cur.meta.title,
                            readOnly = cur.readOnly,
                            pageCount = cur.pages.size,
                            canUndo = cur.canUndo,
                            canRedo = cur.canRedo,
                        )
                    }
                }
            } catch (e: Throwable) {
                _ui.update { it.copy(loading = false, error = e.message ?: e.toString()) }
            }
        }
    }

    /** The tool setup saved in the library settings; defaults if none was saved or it can't be read. */
    private suspend fun loadTools(): ToolState = try {
        core.raw(CoreMethod.SettingsGet).jsonObject["tools"]
            ?.let { core.decode(ToolState.serializer(), it) }
            ?: ToolState()
    } catch (e: CancellationException) {
        throw e
    } catch (e: Throwable) {
        println("Notesimple error: Couldn't load tool settings, using defaults\n${e.stackTraceToString()}")
        ToolState()
    }

    private suspend fun saveTools(t: ToolState) {
        try {
            val tools = CoreJson.encodeToJsonElement(ToolState.serializer(), t)
            core.raw(CoreMethod.SettingsSet, buildJsonObject { put("patch", buildJsonObject { put("tools", tools) }) })
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            println("Notesimple error: Couldn't save tool settings\n${e.stackTraceToString()}")
            message("Couldn't save tool settings: ${e.message ?: e::class.simpleName}")
        }
    }

    fun message(text: String?) = _ui.update { it.copy(message = text) }
    fun dismissNotice() = _ui.update { it.copy(notice = null) }

    fun setTools(t: ToolState) {
        _engine.value?.tools = t
        _ui.update { it.copy(tools = t) }
    }

    fun undo() = _engine.value?.undo()
    fun redo() = _engine.value?.redo()

    private fun launchEdit(what: String, block: suspend (NotebookSession) -> Unit) {
        val s = session ?: return
        viewModelScope.launch { runCatching { block(s) }.onFailure { message("$what: ${it.message}") } }
    }

    fun addPageAfterCurrent() = launchEdit("Couldn't add a page") { s ->
        val at = (_engine.value?.currentPage?.value ?: (s.pages.size - 1)) + 1
        s.insertBlank(at)
        _engine.value?.scrollToPage(at)
    }

    fun deleteCurrentPage() = launchEdit("Couldn't delete the page") { s ->
        val idx = _engine.value?.currentPage?.value ?: return@launchEdit
        val page = s.pages.getOrNull(idx) ?: return@launchEdit
        if (s.pages.size <= 1) {
            message("A notebook needs at least one page")
            return@launchEdit
        }
        s.deletePages(listOf(page.id))
    }

    fun rotateCurrentPage() = launchEdit("Couldn't rotate the page") { s ->
        val idx = _engine.value?.currentPage?.value ?: return@launchEdit
        val page = s.pages.getOrNull(idx) ?: return@launchEdit
        s.rotatePage(page.id, page.rotation + 90)
    }

    fun export(options: ExportOptions = ExportOptions()) {
        val s = session ?: return
        if (_ui.value.exporting) return
        _ui.update { it.copy(exporting = true) }
        viewModelScope.launch {
            try {
                val name = sanitize(_ui.value.title.ifBlank { "Notebook" })
                _exported.value = s.exportPdf("${platform.cacheDir}/export/$name.pdf", options)
            } catch (e: Throwable) {
                message("Export failed: ${e.message}")
            } finally {
                _ui.update { it.copy(exporting = false) }
            }
        }
    }

    fun consumeExport() {
        _exported.value = null
    }

    override fun onCleared() {
        val e = _engine.value
        e?.dispose()
        val s = session ?: return
        val page = e?.currentPage?.value ?: 0
        val zoom = e?.relativeZoom ?: 1f
        // the ViewModel scope is already cancelled; closing must still happen so the journal is compacted
        val save = app.scope.async {
            val position = runCatching { s.setPosition(page, zoom) }
            // A thumbnail can still hold the notebook open when this session closes.
            val flush = runCatching { s.flush() }
            val close = runCatching { s.close() }
            when {
                flush.isFailure || close.isFailure -> "Couldn't finish saving the notebook."
                position.isFailure -> "Couldn't save the notebook's reading position."
                else -> null
            }
        }
        onSaving(save)
    }

    @AssistedFactory
    @ManualViewModelAssistedFactoryKey
    @ContributesIntoMap(AppScope::class)
    fun interface Factory : ManualViewModelAssistedFactory {
        fun create(notebookId: String, onSaving: (Deferred<String?>) -> Unit): NotebookViewModel
    }

    companion object {
        fun sanitize(name: String) = name.map {
            if (it.isLetterOrDigit() ||
                it in " -_.()"
            ) {
                it
            } else {
                '_'
            }
        }.joinToString("").trim().take(80).ifBlank { "Notebook" }
    }
}
