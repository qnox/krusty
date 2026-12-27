// WITH_STDLIB

import kotlin.time.Duration
import kotlin.time.Duration.Companion.nanoseconds

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val value: Long)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val value: String)

abstract class Base<T> {
    abstract fun of(id: Id): T

    abstract fun named(name: Name?, id: Id): T

    abstract fun lasting(duration: Duration): T
}

interface Source<T> {
    fun read(id: Id): T
}

class Text : Base<String>(), Source<String> {
    override fun of(id: Id): String = "of ${id.value}"

    override fun named(name: Name?, id: Id): String = "${name?.value} ${id.value}"

    override fun lasting(duration: Duration): String = duration.inWholeNanoseconds.toString()

    override fun read(id: Id): String = "read ${id.value}"
}

fun box(): String {
    val base: Base<String> = Text()
    val source: Source<String> = Text()
    val got = listOf(
        base.of(Id(1)),
        base.named(Name("a"), Id(2)),
        base.named(null, Id(3)),
        base.lasting(4.nanoseconds),
        source.read(Id(5)),
    ).joinToString()
    return if (got == "of 1, a 2, null 3, 4, read 5") "OK" else got
}
