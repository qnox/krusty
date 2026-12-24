// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType

enum class MyEnum { EnumValue1, EnumValue2 }

open class MyClass {
    object InheritorObject : MyClass()
}

fun overload(e: MyEnum): String = "enum:" + e.name
fun overload(c: MyClass): String = "class"

fun resolvedByEnum(): String = overload(MyEnum.EnumValue1)
fun resolvedByClass(): String = overload(MyClass.InheritorObject)

fun box(): String {
    val e = resolvedByEnum()
    if (e != "enum:EnumValue1") return "FAIL enum: $e"
    val c = resolvedByClass()
    if (c != "class") return "FAIL class: $c"
    return "OK"
}
