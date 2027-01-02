package containment

class Bag {
    operator fun contains(value: Int): Boolean = value > 0
}

fun held(bag: Bag, value: Int): Boolean = value in bag

fun missing(bag: Bag, value: Int): Boolean = value !in bag

fun substring(text: String): Boolean = "a" in text

fun grouped(bag: Bag, value: Int): Boolean = (value) in (bag)

fun groupedMissing(bag: Bag, value: Int): Boolean = (value) !in (bag)

fun groupedBucket(bag: Bag, value: Int): Int = when (value) {
    in (bag) -> 1
    !in (bag) -> 2
    else -> 3
}

fun bucket(bag: Bag, value: Int): String = when (value) {
    in bag -> "bag"
    !in bag -> "none"
    else -> "?"
}

fun inRange(value: Int): Boolean = value in 1..10

fun outsideRange(value: Int): Boolean = value !in 1..<10

fun range(first: Int, last: Int): IntRange = first..last

fun until(first: Long, last: Long): LongRange = first..<last

fun groupedInRange(value: Int): Boolean = (value) !in (1)..(10)

fun calledRange(first: Int, last: Int): IntRange = first.rangeTo(last)

fun calledUntil(first: Int, last: Int): IntRange = (first).rangeUntil(last)

fun calledMembership(value: Int): Boolean = value in 1.rangeTo(10)
