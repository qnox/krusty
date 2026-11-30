// An inline function another file calls reads a reference's name, beside a function whose body
// that file does not inline.
// FILE: names.kt
class Box(var item: String)

inline fun itemName(): String = Box::item.name

fun doubled(): Int = listOf(2).map { it * 2 }.first()

// FILE: main.kt
fun box(): String {
    if (itemName() != "item") return "fail: ${itemName()}"
    if (doubled() != 4) return "fail: doubled"
    return "OK"
}
