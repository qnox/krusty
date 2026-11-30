// PLATFORM-SPECIFIC: reading a constant of an enum a dependency declares from a source module is
// realized only by the KLIB body route (the library's bodies come from the KLIB krusty writes), so
// the box corpus, which also compiles each program as one source unit, does not own this program.
// A library's top-level functions read constants of an enum class another library declares: they
// return a constant, compare a value with one, and choose between two. A program linked against the
// library's KLIB runs each body as the library wrote it.
// MODULE: lib
// FILE: Library.kt
package fixture

fun hidden(): DeprecationLevel = DeprecationLevel.HIDDEN

fun isError(level: DeprecationLevel): Boolean = level === DeprecationLevel.ERROR

fun pick(error: Boolean): DeprecationLevel =
    if (error) DeprecationLevel.ERROR else DeprecationLevel.WARNING

fun nameOfWarning(): String = DeprecationLevel.WARNING.name

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (hidden().name != "HIDDEN") return "hidden"
    if (!isError(pick(true))) return "error"
    if (isError(pick(false))) return "warning"
    if (pick(true).name != "ERROR") return "pick true"
    if (pick(false).name != "WARNING") return "pick false"
    if (nameOfWarning() != "WARNING") return "name"
    return "OK"
}
