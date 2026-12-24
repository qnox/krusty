// KOTLINC_VERSION: [2.5.0,)
// kotlinc folds `lowercase()` of a constant with the JDK's `toLowerCase(Locale.ROOT)`: a capital
// sigma becomes the final sigma where the JDK's word break rules end a word after it, which is not
// where a sigma followed only by case-ignorable characters ends.

const val WORD = "\u0391\u03A3".lowercase()
const val FOLLOWED = "\u0391\u03A3\u0391".lowercase()
const val COLON = "\u0391\u03A3:\u0391".lowercase()
const val COMMA = "\u0391\u03A3,\u0391".lowercase()
const val PERIOD = "\u0391\u03A3.\u0391".lowercase()
const val DASH = "\u0391\u03A3-\u0391".lowercase()
const val UNDERSCORE = "\u0391\u03A3_\u0391".lowercase()
const val SPACE = "\u0391\u03A3 \u0391\u03A3".lowercase()
const val ALONE = "\u03A3".lowercase()
const val DOUBLE = "\u0391\u03A3\u03A3".lowercase()
const val DIGIT_BEFORE = "1\u03A3".lowercase()
const val SOFT_HYPHEN = "\u0391\u00AD\u03A3".lowercase()
const val MODIFIER_AFTER = "\u0391\u03A3\u02B0".lowercase()
const val DOTTED_I = "\u0130\u03A3".lowercase()

fun box(): String {
    if (WORD != "\u03B1\u03C2") return "fail WORD"
    if (FOLLOWED != "\u03B1\u03C3\u03B1") return "fail FOLLOWED"
    if (COLON != "\u03B1\u03C2:\u03B1") return "fail COLON"
    if (COMMA != "\u03B1\u03C2,\u03B1") return "fail COMMA"
    if (PERIOD != "\u03B1\u03C3.\u03B1") return "fail PERIOD"
    if (DASH != "\u03B1\u03C3-\u03B1") return "fail DASH"
    if (UNDERSCORE != "\u03B1\u03C3_\u03B1") return "fail UNDERSCORE"
    if (SPACE != "\u03B1\u03C2 \u03B1\u03C2") return "fail SPACE"
    if (ALONE != "\u03C3") return "fail ALONE"
    if (DOUBLE != "\u03B1\u03C3\u03C2") return "fail DOUBLE"
    if (DIGIT_BEFORE != "1\u03C3") return "fail DIGIT_BEFORE"
    if (SOFT_HYPHEN != "\u03B1\u00AD\u03C2") return "fail SOFT_HYPHEN"
    if (MODIFIER_AFTER != "\u03B1\u03C3\u02B0") return "fail MODIFIER_AFTER"
    if (DOTTED_I != "i\u0307\u03C2") return "fail DOTTED_I"
    return "OK"
}
