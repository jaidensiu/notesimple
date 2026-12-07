package com.jaidensiu.notesimple.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Mirrors of the Rust core's JSON (snake_case on the wire). Unknown keys are ignored so newer cores stay compatible.

@Serializable
data class Template(
    val style: String = "blank",
    /** ARGB. */
    val paper: Long = 0xFFFFFFFF,
    val line: Long = 0xFFC8CDD3,
)

@Serializable
data class NotebookEntry(
    val id: String,
    val title: String,
    val created: Long = 0,
    val modified: Long = 0,
    val folder: String = "",
    val tags: List<String> = emptyList(),
    val favorite: Boolean = false,
    val trashed: Long? = null,
    val opened: Long? = null,
    @SerialName("page_count") val pageCount: Int = 0,
    val revision: Long = 0,
    @SerialName("last_page") val lastPage: Int = 0,
    @SerialName("last_zoom") val lastZoom: Float = 0f,
    /** Set when the package could not be read; such notebooks are listed, never hidden. */
    val broken: String? = null,
)

@Serializable
data class Listing(
    val notebooks: List<NotebookEntry> = emptyList(),
    val folders: List<String> = emptyList(),
    val tags: List<String> = emptyList(),
    @SerialName("tag_colors") val tagColors: Map<String, Long> = emptyMap(),
)

@Serializable
data class PageInfo(
    val id: String,
    val rotation: Int = 0,
    val rev: Long = 0,
    /** Display size in points (rotation applied). */
    val width: Float,
    val height: Float,
    val kind: String = "blank",
    val template: Template? = null,
    val source: String? = null,
    val index: Int? = null,
    @SerialName("has_text") val hasText: Boolean = false,
)

@Serializable
data class Elsewhere(val device: String = "", val time: Long = 0)

@Serializable
data class Bookmark(val page: String, val name: String, val created: Long = 0)

@Serializable
data class NotebookState(
    val meta: NotebookEntry,
    val pages: List<PageInfo>,
    val bookmarks: List<Bookmark> = emptyList(),
    @SerialName("read_only") val readOnly: Boolean = false,
    val recovered: Int = 0,
    val corrupt: List<String> = emptyList(),
    @SerialName("can_undo") val canUndo: Boolean = false,
    @SerialName("can_redo") val canRedo: Boolean = false,
    val elsewhere: Elsewhere? = null,
)

@Serializable
data class Changes(
    val pages: List<String> = emptyList(),
    /** New revision of every changed page. */
    val revs: Map<String, Long> = emptyMap(),
    val structure: Boolean = false,
    @SerialName("can_undo") val canUndo: Boolean = false,
    @SerialName("can_redo") val canRedo: Boolean = false,
)

@Serializable
data class WithChanges(val changes: Changes)

@Serializable
data class Bounds(val l: Float, val t: Float, val r: Float, val b: Float) {
    val isEmpty get() = r < l || b < t
}

@Serializable
data class LassoResult(val ids: List<String>, val bounds: Bounds)

@Serializable
data class PasteResult(val changes: Changes, val ids: List<String>, val bounds: Bounds)

@Serializable
data class ExportResult(
    val path: String,
    val size: Long = 0,
    val pages: Int = 0,
    val warnings: List<String> = emptyList(),
)

@Serializable
data class SearchHit(val notebook: String, val page: String, val kind: String = "", val snippet: String = "")

@Serializable
data class JobStatus(val done: Long = 0, val total: Long = 0, val phase: String = "")

@Serializable
data class InitInfo(
    val format: Int = 0,
    val version: String = "",
    val pdf: Boolean = false,
    @SerialName("pdf_error") val pdfError: String? = null,
)

enum class Tool(val code: Int, val wire: String) {
    Ballpoint(0, "ballpoint"),
    Fountain(1, "fountain"),
    Marker(2, "marker"),
    Pencil(3, "pencil"),
    Highlighter(4, "highlighter"),
}

@Serializable
data class ExportOptions(
    val content: String = "both",
    val mode: String = "flattened",
    val quality: String = "original",
    val title: String? = null,
    @SerialName("highlights_on_top") val highlightsOnTop: Boolean = false,
)
