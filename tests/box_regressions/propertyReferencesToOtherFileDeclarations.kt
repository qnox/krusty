// References to properties another file declares: a member read and written through bound and
// unbound references, a member inherited from a superclass of that file, and a package `var`.

// FILE: a.kt
import kotlin.reflect.KMutableProperty0
import kotlin.reflect.KMutableProperty1

class User : Holder()

fun box(): String {
    val holder = Holder()
    val bound: KMutableProperty0<String> = holder::label
    bound.set("K")
    if (bound.get() != "K") return "Fail bound: ${bound.get()}"
    val unbound: KMutableProperty1<Holder, String> = Holder::label
    unbound.set(holder, "O")
    if (unbound.get(holder) != "O" || unbound.name != "label") return "Fail unbound"
    val inherited: KMutableProperty0<String> = User()::label
    if (inherited.get() != "base") return "Fail inherited: ${inherited.get()}"
    val global: KMutableProperty0<Int> = ::counter
    global.set(global.get() + 2)
    if (counter != 2) return "Fail package: $counter"
    return holder.label + "K"
}

// FILE: b.kt
open class Holder {
    var label: String = "base"
}

var counter: Int = 0
