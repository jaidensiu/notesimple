package com.jaidensiu.notesimple.canvas

import com.jaidensiu.notesimple.core.PlatformImage

class TileKey(val page: String, val level: Int, val tx: Int, val ty: Int) {
    private val str = "$page|$level|$tx|$ty"
    override fun equals(other: Any?) = other is TileKey && other.str == str
    override fun hashCode() = str.hashCode()
    override fun toString() = str
}

class Tile(val image: PlatformImage, val rev: Long, val bytes: Int)

/**
 * Byte-bounded LRU of rendered tiles. Stale revisions stay drawable until replaced (no flicker after edits).
 * Main-thread only.
 */
class TileCache(private val budgetBytes: Long) {
    private val map = LinkedHashMap<TileKey, Tile>()
    private var bytes = 0L

    fun get(key: TileKey): Tile? = map.remove(key)?.also { map[key] = it }
    fun peek(key: TileKey): Tile? = map[key]

    fun put(key: TileKey, tile: Tile, keep: Set<TileKey>) {
        map.remove(key)?.let {
            bytes -= it.bytes
            it.image.recycle()
        }
        map[key] = tile
        bytes += tile.bytes
        if (bytes <= budgetBytes) return
        // evict least-recently-used tiles that are not on screen
        val it = map.entries.iterator()
        while (bytes > budgetBytes && it.hasNext()) {
            val e = it.next()
            if (e.key in keep) continue
            evict(it, e.value)
        }
    }

    fun removePage(page: String) {
        val it = map.entries.iterator()
        while (it.hasNext()) {
            val e = it.next()
            if (e.key.page == page) evict(it, e.value)
        }
    }

    fun removePagesNotIn(pages: Set<String>) {
        val it = map.entries.iterator()
        while (it.hasNext()) {
            val e = it.next()
            if (e.key.page !in pages) evict(it, e.value)
        }
    }

    /** Takes the tile first: on Kotlin/Native an entry can't be read once removed (ConcurrentModificationException). */
    private fun evict(it: MutableIterator<MutableMap.MutableEntry<TileKey, Tile>>, tile: Tile) {
        it.remove()
        bytes -= tile.bytes
        tile.image.recycle()
    }

    fun clear() {
        map.values.forEach { it.image.recycle() }
        map.clear()
        bytes = 0
    }
}
