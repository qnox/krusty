// MODULE: lib
// FILE: Library.kt
package fixtures

class Journal {
    val entries = StringBuilder()
}

inline fun <R> tracked(journal: Journal, block: () -> R): R =
    try {
        block()
    } finally {
        journal.entries.append("t")
    }

class Owner(private val journal: Journal, var watcher: StringBuilder?) {
    private inline fun <T> guarded(block: () -> T): T {
        try {
            return tracked(journal) { block() }
        } catch (e: Throwable) {
            journal.entries.append("!")
            throw e
        }
    }

    private fun note(text: String) {
        watcher?.append(text)
    }

    fun release(name: String) {
        guarded { note(name) }
        guarded { note("done") }
    }
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    val journal = Journal()
    val log = StringBuilder()
    Owner(journal, log).release("a")
    return if (log.toString() == "adone" && journal.entries.toString() == "tt") "OK" else "$log/${journal.entries}"
}
