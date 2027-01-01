// A library's classes declare `val` properties delegated to `lazy`, to a delegate class that reads
// the property's name, and a library class overrides an interface's property by a delegate and is
// subclassed by the consumer. The library is written as a KLIB whose bodies a consumer links.
// MODULE: lib
import kotlin.reflect.KProperty

interface Named {
    val size: Int
}

open class Lazily(private val name: String) : Named {
    override val size: Int by lazy { name.length }
}

class Constant(private val value: Int) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): Int = value
}

class Echo {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = property.name
}

class Fixed {
    val answer: Int by Constant(42)
    val label: String by Echo()
}

// MODULE: main(lib)
class Plain : Lazily("abcdef")

class Own : Lazily("a") {
    override val size: Int get() = 42
}

fun box(): String {
    val fixed = Fixed()
    if (fixed.answer != 42) return "answer: ${fixed.answer}"
    if (fixed.label != "label") return "label: ${fixed.label}"
    if (Plain().size != 6) return "plain: ${Plain().size}"
    val own: Lazily = Own()
    if (own.size != 42) return "own: ${own.size}"
    val named: Named = own
    if (named.size != 42) return "named: ${named.size}"
    if ((Plain() as Named).size != 6) return "plain via interface: ${(Plain() as Named).size}"
    return "OK"
}
