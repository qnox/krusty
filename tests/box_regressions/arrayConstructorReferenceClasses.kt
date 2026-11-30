fun withInitializer(construct: (Int, (Int) -> String) -> Array<String>): Array<String> =
    construct(2) { "v$it" }

fun sized(construct: (Int) -> IntArray): IntArray = construct(3)

fun filled(construct: (Int, (Int) -> Int) -> IntArray): IntArray = construct(3) { it * 2 }

fun box(): String {
    val strings = withInitializer(::Array)
    if (strings.joinToString() != "v0, v1") return "fail strings: ${strings.joinToString()}"
    val ints = sized(::IntArray)
    if (ints.size != 3 || ints.any { it != 0 }) return "fail ints"
    val doubled = filled(::IntArray)
    if (doubled.joinToString() != "0, 2, 4") return "fail doubled: ${doubled.joinToString()}"
    return "OK"
}
