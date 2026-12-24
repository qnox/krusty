// LANGUAGE: +ContextParameters
// WITH_STDLIB
import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

// A lifted local function takes its own context parameters and extension receiver first, then
// what it captures, then its value parameters.

class Item(val name: String)
class Scope(val tag: String)

fun contextualExtension(label: String): String {
    var calls = 0
    context(scope: Scope)
    fun Item.render(value: Int): String {
        calls += 1
        return name + label + scope.tag + value
    }
    fun Item.plain(value: Int): String = name + label + value
    return with(Scope("s")) { Item("a").render(1) } + Item("b").plain(2) + calls
}

class Holder(val prefix: String) {
    fun member(label: String): String {
        var calls = 0
        fun Item.withThis(value: Int): String {
            calls++
            return prefix + name + label + value
        }
        fun withoutReceiver(value: Int): String = prefix + label + value
        return Item("c").withThis(3) + withoutReceiver(4) + calls
    }
}

fun String.outerReceiver(label: String): String {
    fun Item.readsOuter(value: Int): String = name + this@outerReceiver + label + value
    return Item("d").readsOuter(5)
}

context(outer: Scope)
fun outerContext(label: String): String {
    context(inner: Scope)
    fun Item.both(value: Int): String = name + outer.tag + inner.tag + label + value
    return with(Scope("i")) { Item("e").both(6) }
}

fun defaults(label: String): String {
    fun Item.defaulted(value: Int = 7, suffix: String = "x"): String = name + label + value + suffix
    context(scope: Scope)
    fun Item.contextDefaulted(value: Int = 8): String = name + scope.tag + label + value
    return Item("f").defaulted() + Item("g").defaulted(9) + Item("h").defaulted(1, "y") +
        with(Scope("t")) { Item("i").contextDefaulted() }
}

fun references(label: String): String {
    fun Item.referenced(value: Int): String = name + label + value
    val unbound: Item.(Int) -> String = Item::referenced
    val bound = Item("j")::referenced
    return Item("k").unbound(10) + bound(11)
}

fun tailRecursive(label: String): String {
    tailrec fun Item.count(value: Int, acc: String): String =
        if (value == 0) acc + name + label else count(value - 1, acc + value)
    return Item("l").count(3, "")
}

suspend fun suspending(label: String): String {
    suspend fun Item.suspended(value: Int): String = name + label + value
    return Item("m").suspended(12)
}

class Completion : Continuation<String> {
    var value = ""
    override val context: CoroutineContext get() = EmptyCoroutineContext
    override fun resumeWith(result: Result<String>) {
        value = result.getOrThrow()
    }
}

fun box(): String {
    val completion = Completion()
    suspend { suspending("S") }.startCoroutine(completion)
    val results = listOf(
        contextualExtension("L") to "aLs1bL21",
        Holder("p").member("M") to "pcM3pM41",
        "o".outerReceiver("R") to "doR5",
        with(Scope("u")) { outerContext("C") } to "euiC6",
        defaults("D") to "fD7xgD9xhD1yitD8",
        references("F") to "kF10jF11",
        tailRecursive("T") to "321lT",
        completion.value to "mS12",
    )
    for ((actual, expected) in results) {
        if (actual != expected) return "Fail: $actual != $expected"
    }
    return "OK"
}
