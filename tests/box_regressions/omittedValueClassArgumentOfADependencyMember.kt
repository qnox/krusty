// WITH_STDLIB
// A call that leaves out a value-class argument of another module's function passes the zero of the
// value class's carrier to its `$default` stub.
// MODULE: lib
// FILE: lib.kt
import kotlin.jvm.JvmInline
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

@JvmInline
value class Count(val value: Int)

@JvmInline
value class Ratio(val value: Double)

@JvmInline
value class Label(val value: String)

abstract class Base {
    fun timed(retry: Int = 0, timeout: Duration = 60.seconds, block: () -> String): String =
        "${block()}$retry/$timeout"

    fun counted(count: Count = Count(2), size: UInt = 3u, ratio: Ratio = Ratio(0.5)): String =
        "${count.value}/$size/${ratio.value}"

    fun labelled(label: Label = Label("l")): String = label.value

    suspend fun delayed(timeout: Duration = 8.seconds): String = "$timeout"
}

interface Waiter {
    fun await(timeout: Duration = 5.seconds): String = "$timeout"
}

fun top(timeout: Duration = 7.seconds): String = "$timeout"

class Holder(val timeout: Duration = 9.seconds)

abstract class Loader(val rule: String = "r", val timeout: Duration = 4.seconds, val count: Count = Count(1))

// MODULE: main(lib)
// FILE: main.kt
import kotlin.coroutines.*
class Derived : Base(), Waiter

class Loading : Loader()

class Named(rule: String) : Loader(rule)

class Secondary : Loader {
    constructor() : super()
}

fun run(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    val derived = Derived()
    var delayed = ""
    run { delayed = derived.delayed() }
    val result = listOf(
        derived.timed { "t" },
        derived.counted(),
        derived.labelled(),
        derived.await(),
        top(),
        Holder().timeout.toString(),
        delayed,
        Loading().let { "${it.rule}/${it.timeout}/${it.count.value}" },
        "${Named("n").timeout}",
        "${Secondary().timeout}",
        "${object : Loader() {}.timeout}",
    ).joinToString(" ")
    return if (result == "t0/1m 2/3/0.5 l 5s 7s 9s 8s r/4s/1 4s 4s 4s") "OK" else result
}
