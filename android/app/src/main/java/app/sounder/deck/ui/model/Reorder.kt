package app.sounder.deck.ui.model

/** Pure list moves for the favorites reorder mode. */
object Reorder {
    /** [list] with the element at [from] moved to index [to]; unchanged if either index is out of range. */
    fun <T> move(list: List<T>, from: Int, to: Int): List<T> {
        if (from !in list.indices || to !in list.indices || from == to) return list
        val out = list.toMutableList()
        val item = out.removeAt(from)
        out.add(to, item)
        return out
    }

    /** Move the element with [id] one step up (-1) or down (+1). */
    fun <T> nudge(list: List<T>, id: T, delta: Int): List<T> {
        val i = list.indexOf(id)
        return if (i < 0) list else move(list, i, (i + delta).coerceIn(0, list.lastIndex))
    }

    /**
     * Keep a local ordering in sync with the server's list: ids that disappeared are dropped, new ids are appended,
     * the local order of the rest is kept. The result has no duplicates.
     */
    fun <T> reconcile(local: List<T>, server: List<T>): List<T> {
        val serverSet = server.toSet()
        val kept = local.filter { it in serverSet }
        val keptSet = kept.toSet()
        return (kept + server.filter { it !in keptSet }).distinct()
    }
}
