// An override that narrows a generic parameter (`Sink<String>.put(x: String)`) is also called by
// code that holds the object as a `Sink<Any>`. The override takes only what it declares: an argument
// of another type is a `ClassCastException`, in whichever file each class stands, and whether the
// override is its own, inherited, an interface's default, a delegate's or a converted lambda's.

// FILE: declarations.kt
interface Sink<T> { fun put(x: T): String }
interface TextSink : Sink<String> { override fun put(x: String): String = "text" }
interface BoundedSink<T : CharSequence> : Sink<T> { override fun put(x: T): String = "bounded" }

abstract class Base<T> {
    abstract fun put(x: T): String
    open fun two(a: T, b: Int): String = "base"
    abstract var p: T
}

open class Plain {
    open fun put(x: String): String = "plain"
    open var q: String = ""
}

interface Cell<T> {
    var q: T
}

interface Extended<T> {
    var T.size: Int
}

fun putInto(sink: Sink<Any>, x: Any) = sink.put(x)
fun putIntoBase(base: Base<Any>, x: Any) = base.put(x)

// FILE: classes.kt
open class TextBase : Base<String>() {
    override fun put(x: String): String = "base " + x.length
    override fun two(a: String, b: Int): String = "two " + (a.length + b)
    override var p: String = ""
}

class DefaultText : TextSink
class DefaultBounded : BoundedSink<String>
class OwnBounded : BoundedSink<String> { override fun put(x: String): String = "own " + x.length }
class Inherited : Plain(), Sink<String>, Cell<String>
class Delegating(sink: Sink<String>) : Sink<String> by sink
open class Text : Sink<String> { override fun put(x: String): String = "sink " + x.length }

// FILE: main.kt
class InheritedBase : TextBase()
class OverridingBase : TextBase() { override fun put(x: String): String = "again " + x.length }
class InheritedHere : Plain(), Sink<String>, Cell<String>
class InheritedText : Text()
class OverridingText : Text() { override fun put(x: String): String = "over " + x.length }
class BothText : Text(), TextSink { override fun put(x: String): String = "both " + x.length }

class Sizes : Extended<String> {
    var last = 0
    override var String.size: Int
        get() = length
        set(value) { last = length + value }
}

fun interface Converted<T> { fun put(x: T): String }
fun interface TextConverted : TextSink { fun go(): String }

class Held<T>(val value: T)
class HeldSink : Sink<Held<Int>> { override fun put(x: Held<Int>): String = "held " + x.value }
class FunctionSink : Sink<() -> String> { override fun put(x: () -> String): String = x() }
class NullableSink : Sink<String?> { override fun put(x: String?): String = "nullable " + x?.length }

inline fun fails(action: () -> Any?): Boolean = try {
    action()
    false
} catch (e: ClassCastException) {
    true
}

@Suppress("UNCHECKED_CAST")
fun widened(base: TextBase): Base<Any> = base as Base<Any>

@Suppress("UNCHECKED_CAST")
fun box(): String {
    for (base in listOf<TextBase>(TextBase(), InheritedBase(), OverridingBase())) {
        val wide = widened(base)
        if (!fails { putIntoBase(wide, 1) }) return "base: " + base.put("")
        if (!fails { wide.two(1, 1) }) return "two: " + base.put("")
        if (!fails { wide.p = 1 }) return "p: " + base.put("")
        if (putIntoBase(wide, "abc") != base.put("abc")) return "base argument"
        if (wide.two("abc", 1) != "two 4") return "two argument"
        wide.p = "value"
        if (base.p != "value") return "p argument"
    }

    val sinks = listOf<Sink<String>>(
        DefaultText(), DefaultBounded(), OwnBounded(), Inherited(), InheritedHere(), Text(), InheritedText(),
        OverridingText(), BothText(), Delegating(Text()), TextConverted { "go" },
        object : Sink<String> { override fun put(x: String): String = "object " + x.length },
    )
    for ((index, sink) in sinks.withIndex()) {
        val wide = sink as Sink<Any>
        if (!fails { putInto(wide, 1) }) return "sink $index"
        if (!fails { wide.put(1) }) return "sink $index here"
        if (putInto(wide, "abc") != sink.put("abc")) return "sink $index argument"
    }
    if (!fails { (OwnBounded() as BoundedSink<CharSequence>).put(StringBuilder("a")) }) return "bounded"

    for (cell in listOf<Cell<String>>(Inherited(), InheritedHere())) {
        if (!fails { (cell as Cell<Any>).q = 1 }) return "cell"
        cell.q = "cell"
        if (cell.q != "cell") return "cell argument"
    }

    val sizes = Sizes()
    with(sizes as Extended<Any>) {
        if (!fails { 1.size }) return "extended get"
        if (!fails { 1.size = 1 }) return "extended set"
        "abc".size = 1
        if ("abc".size != 3 || sizes.last != 4) return "extended argument"
    }

    val converted = Converted<String> { "converted " + it.length } as Converted<Any>
    if (!fails { converted.put(1) }) return "converted"
    if (converted.put("abc") != "converted 3") return "converted argument"

    if (!fails { (HeldSink() as Sink<Any>).put("a") }) return "held"
    if ((HeldSink() as Sink<Any>).put(Held(1)) != "held 1") return "held argument"
    if (!fails { (FunctionSink() as Sink<Any>).put("a") }) return "function"
    if ((FunctionSink() as Sink<Any>).put({ "called" }) != "called") return "function argument"
    if (!fails { (NullableSink() as Sink<Any?>).put(1) }) return "nullable"
    if ((NullableSink() as Sink<Any?>).put(null) != "nullable null") return "null argument"
    return "OK"
}
