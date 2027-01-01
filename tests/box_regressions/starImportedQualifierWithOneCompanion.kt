// A qualifier root several star imports supply is still a qualifier when exactly one of the
// classifiers has a companion object; the member is then read in that class.
// FILE: first/Some.kt
package first

enum class Some {
    foo;
}

// FILE: second/Some.kt
package second

enum class Some {
    foo;

    companion object {
        val foo = "companion"
    }
}

// FILE: third/Other.kt
package third

class Other {
    class foo
}

// FILE: fourth/Other.kt
package fourth

class Other {
    companion object {
        val foo = "fourth"
    }
}

// FILE: main.kt
import first.*
import second.*
import third.*
import fourth.*

fun entry() = Some.foo
fun companionMember() = Other.foo

fun box(): String {
    if (entry() != second.Some.foo) return "FAIL entry: ${entry()}"
    if (companionMember() != "fourth") return "FAIL companion: ${companionMember()}"
    return "OK"
}
