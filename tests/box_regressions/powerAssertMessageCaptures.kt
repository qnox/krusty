// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
// BUILT_IN_PLUGINS
// The plugin host cannot run on a message literal yet, so the JVM compiles this with krusty's
// built-in version.
fun first(error: IllegalArgumentException): String = "${error.message}".substringBefore('\n')

fun both(a: Int, b: Int): String {
    val local = "local"
    try {
        require(a == 2 || b == 1) { "$local $a $b" }
    } catch (e: IllegalArgumentException) {
        return first(e)
    }
    return "passed"
}

class Named {
    fun name(): String = "member"

    fun check(n: Int): String {
        try {
            require(n > 0) { name() }
        } catch (e: IllegalArgumentException) {
            return first(e)
        }
        return "passed"
    }
}

fun reassigned(n: Int): String {
    var word = "first"
    word = "second"
    try {
        require(n > 0) { word }
    } catch (e: IllegalArgumentException) {
        return first(e)
    }
    return "passed"
}

fun box(): String {
    val actual = listOf(both(1, 2), both(2, 0), both(0, 1), Named().check(0), reassigned(0))
    val expected = listOf("local 1 2", "passed", "passed", "member", "second")
    return if (actual == expected) "OK" else "FAIL: $actual"
}
