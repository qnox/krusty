// KOTLINC_VERSION: [2.5.0,)
// kotlinc evaluates `uppercase`, `lowercase`, `trim`, `trimStart`, `trimEnd`, `trimIndent` and
// `trimMargin` over constant strings, so each is a constant in a `const val` initializer and in
// an annotation argument, and they compose with each other, with templates and with `+`.
import kotlin.text.trim
import kotlin.text.trim as strip

annotation class Tag(val value: String)

const val BASE = "  Hello, World  "
const val UPPER = BASE.uppercase()
const val LOWER = BASE.lowercase()
const val TRIMMED = BASE.trim()
const val START = BASE.trimStart()
const val END = BASE.trimEnd()
const val CHAINED = BASE.trim().uppercase() + "!"
const val TEMPLATE = "<${TRIMMED.lowercase()}>"
const val INDENTED = "\n    a\n      b\n    ".trimIndent()
const val MARGIN = "\n  |a\n  |b\n  ".trimMargin()
const val CUSTOM_MARGIN = "\n  >a\n  >b\n  ".trimMargin(">")
const val NAMED_MARGIN = "\n  >a\n  >b\n  ".trimMargin(marginPrefix = ">")
const val ALIASED = BASE.strip()
const val SHARP = "straße".uppercase()
const val LENGTH = "  x ".trim().length

@Tag("a".uppercase() + BASE.trim())
fun tagged() = 1

fun box(): String {
    if (UPPER != "  HELLO, WORLD  ") return "fail UPPER: [$UPPER]"
    if (LOWER != "  hello, world  ") return "fail LOWER: [$LOWER]"
    if (TRIMMED != "Hello, World") return "fail TRIMMED: [$TRIMMED]"
    if (START != "Hello, World  ") return "fail START: [$START]"
    if (END != "  Hello, World") return "fail END: [$END]"
    if (CHAINED != "HELLO, WORLD!") return "fail CHAINED: [$CHAINED]"
    if (TEMPLATE != "<hello, world>") return "fail TEMPLATE: [$TEMPLATE]"
    if (INDENTED != "a\n  b") return "fail INDENTED: [$INDENTED]"
    if (MARGIN != "a\nb") return "fail MARGIN: [$MARGIN]"
    if (CUSTOM_MARGIN != "a\nb") return "fail CUSTOM_MARGIN: [$CUSTOM_MARGIN]"
    if (NAMED_MARGIN != "a\nb") return "fail NAMED_MARGIN: [$NAMED_MARGIN]"
    if (ALIASED != TRIMMED) return "fail ALIASED: [$ALIASED]"
    if (SHARP != "STRASSE") return "fail SHARP: [$SHARP]"
    if (LENGTH != 1) return "fail LENGTH: $LENGTH"
    if (tagged() != 1) return "fail tagged"
    return "OK"
}
