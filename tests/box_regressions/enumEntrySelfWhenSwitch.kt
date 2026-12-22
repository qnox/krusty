fun fallbackTarget(): ContentType = ContentType.PLAIN_TEXT

enum class ContentType {
    PLAIN_TEXT {
        override fun convert(text: String, targetType: ContentType): String = text
    },
    MARKDOWN {
        inner class Inner {
            fun convertSwitch(text: String, targetType: ContentType): String =
                when (targetType) {
                    MARKDOWN -> "inner-md:$text"
                    PLAIN_TEXT -> "inner-plain:$text"
                }

            fun convertMixed(text: String, targetType: ContentType): String =
                when (targetType) {
                    MARKDOWN -> "mixed-md:$text"
                    fallbackTarget() -> "mixed-plain:$text"
                    else -> "mixed-other:$text"
                }
        }

        override fun convert(text: String, targetType: ContentType): String =
            when (targetType) {
                MARKDOWN -> text
                PLAIN_TEXT -> ""
            }

        fun convertQualified(text: String, targetType: ContentType): String =
            when (targetType) {
                ContentType.MARKDOWN -> "q-md:$text"
                ContentType.PLAIN_TEXT -> "q-plain:$text"
            }

        fun convertLiteralThis(text: String, targetType: ContentType): String =
            when (targetType) {
                this -> "this:$text"
                PLAIN_TEXT -> "plain:$text"
                else -> "other:$text"
            }
        override fun extra(text: String, targetType: ContentType): String {
            val inner = Inner()
            return listOf(
                inner.convertSwitch(text, targetType),
                inner.convertMixed(text, targetType),
                convertQualified(text, targetType),
                convertLiteralThis(text, targetType),
            ).joinToString("|")
        }
    };

    abstract fun convert(text: String, targetType: ContentType): String
    open fun extra(text: String, targetType: ContentType): String = text
}

fun box(): String {
    if (ContentType.MARKDOWN.convert("a", ContentType.MARKDOWN) != "a") return "fail 1"
    if (ContentType.MARKDOWN.convert("a", ContentType.PLAIN_TEXT) != "") return "fail 2"
    if (ContentType.PLAIN_TEXT.convert("x", ContentType.MARKDOWN) != "x") return "fail 3"
    val md = ContentType.MARKDOWN.extra("b", ContentType.MARKDOWN)
    if (md != "inner-md:b|mixed-md:b|q-md:b|this:b") return "fail md: $md"
    val pt = ContentType.MARKDOWN.extra("c", ContentType.PLAIN_TEXT)
    if (pt != "inner-plain:c|mixed-plain:c|q-plain:c|plain:c") return "fail pt: $pt"
    return "OK"
}
