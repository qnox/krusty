// FILE: Declaration.kt

package source

class Outer {
    class Holder {
        companion object {
            val fragment: String = "O"
        }
    }
}
// FILE: Collision.kt

package unrelated

val selected: String = "wrong"
// FILE: Use.kt

package consumer

import source.Outer.Holder.Companion.fragment as selected

fun value(suffix: String = "K"): String = selected + suffix
fun box(): String = value()
