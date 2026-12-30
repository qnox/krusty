interface Marker

open class Base<T>(val value: T)

class Grouped : (Base<String>)("OK"), (Marker)

class Waiting : suspend (() -> Int) {
    override suspend fun invoke(): Int = 1
}

fun box(): String {
    val later: suspend (() -> Int) = Waiting()
    val marked: Marker = Grouped()
    return (marked as Grouped).value
}

@Deprecated("gone", level = DeprecationLevel.ERROR)
open class Old

class Quiet : @Suppress("DEPRECATION_ERROR") (Old)()
