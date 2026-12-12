import caller.observed

fun main() {
    println(if (observed() == 42) "OK" else "FAIL")
}
