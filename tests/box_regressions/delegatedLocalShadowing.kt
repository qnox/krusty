// Plain locals and delegated locals shadow each other in true lexical nesting order across
// blocks, local functions, lambdas, anonymous objects, invokes, `when (val x = x)`, and `++`.
import kotlin.reflect.KProperty

private sealed interface State {
    data class Ready(val tag: String) : State
    object Idle : State
}

private class IntBox(var current: Int) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): Int = current
    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: Int) {
        current = value
    }
}

fun testWhenSubjectShadowing(flag: Boolean): String {
    val implementationState: State by lazy {
        if (flag) State.Ready("ok") else State.Idle
    }
    fun check(): String =
        when (val implementationState = implementationState) {
            is State.Ready -> implementationState.tag
            State.Idle -> "idle"
        }
    return check()
}

fun testPlainShadowsDelegate(): String {
    val x by lazy { "delegated" }
    val inner = run {
        val x = "plain"
        fun localRead(): String = x
        val lambdaRead: () -> String = { x }
        val objRead = object {
            fun read(): String = x
        }
        "$x:${localRead()}:${lambdaRead()}:${objRead.read()}"
    }
    if (inner != "plain:plain:plain:plain") return "fail inner plain: $inner"
    if (x != "delegated") return "fail outer delegate: $x"
    return "OK"
}

fun testDelegateShadowsPlain(): String {
    val y = "outer-plain"
    val inner = run {
        val y by lazy { "inner-del" }
        fun localRead(): String = y
        val lambdaRead: () -> String = { y }
        val objRead = object {
            fun read(): String = y
        }
        "$y:${localRead()}:${lambdaRead()}:${objRead.read()}"
    }
    if (inner != "inner-del:inner-del:inner-del:inner-del") return "fail inner del: $inner"
    if (y != "outer-plain") return "fail outer plain: $y"
    return "OK"
}

fun testMutableShadowingAndIncrements(): String {
    var count by IntBox(10)
    val innerCount = run {
        var count = 1
        count = 5
        val pre = count++
        val post = ++count
        fun readInner(): Int = count
        "$pre:$post:${readInner()}"
    }
    if (innerCount != "5:7:7") return "fail inner count: $innerCount"
    if (count != 10) return "fail outer delegated count: $count"

    var k = 3
    val innerK = run {
        var k by IntBox(20)
        val pre = k++
        val post = ++k
        "$pre:$post:$k"
    }
    if (innerK != "20:22:22") return "fail inner k: $innerK"
    if (k != 3) return "fail outer plain k: $k"
    return "OK"
}

fun testInvokeShadowing(): String {
    val fn by lazy { { "del" } }
    val inner = run {
        val fn = { "plain" }
        fn()
    }
    if (inner != "plain") return "fail inner invoke: $inner"
    if (fn() != "del") return "fail outer invoke: ${fn()}"
    return "OK"
}

fun box(): String {
    if (testWhenSubjectShadowing(true) != "ok") return "fail when ready"
    if (testWhenSubjectShadowing(false) != "idle") return "fail when idle"
    val r1 = testPlainShadowsDelegate()
    if (r1 != "OK") return r1
    val r2 = testDelegateShadowsPlain()
    if (r2 != "OK") return r2
    val r3 = testMutableShadowingAndIncrements()
    if (r3 != "OK") return r3
    val r4 = testInvokeShadowing()
    if (r4 != "OK") return r4
    return "OK"
}
