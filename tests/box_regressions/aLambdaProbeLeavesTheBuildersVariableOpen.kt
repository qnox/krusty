// WITH_STDLIB
// Inside a builder, choosing between `flatMap`'s overloads by the lambda's result analyzes the
// lambda first. That analysis must not bound the builder's type variable by `flatMap`'s own `R`.

fun <L> only(value: L): List<L> = listOf(value)

fun built(): List<String> = buildList {
    flatMap { only(it) }
    add("OK")
}

fun box(): String = built().single()
