// WITH_STDLIB
// `sorted` and `sortedDescending` are declared on `Array<out T>`; the receivers are an
// `Array<String>` and an `Array<Int>`, and the arrays themselves keep their order.

fun box(): String {
    val words = arrayOf("pear", "apple", "fig")
    val ascending = words.sorted()
    if (ascending != listOf("apple", "fig", "pear")) return "Fail ascending: $ascending"
    if (words[0] != "pear") return "Fail: the array was reordered"
    val numbers = arrayOf(3, 1, 2)
    val descending = numbers.sortedDescending()
    if (descending != listOf(3, 2, 1)) return "Fail descending: $descending"
    return "OK"
}
