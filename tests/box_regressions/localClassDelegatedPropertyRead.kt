// A method of a local class or object may use the inferred type of a property a delegate provides,
// wherever the class nests that property's owner.

class Cell(private var held: Int) {
    operator fun getValue(owner: Any?, property: Any?) = held
    operator fun setValue(owner: Any?, property: Any?, value: Int) {
        held = value
    }
}

class Label(private val held: String) {
    operator fun getValue(owner: Any?, property: Any?) = held
}

fun member(): String {
    class Holder {
        val text by lazy { "O" }
        fun read() = text + "K"
    }
    return Holder().read()
}

fun inner(): String {
    class Holder {
        inner class Item {
            val text by Label("O")
            fun read(): String = text + "K"
        }
    }
    return Holder().Item().read()
}

fun mutable(): Int {
    class Counter {
        var count by Cell(1)
        fun next(): Int {
            count += 1
            return count + 1
        }
    }
    return Counter().next()
}

fun anonymous(): String {
    val holder = object {
        val text by lazy { "O" }
        fun read(): String = text + "K"
    }
    return holder.read()
}

@Deprecated("old", level = DeprecationLevel.ERROR)
fun retired(text: String) = Label(text)

// What a property's annotations allow holds where its type is inferred too.
fun suppressed(): String {
    class Holder {
        @Suppress("DEPRECATION_ERROR")
        val head by retired("O")

        @Suppress("DEPRECATION_ERROR")
        val tail = retired("K")
        fun read() = head + tail.getValue(null, null)
    }
    return Holder().read()
}

fun box(): String {
    val results = member() + inner() + mutable() + anonymous() + suppressed()
    return if (results == "OKOK3OKOK") "OK" else results
}
