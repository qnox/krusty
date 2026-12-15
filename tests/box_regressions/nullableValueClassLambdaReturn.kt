import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

OPTIONAL_JVM_INLINE_ANNOTATION
value class I(val v: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val s: String?)

fun nullableI(b: Boolean): I? = if (b) I(11) else null
fun nullableS(b: Boolean): S? = if (b) S("s11") else null
fun nullableN(b: Boolean): N? = if (b) N(null) else null

fun <R> invoke(f: () -> R): R = f()

fun testNullLiterals(): String {
    val a: I? = invoke<I?> { null }
    val b: S? = invoke<S?> { null }
    val c: N? = invoke<N?> { null }
    if (a != null || b != null || c != null) return "fail-null"
    return "OK"
}

fun testNonNullInNullable(): String {
    val a: I? = invoke<I?> { I(1) }
    val b: S? = invoke<S?> { S("a") }
    val c1: N? = invoke<N?> { N(null) }
    val c2: N? = invoke<N?> { N("b") }
    if (a?.v != 1 || b?.s != "a" || c1 == null || c1.s != null || c2?.s != "b") {
        return "fail-nonnull"
    }
    return "OK"
}

fun testBranches(flag: Boolean): String {
    val a: I? = invoke<I?> { if (flag) I(2) else null }
    val b: S? = invoke<S?> { if (flag) S("c") else null }
    val c: N? = invoke<N?> { if (flag) N(null) else null }
    if (flag) {
        if (a?.v != 2 || b?.s != "c" || c == null || c.s != null) return "fail-branch-true"
    } else {
        if (a != null || b != null || c != null) return "fail-branch-false"
    }
    return "OK"
}

fun testCalls(flag: Boolean): String {
    val a: I? = invoke<I?> { nullableI(flag) }
    val b: S? = invoke<S?> { nullableS(flag) }
    val c: N? = invoke<N?> { nullableN(flag) }
    if (flag) {
        if (a?.v != 11 || b?.s != "s11" || c == null || c.s != null) return "fail-call-true"
    } else {
        if (a != null || b != null || c != null) return "fail-call-false"
    }
    return "OK"
}

fun testLabeledReturns(flag: Boolean): String {
    val a: I? = invoke<I?> {
        if (!flag) return@invoke null
        I(3)
    }
    val b: S? = invoke<S?> {
        if (!flag) return@invoke S("d")
        null
    }
    val c: N? = invoke<N?> {
        if (!flag) return@invoke N(null)
        null
    }
    if (flag) {
        if (a?.v != 3 || b != null || c != null) return "fail-label-true"
    } else {
        if (a != null || b?.s != "d" || c == null || c.s != null) return "fail-label-false"
    }
    return "OK"
}

interface SuspendResolver {
    suspend fun resolve(s: S): S?
}

fun <T> holdSuspend(block: suspend () -> T): suspend () -> T = block
fun inferredSuspend(resolver: SuspendResolver) = holdSuspend { resolver.resolve(S("ok")) }
fun declaredSuspend(resolver: SuspendResolver): suspend () -> S? = { resolver.resolve(S("ok")) }

private class DelayedResolver : SuspendResolver {
    private var waiting: Continuation<Unit>? = null
    private var nextValue: S? = null
    override suspend fun resolve(s: S): S? {
        suspendCoroutineUninterceptedOrReturn<Unit> {
            waiting = it
            COROUTINE_SUSPENDED
        }
        return nextValue
    }
    fun finish(value: S?) {
        val step = waiting ?: throw IllegalStateException("missing continuation")
        waiting = null
        nextValue = value
        step.resumeWith(Result.success(Unit))
    }
}

private class SuspendCompletion : Continuation<S?> {
    override val context = EmptyCoroutineContext
    var value: Any? = null
    var completed = false
    override fun resumeWith(result: Result<S?>) {
        value = result.getOrThrow()
        completed = true
    }
}

private fun checkSuspendResult(
    block: suspend () -> S?,
    resolver: DelayedResolver,
    expected: S?,
): Boolean {
    val completion = SuspendCompletion()
    block.startCoroutine(completion)
    if (completion.completed) return false
    resolver.finish(expected)
    return completion.completed && completion.value == expected
}

fun testSuspendLambdas(): String {
    val resolver = DelayedResolver()
    if (!checkSuspendResult(inferredSuspend(resolver), resolver, S("resumed"))) {
        return "fail-suspend-inferred-value"
    }
    if (!checkSuspendResult(inferredSuspend(resolver), resolver, null)) {
        return "fail-suspend-inferred-null"
    }
    if (!checkSuspendResult(declaredSuspend(resolver), resolver, S("resumed"))) {
        return "fail-suspend-declared-value"
    }
    if (!checkSuspendResult(declaredSuspend(resolver), resolver, null)) {
        return "fail-suspend-declared-null"
    }
    return "OK"
}

fun box(): String {
    for (r in listOf(
        testNullLiterals(),
        testNonNullInNullable(),
        testBranches(true),
        testBranches(false),
        testCalls(true),
        testCalls(false),
        testLabeledReturns(true),
        testLabeledReturns(false),
        testSuspendLambdas(),
    )) {
        if (r != "OK") return r
    }
    return "OK"
}
