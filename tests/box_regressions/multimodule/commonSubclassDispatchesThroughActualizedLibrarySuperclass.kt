// LANGUAGE: +MultiPlatformProjects

// MODULE: lib-common

// MODULE: lib-inter()()(lib-common)
interface Output {
    fun text(): String
}

open class Ancestor(protected val prefix: String) : Output {
    override fun text(): String = prefix
}

open class LibraryCarrier(prefix: String) : Ancestor(prefix) {
    override fun text(): String = super.text() + "K"
}

// MODULE: lib-platform()()(lib-inter)

// MODULE: app-common(lib-common)
expect open class PublicCarrier(prefix: String) {
    open fun text(): String
}

class Leaf(prefix: String) : PublicCarrier(prefix) {
    override fun text(): String = super.text()
}

// MODULE: app-inter(lib-inter)()(app-common)
actual typealias PublicCarrier = LibraryCarrier

// MODULE: app-platform(lib-platform)()(app-inter)
fun box(): String {
    val leaf = Leaf("O")
    val output: Output = leaf
    if (leaf.text() != "OK") return "common override"
    if (output.text() != "OK") return "library interface"
    return "OK"
}
