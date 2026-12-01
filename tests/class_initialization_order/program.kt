// LANGUAGE: +CompanionBlocksAndExtensions
// PLATFORM-SPECIFIC: the order in which a class's `companion { }` statics, its supertypes and its
// constructor arguments are initialized is each platform's own. Each platform's test appends an
// `Expected.kt` to the main module with the trace its kotlinc produces, and `box()` compares.
// `@JvmField` is an optional expectation, which kotlinc accepts outside the JVM only in common
// sources, so the declarations live in a common fragment of the module.
// MODULE: common
// FILE: Supertypes.kt
package order

import kotlin.jvm.JvmField

var log = ""

fun note(step: String): String {
    log += step
    return step
}

open class Base {
    companion {
        val base = note("B")
    }
}

open class WithCompanion {
    companion object {
        init {
            note("W")
        }
    }
}

open class OtherWithCompanion {
    companion object {
        init {
            note("w")
        }
    }
}

open class BlockAndCompanion {
    companion {
        val block = note("S")
    }

    companion object {
        init {
            note("P")
        }
    }
}

open class Grand {
    companion {
        val grand = note("1")
    }
}

open class Middle : Grand()

open class Elder {
    companion object {
        init {
            note("E")
        }
    }
}

// Declares a non-abstract member.
interface Greeter {
    companion {
        @JvmField val greeting = note("I")
    }

    fun greet(): String = "hi"
}

// Declares only abstract members.
interface Silent {
    companion {
        @JvmField val quiet = note("Q")
    }

    fun speak(): String
}

// FILE: Subclasses.kt
package order

import kotlin.jvm.JvmField

class Derived : Base() {
    companion {
        val derived = note("D")
    }
}

class Child : WithCompanion() {
    companion {
        val child = note("H")
    }
}

class OtherChild : OtherWithCompanion() {
    companion {
        val child = note("h")
    }
}

class Sub : BlockAndCompanion() {
    companion {
        val sub = note("T")
    }

    companion object {
        init {
            note("U")
        }
    }
}

class Leaf : Middle() {
    companion {
        val leaf = note("3")
    }
}

class Argued(val argument: String) {
    companion {
        val argued = note("G")
    }
}

class Younger : Elder() {
    companion object {
        init {
            note("Y")
        }
    }
}

class Holder(val argument: String) {
    companion object {
        init {
            note("K")
        }
    }
}

class Polite : Greeter, Silent {
    companion {
        @JvmField val manners = note("C")
    }

    override fun speak(): String = "..."
}

// MODULE: main()()(common)
// FILE: Main.kt
import order.*

// The steps since the previous stage.
fun stage(name: String): String {
    val steps = "$name=$log"
    log = ""
    return steps
}

fun box(): String {
    // Every first use is in a file that declares neither the class nor its supertypes.
    val trace = listOf(
        run { Derived(); stage("construct a subclass") },
        run { Child(); stage("construct the subclass of a class with a companion object") },
        run { OtherChild.child; stage("read the subclass of a class with a companion object") },
        run { Sub.sub; stage("read the subclass of a class with statics and a companion object") },
        run { Sub(); stage("then construct it") },
        run { Leaf.leaf; stage("read a class whose grandparent has statics") },
        run { Leaf(); stage("then construct it") },
        run { Argued(note("2")); stage("construct with an argument") },
        run { Younger(); stage("construct a subclass, both with companion objects") },
        run { Holder(note("4")); stage("construct with an argument and a companion object") },
        run { Polite(); stage("construct a class with superinterfaces") },
        run { Silent.quiet; stage("read the abstract superinterface") },
    ).joinToString("; ")
    return if (trace == EXPECTED) "OK" else trace
}
