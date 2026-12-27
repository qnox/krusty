// WITH_STDLIB
// The only places that name `Map.Entry` are the cast the compiler inserts on the generic result of
// `first()` and the signature of the `@InlineOnly` `toPair`, which has no method to call. kotlinc
// gives the class file no `InnerClasses` row for it; a read of `key` would add one.
fun pairOfFirst(map: Map<Int, String>): Pair<Int, String> = map.entries.first().toPair()

fun box(): String {
    val pair = pairOfFirst(mapOf(1 to "a"))
    return if (pair == (1 to "a")) "OK" else "got $pair"
}
