// A SAM lambda whose converted type applies an intersection solved from the call's other
// arguments (`both(1, "s")` joins `Int` and `String` to `Comparable<*> & Serializable`) is compiled
// to a class, not an invokedynamic: the intersection cannot be named in a method handle.
fun interface Take<T> { fun take(value: Int) }

fun <T> both(a: T, b: T, take: Take<T>) = take.take(1)

fun box(): String {
    var taken = 0
    both(1, "s") { taken = it }
    return if (taken == 1) "OK" else "fail: $taken"
}
