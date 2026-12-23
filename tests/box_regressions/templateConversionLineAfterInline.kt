inline fun foo(): Any? = "foo()"

fun box(): String {
    val single = "${foo()}"
    if (single != "foo()") return "single: $single"
    val unit = "${Unit}"
    if (unit != "kotlin.Unit") return "unit: $unit"
    return "OK"
}
