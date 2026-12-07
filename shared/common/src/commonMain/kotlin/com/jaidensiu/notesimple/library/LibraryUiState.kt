package com.jaidensiu.notesimple.library

import com.jaidensiu.notesimple.core.Listing
import com.jaidensiu.notesimple.core.NotebookEntry
import com.jaidensiu.notesimple.core.SearchHit

data class LibraryUiState(
    val loading: Boolean = true,
    val listing: Listing = Listing(),
    val filter: LibraryFilter = LibraryFilter.All,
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
                LibraryFilter.All -> all.filter { it.trashed == null }
            }
            val q = query.trim()
            if (q.isEmpty()) return base.sortedByDescending { it.modified }
            val hitIds = hits.mapTo(HashSet()) { it.notebook }
            return base.filter { it.title.contains(q, ignoreCase = true) || it.id in hitIds }
                .sortedByDescending { it.modified }
        }
}
