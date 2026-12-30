// LANGUAGE: +CompanionBlocks +CompanionExtensions
// A written `companion fun/val/var C.name` of another package is named through `C` once its package
// brings it into scope: an explicit import of the name, or a star import of the package. Its
// version-overload defaults fill the omitted trailing parameter.
// FILE: a/C.kt
package a

class C

private var stored = 1

companion fun C.greet(suffix: String): String = "O$suffix"

companion val C.answer: Int get() = 42

companion var C.counter: Int
    get() = stored
    set(value) {
        stored = value
    }

// FILE: b/Starred.kt
package b

import a.C

companion fun C.fromStar(): String = "star"

// FILE: c/Overloaded.kt
@file:OptIn(ExperimentalVersionOverloading::class)

package c

import a.C

companion fun C.versioned(
    number: Int,
    @IntroducedAt("1") extraSuffix: String = "Extension",
): String = "CompanionExtension" + number + extraSuffix

// FILE: main.kt
import a.C
import a.answer
import a.counter
import a.greet
import b.*
import c.versioned

fun box(): String {
    if (C.answer != 42) return "Fail answer: ${C.answer}"
    C.counter += 2
    if (C.counter != 3) return "Fail counter: ${C.counter}"
    if (C.fromStar() != "star") return "Fail star: ${C.fromStar()}"
    val versioned = C.versioned(2)
    if (versioned != "CompanionExtension2Extension") return "Fail versioned: $versioned"
    if (C.versioned(4, "?") != "CompanionExtension4?") return "Fail versioned explicit"
    return C.greet("K")
}
