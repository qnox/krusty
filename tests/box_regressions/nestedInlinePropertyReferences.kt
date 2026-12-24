class Letter(val text: String)

fun box(): String = run {
    val first = Letter("O")::text
    first.get() + run {
        val second = Letter("K")::text
        second.get()
    }
}
