package updates

class Money(val cents: Int) {
    operator fun inc(): Money = Money(cents + 1)
    operator fun plus(other: Money): Money = Money(cents + other.cents)
}

class Bag {
    var size: Int = 0
    operator fun plusAssign(amount: Int) {
        size = size + amount
    }
}

fun stepped(start: Int): Int {
    var count = start
    count++
    count--
    ++count
    --count
    val after = count++
    val before = ++count
    count += 2
    count -= 2
    count *= 3
    count /= 3
    count %= 5
    return count + after + before
}

fun wider(start: Long): Long {
    var sum = start
    sum += 1
    sum++
    var text = "a"
    text += sum
    return sum
}

fun declared(start: Money, bag: Bag) {
    var money = start
    money++
    val old = money++
    money += start
    bag += 2
}
