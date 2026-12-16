import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class ScopeCtx(val prefix: String)

class PipelineCall(val uri: String)

class PluginBuilder {
    var recorded: String = ""

    fun onRender(block: ScopeCtx.() -> String): String =
        ScopeCtx("zero").block()

    fun onRender(block: ScopeCtx.(String) -> String): String =
        ScopeCtx("one").block("a")

    fun onRender(block: ScopeCtx.(String, Any) -> String): String =
        ScopeCtx("two").block("a", 42)

    fun onCallRespond(block: suspend ScopeCtx.(PipelineCall) -> Unit) {
        var done = false
        val body: suspend () -> Unit = { ScopeCtx("s1").block(PipelineCall("/one")) }
        body.startCoroutine(object : Continuation<Unit> {
            override val context = EmptyCoroutineContext
            override fun resumeWith(result: Result<Unit>) {
                result.getOrThrow()
                done = true
            }
        })
        if (!done) error("not completed")
    }

    fun onCallRespond(block: suspend ScopeCtx.(PipelineCall, Any) -> Unit) {
        var done = false
        val body: suspend () -> Unit = { ScopeCtx("s2").block(PipelineCall("/two"), 99) }
        body.startCoroutine(object : Continuation<Unit> {
            override val context = EmptyCoroutineContext
            override fun resumeWith(result: Result<Unit>) {
                result.getOrThrow()
                done = true
            }
        })
        if (!done) error("not completed")
    }
}

fun PluginBuilder.convertResponseBody() = onCallRespond { call, subject ->
    recorded = "$prefix:${call.uri}:$subject"
}

fun PluginBuilder.convertSingleCall() = onCallRespond { call ->
    recorded = "$prefix:${call.uri}"
}

fun topDispatch(block: ScopeCtx.() -> String): String = ScopeCtx("t0").block()

fun topDispatch(block: ScopeCtx.(String) -> String): String = ScopeCtx("t1").block("p")

fun topDispatch(block: ScopeCtx.(String, Int) -> String): String = ScopeCtx("t2").block("p", 7)

val topZero = topDispatch { -> "$prefix:0" }
val topOne = topDispatch { s -> "$prefix:$s" }
val topTwo = topDispatch { s, n -> "$prefix:$s:$n" }

val functionValue: (ScopeCtx, String) -> String = { ctx, s -> "${ctx.prefix}:$s:val" }
val topByValue = topDispatch(functionValue)

fun takeFunction(f: (String) -> Int): Int = f("OK")
val anonReceiverVal = takeFunction(fun String.(): Int = length)

fun takeNumber(f: () -> Number): Number = f()
val anonNumberVal = takeNumber(fun(): Int = 7)
val lambdaNumberVal = takeNumber { 8 }

fun takeNested(f: () -> (() -> CharSequence)): CharSequence = f()()
val lambdaNestedVal = takeNested { { "nested" } }

fun shapePair(block: ScopeCtx.(Int) -> String): String = ScopeCtx("recv").block(5)
fun shapePair(tag: String = "plain", block: (ScopeCtx, Int) -> String): String =
    block(ScopeCtx(tag), 6)

fun shapePairPlainFirst(block: (ScopeCtx, Int) -> String): String =
    block(ScopeCtx("plain"), 6)
fun shapePairPlainFirst(tag: String = "recv", block: ScopeCtx.(Int) -> String): String =
    ScopeCtx(tag).block(5)

class ConfigBox<T>
fun pickConfig(f: (ConfigBox<Int>) -> String): String = "int:" + f(ConfigBox())
fun <U> pickConfig(tag: String = "g", f: (ConfigBox<U>) -> String): String =
    "$tag:" + f(ConfigBox())
fun <T> outerPick(): String = pickConfig { c: ConfigBox<T> -> "ok" }

fun box(): String {
    val b = PluginBuilder()
    val r0 = b.onRender { -> "$prefix:0" }
    if (r0 != "zero:0") return "r0:$r0"
    val r1 = b.onRender { s -> "$prefix:$s" }
    if (r1 != "one:a") return "r1:$r1"
    val r2 = b.onRender { s, v -> "$prefix:$s:$v" }
    if (r2 != "two:a:42") return "r2:$r2"

    b.convertResponseBody()
    if (b.recorded != "s2:/two:99") return "s2:${b.recorded}"
    b.convertSingleCall()
    if (b.recorded != "s1:/one") return "s1:${b.recorded}"

    if (topZero != "t0:0") return "topZero:$topZero"
    if (topOne != "t1:p") return "topOne:$topOne"
    if (topTwo != "t2:p:7") return "topTwo:$topTwo"
    if (topByValue != "t1:p:val") return "topByValue:$topByValue"
    if (anonReceiverVal != 2) return "anonRecv:$anonReceiverVal"
    if (anonNumberVal != 7 || lambdaNumberVal != 8) return "num:$anonNumberVal:$lambdaNumberVal"
    if (lambdaNestedVal != "nested") return "nested:$lambdaNestedVal"

    val sp1 = shapePair { n -> "$prefix:$n" }
    val sp2 = shapePair { ctx, n -> "${ctx.prefix}:$n" }
    val sp3 = shapePairPlainFirst { n -> "$prefix:$n" }
    val sp4 = shapePairPlainFirst { ctx, n -> "${ctx.prefix}:$n" }
    if (sp1 != "recv:5" || sp2 != "plain:6" || sp3 != "recv:5" || sp4 != "plain:6") {
        return "shapePair:$sp1:$sp2:$sp3:$sp4"
    }

    val rT = outerPick<String>()
    val rInt = pickConfig { c: ConfigBox<Int> -> "ok" }
    if (rT != "g:ok" || rInt != "int:ok") return "rigid:$rT:$rInt"
    return "OK"
}
