fun seed() = 3

OPTIONAL_JVM_INLINE_ANNOTATION
value class Text(val v: String) {
    companion object {
        val n = seed()
        var m = "x"
        private val p = 4
        val make = { s: String -> Text(s) }

        fun usesP() = p
    }
}

fun box(): String {
    Text.m = Text.m + "y"
    val ok = Text.n == 3 && Text.m == "xy" && Text.usesP() == 4
    return if (ok) Text.make("OK").v else "fail"
}
