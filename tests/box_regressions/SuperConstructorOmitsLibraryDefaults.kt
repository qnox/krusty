// WITH_STDLIB
// MODULE: lib
package lib

import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

abstract class Loader(
    val rule: String = "r",
    val timeout: Duration = 4.seconds,
    val count: Count = Count(1),
)

// MODULE: main(lib)
package main

import lib.Loader

class Loading : Loader()
class Named(rule: String) : Loader(rule)
class Secondary : Loader {
    constructor() : super()
}

fun box(): String {
    val r = listOf(
        Loading().let { "${it.rule}/${it.timeout}/${it.count.value}" },
        "${Named("n").timeout}",
        "${Secondary().timeout}",
        "${object : Loader() {}.timeout}",
    ).joinToString(" ")
    return if (r == "r/4s/1 4s 4s 4s") "OK" else r
}
