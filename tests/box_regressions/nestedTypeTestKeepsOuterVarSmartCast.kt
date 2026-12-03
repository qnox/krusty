// A nested `if` or local function that never writes a local `var` must keep the smart cast proved
// by `if (row == null) row = item`. The use inside the nested block and the use after the local
// function both read the non-null type.

interface Row { val n: Int }
class Item(override val n: Int) : Row
open class Mark
fun afterNestedTypeTest(target: Any): Int {
    var row: Row? = null
    if (row == null) row = Item(3)
    return run {
        if (target is Mark) target.hashCode()
        row.n
    }
}
fun afterLocalTypeTest(target: Any): Int {
    var row: Row? = null
    if (row == null) row = Item(4)
    fun local(): Int {
        if (target is Mark) target.hashCode()
        return row.n
    }
    if (local() != 4) return -1
    return row.n
}
fun box(): String {
    if (afterNestedTypeTest(Mark()) != 3) return "block"
    if (afterLocalTypeTest(Mark()) != 4) return "local"
    return "OK"
}
