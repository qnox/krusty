// WITH_STDLIB

sealed interface Id

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val value: String) : Id

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int) : Id

inline fun direct(make: () -> Id): Id = make()

inline fun <T> generic(make: () -> T): T = make()

fun maybeName(): Name? = Name("m")

fun box(): String {
    val local = Name("l")
    val results: List<Any?> =
        listOf(
            direct { Name("a") },
            direct { local },
            direct { Count(1) },
            direct { return@direct Name("r") },
            direct {
                if (local.value == "l") return@direct Name("e")
                Name("f")
            },
            generic<Id> { Name("g") },
            generic<Any> { Count(2) },
            generic<Any> { 3u },
            generic<Id?> { maybeName() },
            listOf("x").map<String, Id> { Name(it) }[0],
            arrayOf("y").associateBy<String, String, Id>({ it }, { Name(it) }).values.first(),
            generic { Name("same") },
        )
    val expected =
        "[Name(value=a), Name(value=l), Count(value=1), Name(value=r), Name(value=e), " +
            "Name(value=g), Count(value=2), 3, Name(value=m), Name(value=x), " +
            "Name(value=y), Name(value=same)]"
    return if (results.toString() == expected) "OK" else results.toString()
}
