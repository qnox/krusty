// WITH_STDLIB

enum class Color { RED, GREEN }

annotation class Leaf(val v: Int)

annotation class Members(
    val text: String,
    val number: Double,
    val flag: Boolean,
    val color: Color,
    val leaf: Leaf,
    val ints: IntArray,
    val texts: Array<String>,
)

fun members(number: Double = 0.0, ints: IntArray = intArrayOf(1, 2), texts: Array<String> = arrayOf("a", "b")) =
    Members("t", number, true, Color.GREEN, Leaf(3), ints, texts)

fun box(): String {
    val first = members()
    val second = members()
    if (first != second) return "equal members must be equal"
    if (first.hashCode() != second.hashCode()) return "equal members must hash alike"
    if (first == members(number = 1.0)) return "a differing scalar must differ"
    if (first == members(ints = intArrayOf(1, 3))) return "a differing array element must differ"
    if (first == members(texts = arrayOf("a"))) return "a differing array length must differ"
    if (members(number = Double.NaN) != members(number = Double.NaN)) return "NaN must equal NaN"
    if (members(number = 0.0) == members(number = -0.0)) return "0.0 must differ from -0.0"
    val shown = Leaf(7).toString()
    if (shown != "@Leaf(v=7)") return shown
    val whole = members().toString()
    if (!whole.startsWith("@Members(text=t, number=0.0, flag=true, color=GREEN, ")) return whole
    if (!whole.endsWith(", leaf=@Leaf(v=3), ints=[1, 2], texts=[a, b])")) return whole
    return "OK"
}
