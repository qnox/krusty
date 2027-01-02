// WITH_STDLIB
// `super@Outer.f()` to a suspend member from a nested body passes the continuation through the
// outer class's accessor, and the caller resumes after a real suspension.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var pending: Continuation<Unit>? = null
var log = ""

suspend fun pause(): Unit = suspendCoroutineUninterceptedOrReturn { c ->
    pending = c
    COROUTINE_SUSPENDED
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Text(val s: String)

open class Base {
    open suspend fun label(): Text {
        pause()
        return Text("t")
    }

    open suspend fun join(a: String, b: Int): String {
        pause()
        return "$a$b"
    }

    open suspend fun shout(word: Text): Text {
        pause()
        return Text(word.s + "!")
    }

    open suspend fun <T> same(value: T): T {
        pause()
        return value
    }

    open suspend fun mark(value: String) {
        pause()
        log += value
    }
}

interface Named {
    suspend fun name(): String {
        pause()
        return "named"
    }
}

class Outer : Base(), Named {
    override suspend fun join(a: String, b: Int): String = "override"

    override suspend fun <T> same(value: T): T = error("override")

    override suspend fun mark(value: String) {
        log += "override"
    }

    override suspend fun label(): Text = Text("override")

    override suspend fun shout(word: Text): Text = word

    override suspend fun name(): String = "override"

    inner class Inner {
        suspend fun run(): String {
            val first = super<Base>@Outer.join("a", 1)
            super<Base>@Outer.mark("m")
            val boxed = super<Base>@Outer.same(Text("v"))
            val label = super<Base>@Outer.label()
            val shout = super<Base>@Outer.shout(Text("s"))
            val last = super<Base>@Outer.same("g") + boxed.s + label.s + shout.s
            return first + last + super<Named>@Outer.name()
        }
    }

    suspend fun anonymous(): String {
        val nested = object {
            suspend fun run(): String = super<Base>@Outer.join("o", 2)
        }
        return nested.run()
    }
}

fun run(block: suspend () -> String): String {
    var result = "incomplete"
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    while (true) {
        val next = pending ?: break
        pending = null
        next.resume(Unit)
    }
    return result
}

fun box(): String {
    val outer = Outer()
    val result = run { outer.Inner().run() + " " + outer.anonymous() }
    return if (result == "a1gvts!named o2" && log == "m") "OK" else "$result $log"
}
