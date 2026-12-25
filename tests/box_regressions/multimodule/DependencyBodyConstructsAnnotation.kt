// MODULE: lib
annotation class Tag(val name: String)
fun tagName(): String {
    val tag = Tag("OK")
    return if (tag == Tag("OK") && tag != Tag("other")) tag.name else "fail"
}
// MODULE: main(lib)
fun box(): String = tagName()
