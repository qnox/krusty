// A dependency constructor whose parameter is a value class is private behind a
// `DefaultConstructorMarker` overload; a subclass's `super(...)` call, primary or secondary,
// reaches it through that overload as a construction does.
// MODULE: lib
OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val value: String)

open class Base(val tag: Tag)

// MODULE: main(lib)
class Child : Base(Tag("z"))

class Other(text: String) : Base(Tag(text)) {
    constructor() : this("d")
}

class Secondary : Base {
    constructor(text: String) : super(Tag(text))
    constructor() : this("k")
}

fun box(): String {
    val child = Child()
    val other = Other()
    val secondary = Secondary("p")
    val secondaryDefault = Secondary()
    return if (
        child.tag.value == "z" &&
        other.tag.value == "d" &&
        secondary.tag.value == "p" &&
        secondaryDefault.tag.value == "k"
    ) {
        "OK"
    } else {
        "Fail: ${child.tag.value} ${other.tag.value} ${secondary.tag.value} ${secondaryDefault.tag.value}"
    }
}
