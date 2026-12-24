// MODULE: lib
// FILE: Library.kt
package fixtures

class TextPayload(val text: String)

class SuspendAction : suspend (String) -> TextPayload {
    override suspend fun invoke(input: String): TextPayload = TextPayload("fn:$input")
}

open class DepBase {
    open suspend fun fetch(tag: String): TextPayload = TextPayload("dep:$tag")
}

interface DepGeneric<T> {
    suspend fun produce(input: T): T
}

class DepConcrete : DepGeneric<TextPayload> {
    override suspend fun produce(input: TextPayload): TextPayload =
        TextPayload("gen:${input.text}")
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

interface LocalIface {
    suspend fun fetch(tag: String): TextPayload
}

class LocalSub : DepBase(), LocalIface {
    override suspend fun fetch(tag: String): TextPayload = TextPayload("local:$tag")
}

suspend fun runChecks(): String {
    val action: suspend (String) -> TextPayload = SuspendAction()
    val a = action("a").text
    if (a != "fn:a") return "fail action: $a"

    val base: DepBase = DepBase()
    val b = base.fetch("b").text
    if (b != "dep:b") return "fail base: $b"

    val sub: LocalIface = LocalSub()
    val s = sub.fetch("s").text
    if (s != "local:s") return "fail sub: $s"

    val gen: DepGeneric<TextPayload> = DepConcrete()
    val c = gen.produce(TextPayload("c")).text
    if (c != "gen:c") return "fail generic: $c"

    return "OK"
}

fun box(): String {
    var result = "did not complete"
    val body: suspend () -> String = { runChecks() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}
