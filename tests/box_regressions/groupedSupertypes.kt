interface Marker

open class Base<T>(val value: T)

class Grouped : (Base<String>)("OK"), (Marker)

class Waiting : suspend (() -> Int) {
    override suspend fun invoke(): Int = 1
}

class Annotated : (@Suppress("x") Marker)

class Bare : (@Suppress Marker)

class AnnotatedSuperclass : (@Suppress("x") Base<String>)("OK")

class AnnotatedFunction : (@Suppress("x") (() -> Int)) {
    override fun invoke(): Int = 1
}

class Nested : (@Suppress("x") (@Suppress("y") Marker))

fun box(): String {
    val later: suspend (() -> Int) = Waiting()
    val marked: Marker = Grouped()
    val annotated: List<Marker> = listOf(Annotated(), Bare(), Nested())
    if (annotated.size != 3 || AnnotatedFunction()() != 1) return "fail annotated"
    if (AnnotatedSuperclass().value != "OK") return "fail superclass"
    return (marked as Grouped).value
}

@Deprecated("gone", level = DeprecationLevel.ERROR)
open class Old

class Quiet : @Suppress("DEPRECATION_ERROR") (Old)()
