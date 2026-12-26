// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType

enum class MyEnum { EnumValue1, EnumValue2 }

open class MyClass {
    object InheritorObject : MyClass()
}

fun overload(e: MyEnum): String = "enum:" + e.name
fun overload(c: MyClass): String = "class"

fun resolvedByEnum(): String = overload(EnumValue1)
fun resolvedByClass(): String = overload(InheritorObject)

fun box(): String {
    val e = resolvedByEnum()
    if (e != "enum:EnumValue1") return "FAIL enum: $e"
    val c = resolvedByClass()
    if (c != "class") return "FAIL class: $c"
    return "OK"
}
