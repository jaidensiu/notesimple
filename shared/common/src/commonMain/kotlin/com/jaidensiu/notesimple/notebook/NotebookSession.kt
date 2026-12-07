package com.jaidensiu.notesimple.notebook

import com.jaidensiu.notesimple.core.Changes
import com.jaidensiu.notesimple.core.Core
import com.jaidensiu.notesimple.core.ExportOptions
import com.jaidensiu.notesimple.core.ExportResult
import com.jaidensiu.notesimple.core.LassoResult
import com.jaidensiu.notesimple.core.NotebookState
import com.jaidensiu.notesimple.core.PageInfo
import com.jaidensiu.notesimple.core.PasteResult
import com.jaidensiu.notesimple.core.WithChanges
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.addJsonArray
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/** Coordinates in this API are page *base* space (points, before user rotation), as stored by the core. */
data class StrokeInput(
    val tool: String,
    /** ARGB. */
    val color: Long,
    val width: Float,
    val pressure: Boolean,
    val smoothing: Float,
    /** x, y, pressure, t(ms) per point. */
    val raw: FloatArray,
)

/**
 * One open notebook. Edits are serialized through [mutex] so strokes commit in the order they were drawn.
 * Every edit is journaled + fsynced by the core before it returns, so nothing here needs to buffer.
 */
class NotebookSession(val id: String, private val core: Core, initial: NotebookState) {
    private val mutex = Mutex()
    private val _state = MutableStateFlow(initial)
    val state: StateFlow<NotebookState> = _state.asStateFlow()
    val pages: List<PageInfo> get() = _state.value.pages

    private suspend fun apply(ch: Changes): Changes {
        if (ch.structure) {
            _state.value = core.call("nb.state") { put("id", id) }
        } else {
            _state.update { s ->
                s.copy(
                    pages = if (ch.revs.isEmpty()) {
                        s.pages
                    } else {
                        s.pages.map { p ->
                            ch.revs[p.id]?.let { p.copy(rev = it) }
                                ?: p
                        }
                    },
                    canUndo = ch.canUndo,
                    canRedo = ch.canRedo,
                )
            }
        }
        return ch
    }

    private suspend fun edit(method: String, args: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit): Changes =
        mutex.withLock {
            apply(
                core.call<Changes>(method) {
                    put("id", id)
                    args()
                },
            )
        }

    suspend fun addStroke(page: String, s: StrokeInput): Changes = mutex.withLock {
        val r = core.call<WithChanges>("nb.add_stroke") {
            put("id", id)
            put("page", page)
            putJsonObject("stroke") {
                put("tool", s.tool)
                put("color", s.color)
                put("width", s.width)
                put("pressure", s.pressure)
                put("smoothing", s.smoothing)
                put("raw", JsonArray(s.raw.map { JsonPrimitive(it) }))
            }
        }
        apply(r.changes)
    }

    suspend fun erase(page: String, path: FloatArray, radius: Float, pixel: Boolean, highlighterOnly: Boolean = false) =
        edit("nb.erase") {
            put("page", page)
            put("path", points(path))
            put("radius", radius)
            put("mode", if (pixel) "pixel" else "stroke")
            put("highlighter_only", highlighterOnly)
        }

    suspend fun lasso(page: String, polygon: FloatArray): LassoResult = mutex.withLock {
        core.call("nb.lasso") {
            put("id", id)
            put("page", page)
            put("polygon", points(polygon))
        }
    }

    suspend fun transform(page: String, ids: List<String>, matrix: FloatArray) = edit("nb.transform") {
        put("page", page)
        putJsonArray("ids") { ids.forEach { add(it) } }
        putJsonArray("matrix") { matrix.forEach { add(it) } }
    }

    suspend fun deleteObjects(page: String, ids: List<String>) = edit("nb.delete_objects") {
        put("page", page)
        putJsonArray("ids") { ids.forEach { add(it) } }
    }

