// MODULE: library
// FILE: LibraryTag.kt
package librarytags

interface Tag

fun prefix(): String = "O"

// MODULE: main(library)
// FILE: ProgramTag.kt
package librarytags

interface Tag

fun box(): String = prefix() + "K"
