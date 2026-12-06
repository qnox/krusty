// The same declarations appear in two libraries: `m12` replaces `m1` and gains members, while `m2`
// was compiled against `m1`. The final module links `m12`, `m2` and the transitive `m1`, so each of
// `S`, `K`, `O` and `E` is declared twice. A linker keeps one of the two, and every reader of a
// declaration, whichever library it came from, must reach that one: type tests, singleton reads,
// enum constants and constructions in `m2` agree with those in the final module. Which library
// is kept is the platform's own order, so the program's answers do not depend on it. `E` is declared
// twice as well; reading its constants waits on Wasm realizing a library enum's synthetic members.
// MODULE: m1
// FILE: m1.kt
package pkg

sealed interface S
class K : S
object O {
    fun name(): String = "O"
}
enum class E { A }

// MODULE: m12
// FILE: m1.kt
package pkg

sealed interface S
class K : S
class K2 : S {
    override fun toString(): String = "K2"
}
object O {
    fun name(): String = "O"
}
enum class E { A, B }

// MODULE: m2(m1)
// FILE: m2.kt
package pkg

fun isK(s: S): Boolean = s is K

fun kind(s: S): String = when (s) {
    is K -> "K"
    else -> "other"
}

fun make(): S = K()

fun objectName(): String = O.name()

fun firstConstant(): E = E.A

// MODULE: m3(m12, m2)
// FILE: box.kt
package pkg

fun box(): String {
    if (!isK(K())) return "type test of K"
    if (!isK(make())) return "construction in m2"
    if (isK(K2())) return "K2 is not K"
    if (kind(K2()) != "other") return "kind of K2: ${kind(K2())}"
    if (kind(make()) != "K") return "kind of K"
    if (objectName() != "O") return "object: ${objectName()}"
    return "OK"
}
