// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt

import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Nested(val count: Count)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val value: String)

object Client {
    fun timeouts(
        connect: Duration = 1.seconds,
        read: Duration = 2.seconds,
        write: Duration = 3.seconds,
        call: Duration? = null,
    ): String = "$connect $read $write $call"

    fun counts(
        count: Count = Count(1),
        nested: Nested = Nested(Count(2)),
        name: Name = Name("x"),
        small: UInt = 3u,
        big: ULong = 4u,
        last: Int,
    ): String = "${count.value} ${nested.count.value} ${name.value} $small $big $last"
}

fun Int.above(count: Count = Count(5), last: Int): String = "$this ${count.value} $last"

// MODULE: main(lib)
// FILE: main.kt

import kotlin.time.Duration.Companion.seconds

fun box(): String {
    val got = listOf(
        Client.timeouts(connect = 7.seconds, read = 8.seconds, call = 9.seconds),
        Client.counts(last = 6),
        1.above(last = 2),
    ).joinToString("; ")
    return if (got == "7s 8s 3s 9s; 1 2 x 3 4 6; 1 5 2") "OK" else got
}
