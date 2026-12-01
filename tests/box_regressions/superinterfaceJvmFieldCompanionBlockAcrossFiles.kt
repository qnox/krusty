// JVM_PLATFORM_BEHAVIOR: NativeClassInitializesAlone, WasmClassInitializesInItsConstructor
// LANGUAGE: +CompanionBlocksAndExtensions
// `@JvmField` is an optional expectation, which kotlinc accepts outside the JVM only in common
// sources, so the interfaces live in a common fragment of the module.
// MODULE: common
// FILE: Greeter.kt
package greet

import kotlin.jvm.JvmField

var log = ""

fun record(step: String): String {
    log += step
    return step
}

// Declares a non-abstract member, so initializing an implementing class initializes it first.
interface Greeter {
    companion {
        @JvmField val greeting = record("I")
    }

    fun greet(): String = "hi"
}

// Declares only abstract members, so an implementing class leaves it alone.
interface Silent {
    companion {
        @JvmField val quiet = record("S")
    }

    fun speak(): String
}

// FILE: Polite.kt
import greet.*
import kotlin.jvm.JvmField

class Polite : Greeter, Silent {
    companion {
        @JvmField val manners = record("C")
    }

    override fun speak(): String = "..."
}

// MODULE: main()()(common)
// FILE: Main.kt
import greet.*

fun box(): String {
    // The first use of the class is its construction in a file that declares neither it nor its
    // superinterfaces.
    Polite()
    if (log != "IC") return "fail construction: $log"
    val values = Silent.quiet + Polite.manners + Greeter.greeting
    if (values != "SCI") return "fail values: $values"
    if (log != "ICS") return "fail first use of Silent: $log"
    return "OK"
}
