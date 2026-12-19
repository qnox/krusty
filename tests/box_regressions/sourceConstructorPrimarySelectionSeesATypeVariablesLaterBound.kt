class Cell<T>(val value: T, marker: CharSequence) {
    constructor(value: T, marker: Int) : this(value, marker.toString())
}

fun <X> make(marker: X): Cell<String>
    where X : Comparable<X>, X : CharSequence = Cell("OK", marker)

fun box(): String = make("ignored").value
