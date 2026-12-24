OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String)

class Item(val label: Label, val name: String)

fun labelText(item: Item?): String? = item?.label?.text

fun labelTextOrNone(item: Item?): String = item?.label?.text ?: "none"

fun labelLength(item: Item?): Int? = item?.label?.text?.length

fun itemName(item: Item?): String? = item?.name

fun box(): String {
    if (labelText(Item(Label("a"), "n")) != "a") return "FAIL labelText"
    if (labelText(null) != null) return "FAIL labelText null"
    if (labelTextOrNone(Item(Label("b"), "n")) != "b") return "FAIL labelTextOrNone"
    if (labelTextOrNone(null) != "none") return "FAIL labelTextOrNone null"
    if (labelLength(Item(Label("abc"), "n")) != 3) return "FAIL labelLength"
    if (labelLength(null) != null) return "FAIL labelLength null"
    if (itemName(Item(Label("c"), "n")) != "n") return "FAIL itemName"
    return "OK"
}
