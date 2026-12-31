// Top-level properties of function type, invoked directly (`x()`): the call reads the property and
// invokes the value it holds, so a reassigned `var` runs its new function.

val unit0: () -> String = { "O" }
val unary1: (String) -> String = { s -> s + "K" }
var swappable: (String) -> String = { s -> "Fail: the first function ran on $s" }

fun box(): String {
    swappable = { s -> s }
    return swappable(unary1(unit0()))
}
