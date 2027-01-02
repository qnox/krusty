// WITH_STDLIB

class Item(val name: String)

class Holder(val values: Map<String, Any>)

fun produce(): Any = Item("produced")

inline fun <T> T.passThrough(block: (T) -> Any): Any = block(this)

fun letOfAssertedGet(holder: Holder): String = (holder.values["a"]!!.let { it as Item }).name

fun letOfGetValue(holder: Holder): String = (holder.values.getValue("a").let { it as Item }).name

fun nestedLet(holder: Holder): String =
    holder.values["a"]!!.let { outer -> (outer as Item).name.let { it.uppercase() } }

fun letOfCall(): String = (produce().let { it as Item }).name

fun letOfParameter(value: Any): String = (value.let { it as Item }).name

fun runOfAssertedGet(holder: Holder): String = (holder.values["a"]!!.run { this as Item }).name

fun alsoOfAssertedGet(holder: Holder): Any = holder.values["a"]!!.also { it as Item }

fun passThroughOfAssertedGet(holder: Holder): String =
    (holder.values["a"]!!.passThrough { it as Item } as Item).name

fun assertedValue(holder: Holder): String {
    val value = holder.values["a"]!!
    return (value as Item).name
}

fun assertedValueThroughLet(holder: Holder): String {
    val value = holder.values["a"]!!
    return (value.let { it as Item }).name
}

fun box(): String {
    val holder = Holder(mapOf("a" to Item("a")))
    if (letOfAssertedGet(holder) != "a") return "let of asserted get"
    if (letOfGetValue(holder) != "a") return "let of getValue"
    if (nestedLet(holder) != "A") return "nested let"
    if (letOfCall() != "produced") return "let of call"
    if (letOfParameter(Item("p")) != "p") return "let of parameter"
    if (runOfAssertedGet(holder) != "a") return "run of asserted get"
    if ((alsoOfAssertedGet(holder) as Item).name != "a") return "also of asserted get"
    if (passThroughOfAssertedGet(holder) != "a") return "pass through"
    if (assertedValue(holder) != "a") return "asserted value"
    if (assertedValueThroughLet(holder) != "a") return "asserted value through let"
    return "OK"
}
