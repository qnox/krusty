// The element a class's own collection member answers, used as a reference: as an `Any`, as a nullable
// number, as a `Number`, and as an argument. The class delegates the member or overrides it.

class Numbers(numbers: MutableList<Int>) : MutableList<Int> by numbers

class Doubled(numbers: MutableList<Int>) : MutableList<Int> by numbers {
    override fun removeAt(index: Int): Int = index * 2
}

class Lengths(lengths: MutableMap<String, Int>) : MutableMap<String, Int> by lengths {
    override fun get(key: String): Int = key.length
}

fun any(numbers: Numbers): Any = numbers.removeAt(0)

fun nullable(numbers: Numbers): Int? = numbers.removeAt(0)

fun any(numbers: Doubled): Any = numbers.removeAt(3)

fun nullable(numbers: Doubled): Int? = numbers.removeAt(3)

fun show(value: Any?): String = "$value"

fun showNumber(value: Int?): String = "$value"

fun box(): String {
    val numbers = Numbers(MutableList(12) { it + 1 })
    val doubled = Doubled(mutableListOf())
    val lengths = Lengths(mutableMapOf())
    val first: Any = numbers.removeAt(0)
    val second: Int? = numbers.removeAt(0)
    val two: Any = doubled.removeAt(1)
    val alsoTwo: Int? = doubled.removeAt(1)
    val three: Any = lengths["abc"]
    val alsoThree: Int? = lengths["abc"]
    val third: Number = numbers.removeAt(0)
    val stored = "$first $second $two $alsoTwo $three $alsoThree $third"
    if (stored != "1 2 2 2 3 3 3") return "stored: $stored"
    val returned = "${any(numbers)} ${nullable(numbers)} ${any(doubled)} ${nullable(doubled)}"
    if (returned != "4 5 6 6") return "returned: $returned"
    val passed = "${show(numbers.removeAt(0))} ${showNumber(numbers.removeAt(0))} " +
        "${show(doubled.removeAt(2))} ${showNumber(doubled.removeAt(2))}"
    if (passed != "6 7 4 4") return "passed: $passed"
    val elements = listOf<Any>(numbers.removeAt(0), doubled.removeAt(1))
    val branch = if (elements.size > 1) numbers.removeAt(0) else null
    return if ("$elements $branch" == "[8, 2] 9") "OK" else "$elements $branch"
}
