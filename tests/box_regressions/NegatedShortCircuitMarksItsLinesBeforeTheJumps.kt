// WITH_STDLIB

class Name(val pkg: String, val simple: List<String>)

fun generated(type: Name): Boolean {
    return !(
        type.pkg == "kotlin" ||
            type.pkg.startsWith("kotlin.") ||
            type.simple.last() == "FlexibleMap")
}

fun both(type: Name): Boolean {
    return !(
        type.pkg == "kotlin" &&
            type.simple.isEmpty())
}

fun box(): String {
    if (generated(Name("kotlin", listOf("A")))) return "fail kotlin"
    if (generated(Name("kotlin.io", listOf("A")))) return "fail prefix"
    if (generated(Name("a", listOf("FlexibleMap")))) return "fail map"
    if (!generated(Name("a", listOf("B")))) return "fail other"
    if (!both(Name("kotlin", listOf("A")))) return "fail both"
    if (both(Name("kotlin", emptyList()))) return "fail both empty"
    return "OK"
}
