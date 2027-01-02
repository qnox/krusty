// A private top-level function of another file is no candidate, so it does not hide what a
// receiver supplies under the same name.
// FILE: helpers.kt
package p

private fun count(text: String, start: Int, char: Char): Int = -1

private fun describe(value: Int): String = "private"

fun ownCount(): Int = count("", 0, 'a')

// FILE: main.kt
package p

fun String.others(): Int = count { it != 'a' }

class Holder {
    fun describe(): String = "member"

    fun read(): String = describe()
}

fun box(): String {
    if ("abca".others() != 2) return "extension: ${"abca".others()}"
    if (Holder().read() != "member") return "member: ${Holder().read()}"
    with("aaab") {
        if (count { it == 'a' } != 3) return "scoped: ${count { it == 'a' }}"
    }
    if (ownCount() != -1) return "own file"
    return "OK"
}
