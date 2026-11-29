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

// Declares a non-abstract member.
interface Greeter {
    companion {
        @JvmField val greeting = record("I")
    }

    fun greet(): String = "hi"
}

// Declares only abstract members, so initializing an implementing class leaves it alone.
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
    // superinterfaces. Whether that initializes `Greeter` too differs between platforms;
    // `tests/class_initialization_order.rs` pins each platform's.
    Polite()
    if (log != "IC" && log != "C") return "fail construction: $log"
    val values = Silent.quiet + Polite.manners + Greeter.greeting
    if (values != "SCI") return "fail values: $values"
    if (log != "ICS" && log != "CSI") return "fail first uses: $log"
    return "OK"
}
