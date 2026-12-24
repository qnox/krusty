// MODULE: library
// FILE: Library.kt
package fixture

class Box<out T>(val value: T)

class Sink<in T> {
    var received = 0

    fun accept() {
        received += 1
    }
}

class Holder<E>(val sink: Sink<Box<E>>)

fun poke(holder: Holder<*>): Int {
    holder.sink.accept()
    holder.sink.accept()
    return holder.sink.received
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val holder = Holder<String>(Sink())
    val poked = poke(holder)
    if (poked != 2) return "poked $poked"
    return if (holder.sink.received == 2) "OK" else "received ${holder.sink.received}"
}
