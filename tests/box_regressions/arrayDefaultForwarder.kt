interface ArrI<T> {
    fun take(x: T): Int = 1
}

class ArrC : ArrI<Array<String>>

fun box(): String = if (ArrC().take(arrayOf("a")) == 1) "OK" else "F"
