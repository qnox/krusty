// LANGUAGE: +CollectionLiterals -CompanionBlocks

fun empty(): Sequence<Nothing> = []
fun one(): Sequence<String> = ["one"]
fun many(): Sequence<Long> = [1L, 2L]
fun list(): List<String> = ["one"]
fun set(): Set<String> = ["one"]

class Custom(val words: Array<out String>) {
    companion object { operator fun of(vararg words: String) = Custom(words) }
}

fun custom(): Custom = ["one"]

fun box(): String {
    if (empty().toList().size != 0) return "empty"
    val single = one().toList()
    if (single.size != 1 || single[0] != "one") return "one"
    val pair = many().toList()
    if (pair.size != 2 || pair[0] != 1L || pair[1] != 2L) return "many"
    val strings = list()
    if (strings.size != 1 || strings[0] != "one") return "list"
    val unique = set()
    if (unique.size != 1 || !unique.contains("one")) return "set"
    val chosen = custom()
    if (chosen.words.size != 1 || chosen.words[0] != "one") return "custom"
    return "OK"
}
