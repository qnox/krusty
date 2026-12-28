// TARGET_BACKEND: JVM
// WITH_STDLIB

class Widget

fun nameOf(value: Any): String = value.javaClass.name

fun <T : Any> simpleNameOf(value: T): String = value.javaClass.simpleName

fun readField(target: Any, name: String): Any? {
    val field = target.javaClass.getDeclaredField(name).apply { isAccessible = true }
    return field.get(target)
}

fun safeNameOf(value: Any?): String? = value?.javaClass?.simpleName

fun sameClass(left: Any, right: Any): Boolean = left.javaClass == right.javaClass

class Holder(val label: String) {
    fun ownClass(): String = javaClass.simpleName
}

fun box(): String {
    if (nameOf("a") != "java.lang.String") return "name"
    if (simpleNameOf(Widget()) != "Widget") return "simple name"
    if (readField(Holder("x"), "label") != "x") return "field"
    if (safeNameOf(null) != null) return "safe null"
    if (safeNameOf(1) != "Integer") return "safe value"
    if (!sameClass(Widget(), Widget())) return "same class"
    if (sameClass(Widget(), "s")) return "different class"
    if (Holder("y").ownClass() != "Holder") return "own class"
    return "OK"
}
