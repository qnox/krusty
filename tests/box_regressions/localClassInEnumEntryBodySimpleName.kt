// A local class declared in a function of an enum entry body. Kotlin gives the entry body no
// qualified name, so the class has none either, but its simple name is still its own source name.
package regression.enumentrylocal

enum class Kind {
    FIRST {
        override fun localName(): String? {
            class Local
            return Local::class.simpleName
        }
    };

    abstract fun localName(): String?
}

fun box(): String {
    val name = Kind.FIRST.localName()
    return if (name == "Local") "OK" else "fail: $name"
}
