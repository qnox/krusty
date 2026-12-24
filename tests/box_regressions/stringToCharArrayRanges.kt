// WITH_STDLIB
// `String.toCharArray` copies the string's UTF-16 units, whole or by range, into a fresh array.
internal val wildcardChars = "OK".toCharArray()

fun box(): String {
    if (wildcardChars.size != 2) return "fail size"
    if (wildcardChars.concatToString() != "OK") return "fail whole"
    val copy = "hello".toCharArray()
    copy[0] = 'j'
    if (copy.concatToString() != "jello") return "fail copy"
    val range = "hello world".toCharArray(6, 11)
    if (range.concatToString() != "world") return "fail range"
    val pair = "a😀b".toCharArray()
    if (pair.size != 4 || pair[1] != '\uD83D' || pair[2] != '\uDE00' || pair[3] != 'b') return "fail surrogates"
    if ("".toCharArray().isNotEmpty()) return "fail empty"
    return "${wildcardChars[0]}${wildcardChars[1]}"
}
