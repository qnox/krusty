package containment

class Bag {
    operator fun contains(value: Int): Boolean = value > 0
}

fun held(bag: Bag, value: Int): Boolean = value in bag

fun missing(bag: Bag, value: Int): Boolean = value !in bag

fun substring(text: String): Boolean = "a" in text

fun bucket(bag: Bag, value: Int): String = when (value) {
    in bag -> "bag"
    !in bag -> "none"
    else -> "?"
}
