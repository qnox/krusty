class Holder(val block: (String) -> String)
fun identity(value: String): String = value
fun choose(flag: Boolean, first: (String) -> String, second: (String) -> String) =
if (flag) first else second
fun condition(block: (String) -> Boolean): String =
if ("x".let(block)) "" else "FAIL"
fun box(): String {
val fromProperty = "O".let(Holder { it }.block)
val fromConditional = "K".let(choose(true, { it }, { "FAIL" }))
val fromReference = "".let(::identity)
val fromCondition = condition { it == "x" }
return fromProperty + fromConditional + fromReference + fromCondition
}
