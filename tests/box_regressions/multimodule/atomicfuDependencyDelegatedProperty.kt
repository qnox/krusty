// WITH_STDLIB
// WITH_ATOMICFU
// A dependency class's property delegated to an atomic (`by atomic(...)`), read and written
// through its members from another module. The delegate's accessors receive the property as a
// `KProperty` value, not as the receiver of an atomic access. The class is generic, so the
// reference's accessor functions return the property cast to the class's type parameters.
// MODULE: lib
// FILE: Holder.kt
package lib

import kotlinx.atomicfu.atomic

class Holder<T : Any> {
    private var items: List<T>? by atomic(null)

    fun add(item: T) {
        items = (items ?: emptyList()) + item
    }

    fun size(): Int = items?.size ?: 0
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Holder

fun box(): String {
    val holder = Holder<String>()
    if (holder.size() != 0) return "fail: empty ${holder.size()}"
    holder.add("a")
    holder.add("b")
    if (holder.size() != 2) return "fail: size ${holder.size()}"
    return "OK"
}
