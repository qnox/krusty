// Regex character classes cache a derived class in an `AtomicReference` of the stdlib's
// `AbstractCharClass`; the program reaches that class from more than one dependency unit.
fun box(): String {
    val negated = Regex("[^a-c]x").find("zx") ?: return "negated class: no match"
    if (negated.value != "zx") return "negated class: ${negated.value}"
    if (!Regex("[a-z]+[0-9]*").matches("abc12")) return "range class"
    if (!Regex("\\p{L}+").matches("hello")) return "category class"
    if (Regex("[^a-c]+").matches("abc")) return "negated class matched excluded characters"
    return "OK"
}
