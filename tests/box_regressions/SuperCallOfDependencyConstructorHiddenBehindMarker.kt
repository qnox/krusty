// A dependency constructor whose parameter is a value class is private behind a
// `DefaultConstructorMarker` overload; a subclass's `super(...)` call, primary or secondary,
// reaches it through that overload as a construction does.
// MODULE: lib
import kotlin.jvm.JvmInline

@JvmInline
value class Tag(val value: String)

open class Base(val tag: Tag)

// MODULE: main(lib)
class Child : Base(Tag("z"))

class Other(text: String) : Base(Tag(text)) {
    constructor() : this("d")
}

fun box(): String {
    val child = Child()
    val other = Other()
    return if (child.tag.value == "z" && other.tag.value == "d") "OK" else "Fail: ${child.tag.value} ${other.tag.value}"
}
