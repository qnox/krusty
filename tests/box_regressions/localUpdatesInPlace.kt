// Increments, decrements and augmented assignments of local variables, builtin and declared.

class Money(val cents: Int) {
    operator fun inc(): Money = Money(cents + 1)
    operator fun plus(other: Money): Money = Money(cents + other.cents)
}

class Bag {
    var size = 0
    operator fun plusAssign(amount: Int) {
        size = size + amount
    }
}

fun probe(start: Money, bag: Bag): String {
    var rewritten = 1
    var count = 10
    val after = count++
    val before = ++count
    count--
    count += 5
    count *= 2
    count %= 7
    var money = start
    val old = money++
    money += old
    bag += count
    return "$after|$before|$count|${money.cents}|${old.cents}|${bag.size}|$rewritten"
}

fun box(): String {
    val result = probe(Money(3), Bag())
    return if (result == "10|12|4|7|3|4|1") "OK" else result
}