    /** Copies objects to the app-wide clipboard; returns how many were copied. */
    suspend fun copy(page: String, ids: List<String>): Int = mutex.withLock {
        core.call("nb.copy") {
            put("id", id)
            put("page", page)
            putJsonArray("ids") { ids.forEach { add(it) } }
        }
    }

    /** Pastes the clipboard centered on ([x], [y]) in base page points. */
    suspend fun paste(page: String, x: Float, y: Float): LassoResult = mutex.withLock {
        val r = core.call<PasteResult>("nb.paste") {
            put("id", id)
            put("page", page)
            putJsonArray("at") {
                add(x)
                add(y)
            }
        }
        apply(r.changes)
        LassoResult(r.ids, r.bounds)
    }

    suspend fun hasClipboard(): Boolean = core.call("clipboard.has") {}

    suspend fun recolor(page: String, ids: List<String>, color: Long) = edit("nb.recolor") {
        put("page", page)
        putJsonArray("ids") { ids.forEach { add(it) } }
        put("color", color)
    }

    suspend fun hide(page: String?, ids: List<String>) {
        core.raw(
            "nb.hide",
            kotlinx.serialization.json.buildJsonObject {
                put("id", id)
                if (page != null) put("page", page)
                putJsonArray("ids") { ids.forEach { add(it) } }
            },
        )
    }

    suspend fun gesture(begin: Boolean) = mutex.withLock {
        core.raw(
            "nb.gesture",
            kotlinx.serialization.json.buildJsonObject {
                put("id", id)
                put("begin", begin)
            },
        )
    }

    suspend fun undo() = edit("nb.undo") {}
    suspend fun redo() = edit("nb.redo") {}

    suspend fun insertBlank(at: Int, count: Int = 1) = mutex.withLock {
        apply(
            core.call<WithChanges>("nb.insert_blank") {
                put("id", id)
                put("at", at)
                put("count", count)
            }.changes,
        )
    }

    suspend fun deletePages(ids: List<String>) = edit("nb.edit") {
        putJsonArray("ops") {
            add(
                kotlinx.serialization.json.buildJsonObject {
                    put("op", "delete_pages")
                    putJsonArray("ids") { ids.forEach { add(it) } }
                    put("trash", true)
                },
            )
        }
    }

    suspend fun rotatePage(pageId: String, rotation: Int) = edit("nb.edit") {
        putJsonArray("ops") {
            add(
                kotlinx.serialization.json.buildJsonObject {
                    put("op", "rotate_page")
                    put("id", pageId)
                    put("rotation", ((rotation % 360) + 360) % 360)
                },
            )
        }
    }

    suspend fun setPosition(page: Int, zoom: Float) {
        core.raw(
            "nb.set_position",
            kotlinx.serialization.json.buildJsonObject {
                put("id", id)
                put("page", page)
                put("zoom", zoom)
            },
        )
    }

    suspend fun exportPdf(path: String, options: ExportOptions = ExportOptions()): ExportResult = mutex.withLock {
        core.call("nb.export_pdf") {
            put("id", id)
            put("path", path)
            put(
                "options",
                com.jaidensiu.notesimple.core.CoreJson.encodeToJsonElement(ExportOptions.serializer(), options),
            )
        }
    }

    suspend fun flush() = mutex.withLock {
        core.raw("nb.flush", kotlinx.serialization.json.buildJsonObject { put("id", id) })
    }

    /** Flushes, reindexes and releases the notebook. */
    suspend fun close() = mutex.withLock {
        core.raw("nb.close", kotlinx.serialization.json.buildJsonObject { put("id", id) })
    }

    companion object {
        suspend fun open(core: Core, id: String): NotebookSession =
            NotebookSession(id, core, core.call("nb.open") { put("id", id) })

        fun points(flat: FloatArray) = buildJsonArray {
            var i = 0
            while (i + 1 < flat.size) {
                addJsonArray {
                    add(flat[i])
                    add(flat[i + 1])
                }
                i += 2
            }
        }
    }
}
