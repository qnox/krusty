// MODULE: lib
// FILE: assertions.kt
// A library family whose generic overload and concrete overload take the same parameter once the
// call instantiates the generic one (`Truth.assertThat` over `T : Comparable<*>` and `Boolean?`).
// The concrete declaration is the more specific one, so its result type, which alone has `isTrue`,
// is what a dependent declaration with an inferred return type sees.
open class Subject(val actual: Any?) {
    fun isEqualTo(expected: Any?): String = if (actual == expected) "OK" else "isEqualTo:$actual"
}

class ComparableSubject<T : Comparable<*>>(actual: T?) : Subject(actual)

class BooleanSubject(actual: Boolean?) : Subject(actual) {
    fun isTrue(): String = if (actual == true) "OK" else "isTrue:$actual"
}

class StringSubject(actual: String?) : Subject(actual) {
    fun isEmpty(): String = if (actual == "") "OK" else "isEmpty:$actual"
}

object Truth {
    fun assertThat(actual: Any?): Subject = Subject(actual)

    fun <T : Comparable<*>> assertThat(actual: T?): ComparableSubject<T> = ComparableSubject(actual)

    fun assertThat(actual: Boolean?): BooleanSubject = BooleanSubject(actual)

    fun assertThat(actual: String?): StringSubject = StringSubject(actual)
}

// MODULE: main(lib)
// FILE: main.kt
import Truth.assertThat

fun booleanFact() = assertThat(true).isTrue()

fun stringFact() = assertThat("").isEmpty()

fun comparableFact() = assertThat(1).isEqualTo(1)

fun inLambdaTail(): String {
    var result = "not run"
    run { result = assertThat(true).isTrue() }
    return result
}

fun box(): String {
    val results = listOf(booleanFact(), stringFact(), comparableFact(), inLambdaTail())
    return results.firstOrNull { it != "OK" } ?: "OK"
}
