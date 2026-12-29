// WITH_STDLIB
// A chain of safe calls whose first selector returns a primitive: the chain is folded and its
// receiver temporary takes the selector's type, so the next safe call tests an `Int` against `null`,
// which kotlinc writes as `iload; pop` (never a jump) and leaves a `nop` on the call's line when the
// next call starts on a line of its own. The inlined `also` then opens its body after that `nop`.
class Holder(val text: String) {
    val size: Int get() = text.length
}

val log = StringBuilder()

fun chain(holder: Holder?): String? =
    holder?.size
        ?.also {
            log.append(it)
        }?.toString()

fun chainWithLet(holder: Holder?): Int? =
    holder?.size
        ?.let {
            log.append(it)
            it + 1
        }?.plus(10)

fun chainOnOneLine(holder: Holder?): String? = holder?.size?.also { log.append(it) }?.toString()

fun box(): String {
    if (chain(Holder("abc")) != "3") return "chain"
    if (chain(null) != null) return "chain null"
    if (chainWithLet(Holder("abcd")) != 15) return "chainWithLet"
    if (chainWithLet(null) != null) return "chainWithLet null"
    if (chainOnOneLine(Holder("ab")) != "2") return "chainOnOneLine"
    if (log.toString() != "342") return "log: $log"
    return "OK"
}
