// JVM_TARGET: 21
// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the null check and its line row are JVM bytecode.

sealed interface Part {
    class Text(val value: String) : Part
    class Expr(val e: String) : Part
}

fun eval(s: String): String = s

fun render(parts: List<Part>, flag: Boolean): String =
    when (flag) {
        false -> "n"
        true -> {
            val sb = StringBuilder()
            for (part in parts) {
                when (part) {
                    is Part.Text -> sb.append(part.value)
                    is Part.Expr -> sb.append(eval(part.e))
                }
            }
            sb.toString()
        }
    }

fun box(): String =
    if (render(listOf(Part.Text("a"), Part.Expr("b")), true) == "ab") "OK" else "fail"
