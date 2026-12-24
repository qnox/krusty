// A library function reads an object and calls its member. A program linked against the library's
// KLIB runs the function body as the library wrote it, through the object the library declares.
// MODULE: lib
object Single {
    fun origin(): String = "library"
}

fun libraryObjectRead(): String = Single.origin()

// MODULE: main(lib)
fun box(): String {
    if (libraryObjectRead() != "library") return "library object read: ${libraryObjectRead()}"
    if (Single.origin() != "library") return "object"
    return "OK"
}
