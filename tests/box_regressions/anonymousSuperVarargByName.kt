// An array passed by name to an anonymous object's superclass vararg is read at the construction
// site, and the constructor hands its parameter on.
open class Ints(vararg val x: Int)

open class Texts(vararg val x: String)

fun ints(a: IntArray) = object : Ints(x = a) {}

fun texts(a: Array<String>) = object : Texts(x = a) {}

fun spread(a: Array<String>) = object : Texts(*a) {}

fun box(): String {
    val numbers = intArrayOf(1)
    val number = ints(numbers)
    val words = arrayOf("O")
    val text = texts(words)
    val other = spread(arrayOf("K"))
    numbers[0] = 2
    words[0] = "changed"
    if (number.x[0] != 1) return "number ${number.x[0]}"
    return text.x[0] + other.x[0]
}
