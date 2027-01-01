// OPTIONAL_JVM_INLINE_ANNOTATION
// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS
// An interface's property accessor answers a value class where the property it overrides declares a
// type parameter. A class inheriting the accessor is read through both types.
interface Named<T> {
    val constant: T
    val computed: T
    var changing: T
    fun called(): T
}

var changed = ""

interface UnsignedNamed : Named<UInt> {
    override val constant get() = 1u
    override val computed: UInt get() = called() + 1u
    override var changing: UInt
        get() = 3u
        set(value) {
            changed += "$value "
        }

    override fun called(): UInt = 4u
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Text(val text: String)

interface TextNamed : Named<Text> {
    override val constant get() = Text("a")
    override val computed: Text get() = Text(called().text + "b")
    override var changing: Text
        get() = Text("c")
        set(value) {
            changed += "${value.text} "
        }

    override fun called(): Text = Text("d")
}

class Unsigned : UnsignedNamed
open class Between : UnsignedNamed
class ThroughClass : Between()
class Overriding : Between() {
    override val constant: UInt get() = 9u
}

class Texts : TextNamed
object Single : TextNamed

fun <T> read(named: Named<T>, value: T): String {
    named.changing = value
    return "${named.constant} ${named.computed} ${named.changing} ${named.called()}"
}

fun box(): String {
    for (named in listOf(Unsigned(), Between(), ThroughClass())) {
        if (read(named, 7u) != "1 5 3 4") return "unsigned: " + read(named, 7u)
        if (named.constant + named.computed + named.changing != 9u) return "unsigned direct"
    }
    if (read(Overriding(), 7u) != "9 5 3 4") return "overriding: " + read(Overriding(), 7u)
    for (named in listOf(Texts(), Single)) {
        val answers = read(named, Text("e"))
        if (answers != "Text(text=a) Text(text=db) Text(text=c) Text(text=d)") return "text: $answers"
        if (named.constant.text + named.computed.text != "adb") return "text direct"
    }
    return if (changed == "7 7 7 7 e e ") "OK" else "changed: $changed"
}
