// MODULE: lib
// FILE: Arrays.kt
package fixture

fun initializeArray(size: Int, initializer: (Int) -> String?): Array<String?> =
    Array(size, initializer)

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    var visited = 0
    val empty = initializeArray(0) { error("empty array invokes initializer") }
    if (empty.size != 0) return "empty size: ${empty.size}"

    val values = initializeArray(3) { index ->
        if (index != visited++) error("initializer order: $index")
        when (index) {
            0 -> "O"
            1 -> null
            else -> "K"
        }
    }
    if (values.size != 3 || visited != 3) return "size: ${values.size}, calls: $visited"
    if (values[0] != "O" || values[1] != null || values[2] != "K") return "wrong slots"
    return "OK"
}
