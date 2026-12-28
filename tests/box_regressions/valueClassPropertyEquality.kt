OPTIONAL_JVM_INLINE_ANNOTATION value class Name(val text: String)
OPTIONAL_JVM_INLINE_ANNOTATION value class Label(val name: Name)
OPTIONAL_JVM_INLINE_ANNOTATION value class Alias(val name: Name?)
OPTIONAL_JVM_INLINE_ANNOTATION value class Count(val value: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class Total(val count: Count)
OPTIONAL_JVM_INLINE_ANNOTATION value class Limit(val count: Count?)

data class Entry(val name: Name?, val label: Label, val count: Count?, val total: Total)

fun box(): String {
    val a = Name("a")
    if (Label(a) != Label(Name("a"))) return "label"
    if (Label(a) == Label(Name("b"))) return "other label"
    if (Alias(a) != Alias(Name("a"))) return "alias"
    if (Alias(a) == Alias(null)) return "alias null"
    if (Alias(null) == Alias(a)) return "null alias"
    if (Alias(null) != Alias(null)) return "both null alias"
    if (Total(Count(1)) != Total(Count(1))) return "total"
    if (Limit(Count(1)) == Limit(null)) return "limit"
    if (Limit(null) != Limit(null)) return "both null limit"

    val entry = Entry(a, Label(a), Count(1), Total(Count(2)))
    if (entry != Entry(Name("a"), Label(a), Count(1), Total(Count(2)))) return "entry"
    if (entry == entry.copy(name = null)) return "entry null name"
    if (entry.copy(name = null) == entry) return "null name entry"
    if (entry.copy(name = null) != entry.copy(name = null)) return "both null names"
    if (entry == entry.copy(count = null)) return "entry count"
    return "OK"
}
