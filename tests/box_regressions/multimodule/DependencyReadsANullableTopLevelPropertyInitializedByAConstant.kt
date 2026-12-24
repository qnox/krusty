// A dependency body reads top-level properties declared nullable whose initializers are constants
// of the non-null type: the library's own field holds the converted value.
// MODULE: lib
internal val reusePortFlag: Int? = 15
internal val wideFlag: Long? = 7L
internal val label: String? = "label"
internal val enabled: Boolean? = true
internal val absent: Int? = null

fun readFlags(): String =
    "${reusePortFlag ?: -1};${wideFlag ?: -1L};${label ?: "none"};${enabled ?: false};${absent ?: -2}"

// MODULE: main(lib)
fun box(): String {
    val flags = readFlags()
    if (flags != "15;7;label;true;-2") return "flags: $flags"
    return "OK"
}
