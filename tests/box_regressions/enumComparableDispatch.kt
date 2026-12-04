enum class Letter { A, B, C }

fun <T : Comparable<T>> order(a: T, b: T): Int = a.compareTo(b)

// The magnitude of an enum's compareTo is platform-defined (the JVM answers the ordinal
// difference, the Wasm stdlib the ordinal comparison); its sign is the Comparable contract.
fun sign(value: Int): Int = if (value < 0) -1 else if (value > 0) 1 else 0

fun box(): String {
    if (sign(Letter.A.compareTo(Letter.C)) != -1) return "fail direct less"
    if (sign(Letter.C.compareTo(Letter.A)) != 1) return "fail direct greater"
    if (Letter.B.compareTo(Letter.B) != 0) return "fail direct equal"
    if (sign(order(Letter.A, Letter.C)) != -1) return "fail comparable less"
    if (sign(order(Letter.C, Letter.B)) != 1) return "fail comparable greater"
    if (order(Letter.B, Letter.B) != 0) return "fail comparable equal"
    if (sign(order(CharCategory.UPPERCASE_LETTER, CharCategory.LOWERCASE_LETTER)) != -1) {
        return "fail dependency comparable less"
    }
    if (order(CharCategory.UPPERCASE_LETTER, CharCategory.UPPERCASE_LETTER) != 0) {
        return "fail dependency comparable equal"
    }
    return "OK"
}
