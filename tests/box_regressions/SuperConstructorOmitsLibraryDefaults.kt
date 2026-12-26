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

open class Host(val label: String) {
    open inner class Inner(val tag: String = "t", val size: Count = Count(2))
}

// MODULE: main(lib)
package main

import lib.Host
import lib.Loader

class Loading : Loader()
class Named(rule: String) : Loader(rule)
class Secondary : Loader {
    constructor() : super()
}

class Guest : Host("g") {
    inner class Nested : Inner()
    inner class Named(tag: String) : Inner(tag)
    inner class Secondary : Inner {
        constructor() : super()
    }

    fun inners(): List<String> = listOf(
        Nested().let { "${it.tag}/${it.size.value}" },
        Named("n").tag,
        Secondary().size.value.toString(),
        object : Inner() {}.tag,
    )
}

fun box(): String {
    val r = listOf(
        Loading().let { "${it.rule}/${it.timeout}/${it.count.value}" },
        "${Named("n").timeout}",
        "${Secondary().timeout}",
        "${object : Loader() {}.timeout}",
        Guest().inners().joinToString(","),
    ).joinToString(" ")
    return if (r == "r/4s/1 4s 4s 4s t/2,n,2,t") "OK" else r
}
