// LANGUAGE: +CompanionBlocks
// A postfix increment or decrement statement on a `companion { … }` block property, named through
// its class, keeps the old value in a temporary the way a top-level property's does.

class Counter {
    companion {
        var up: Int = 0
        var down: Int = 5
        var wide: Long = 7L
    }
}

fun box(): String {
    Counter.up++
    Counter.down--
    Counter.wide++
    val seen = Counter.up++
    if (seen != 1) return "FAIL seen $seen"
    if (Counter.up != 2) return "FAIL up ${Counter.up}"
    if (Counter.down != 4) return "FAIL down ${Counter.down}"
    if (Counter.wide != 8L) return "FAIL wide ${Counter.wide}"
    return "OK"
}
