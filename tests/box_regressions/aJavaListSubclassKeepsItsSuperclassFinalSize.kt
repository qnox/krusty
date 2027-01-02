// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the superclass extends java.util classes, whose renamed members (`size`,
// `keySet`) a JVM class reaches through final bridges it must not declare twice, here from
// another file.
// FILE: base.kt
abstract class Words : java.util.AbstractList<String>()

abstract class Counts : java.util.AbstractMap<String, Int>()

// FILE: main.kt
class OneWord : Words() {
    override val size: Int get() = 1
    override fun get(index: Int): String = "a"
    override fun contains(element: String): Boolean = element == "a"
}

class OneCount : Counts() {
    override val entries: MutableSet<MutableMap.MutableEntry<String, Int>> get() = mutableSetOf()
    override val keys: MutableSet<String> get() = mutableSetOf("a")
    override val size: Int get() = 1
    override fun containsKey(key: String): Boolean = key == "a"
}

fun box(): String {
    val words: MutableList<String> = OneWord()
    if (words.size != 1 || !words.contains("a")) return "list"
    val counts: MutableMap<String, Int> = OneCount()
    if (counts.size != 1 || counts.keys.size != 1 || !counts.containsKey("a")) return "map"
    return "OK"
}
