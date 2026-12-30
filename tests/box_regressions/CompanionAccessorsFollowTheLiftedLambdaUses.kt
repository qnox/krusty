// A lambda a non-inline callee receives is lifted into the class and visited after the class's
// other members: the accessor of a companion's private function that only the lambda uses comes
// after one the member body also uses, whatever order the source writes them in.
class Booster {
    fun script(items: List<String>, title: String): String {
        val js = items.joinToString(",") { item ->
            val kind = kind(item)
            "${escape(item)}:$kind"
        }
        return js + escape(title)
    }

    companion object {
        private fun kind(text: String): String = text.length.toString()

        private fun escape(text: String?): String = (text ?: "").replace("\"", "\\\"")
    }
}

fun box(): String {
    val text = Booster().script(listOf("ab", "c"), "t\"")
    return if (text == "ab:2,c:1t\\\"") "OK" else "Fail: $text"
}
