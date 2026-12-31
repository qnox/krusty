package fixture.destructuring

fun combine(pair: Pair<Int, String>): String {
    val (number, text) = pair
    return text + number
}
