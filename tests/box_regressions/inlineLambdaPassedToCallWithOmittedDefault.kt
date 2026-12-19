inline fun scaled(value: Int, extra: Int = 1, block: (Int) -> Int): Int = block(value) + extra

inline fun String.suffixed(marker: String = "!", transform: (String) -> String): String =
    transform(this) + marker

fun box(): String {
    if (scaled(2) { it * 3 } != 7) return "FAIL1"
    if (scaled(2, 5) { it * 3 } != 11) return "FAIL2"
    if ("a".suffixed { it + "b" } != "ab!") return "FAIL3"
    return "OK"
}
