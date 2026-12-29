// WITH_STDLIB
// A value class is boxed wherever the expected type isn't that class, whatever form yields it.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

fun assignedLater(n: Int): String {
    val id: Id?
    id = if (n == 0) Id(1) else if (n == 1) Id(2) else null
    return "$id"
}

fun assignedNull(): String {
    var id: Id?
    id = null
    return "$id"
}

fun elements(id: Id?): Any =
    listOf(id ?: Id(1), if (id == null) Id(2) else Id(3), try { Id(4) } catch (e: Exception) { id })

fun letResult(n: Int): Any = n.let { if (it == 0) Id(1) else Name("m") }

fun mappedIf(n: Int): Any = listOf(n).map { if (it == 0) Id(1) else Name("m") }

fun mappedWhen(n: Int): Any = listOf(n).map {
    when (it) {
        0 -> Id(1)
        1 -> Name("m")
        else -> 7
    }
}

fun mappedTry(n: Int): Any = listOf(n).map {
    try {
        if (it == 9) error("x")
        Id(1)
    } catch (e: Exception) {
        Name("c")
    }
}

fun mappedBlock(n: Int): Any = listOf(n).map {
    val seen = it
    if (seen == 0) Id(1) else null
}

fun mappedElvis(id: Id?): Any = listOf(1).map { id ?: Name("e") }

fun mappedOneClass(n: Int): Any = listOf(n).map { if (it == 0) Id(1) else Id(2) }

fun nested(n: Int): Any = listOf(n).map { listOf(it).map { k -> if (k == 0) Id(1) else Name("n") } }

fun local(n: Int): Any {
    val value: Any = try {
        if (n == 9) error("x")
        Id(1)
    } catch (e: Exception) {
        Name("c")
    }
    return value
}

suspend fun made(raw: Int): Id = Id(raw)

suspend fun rendered(n: Int): String = "${if (n == 0) made(1) else Id(2)}"

suspend fun gathered(n: Int): String =
    listOf<Any>(if (n == 0) made(1) else Id(2), if (n == 0) Id(3) else made(4)).toString()

fun suspended(): String {
    var got = ""
    val body: suspend () -> Unit = {
        got = "${rendered(0)};${rendered(1)};${gathered(0)};${gathered(1)}"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return got
}

fun box(): String {
    val got = listOf(
        assignedLater(0), assignedLater(1), assignedLater(2), assignedNull(),
        elements(null), elements(Id(9)),
        letResult(0), letResult(1),
        mappedIf(0), mappedIf(1),
        mappedWhen(0), mappedWhen(1), mappedWhen(2),
        mappedTry(0), mappedTry(9),
        mappedBlock(0), mappedBlock(1),
        mappedElvis(null), mappedElvis(Id(4)),
        mappedOneClass(0), mappedOneClass(1),
        nested(0), nested(1),
        local(0), local(9),
        suspended(),
    ).joinToString(";")
    val want = "Id(raw=1);Id(raw=2);null;null;" +
        "[Id(raw=1), Id(raw=2), Id(raw=4)];[Id(raw=9), Id(raw=3), Id(raw=4)];" +
        "Id(raw=1);Name(text=m);" +
        "[Id(raw=1)];[Name(text=m)];" +
        "[Id(raw=1)];[Name(text=m)];[7];" +
        "[Id(raw=1)];[Name(text=c)];" +
        "[Id(raw=1)];[null];" +
        "[Name(text=e)];[Id(raw=4)];" +
        "[Id(raw=1)];[Id(raw=2)];" +
        "[[Id(raw=1)]];[[Name(text=n)]];" +
        "Id(raw=1);Name(text=c);" +
        "Id(raw=1);Id(raw=2);[Id(raw=1), Id(raw=3)];[Id(raw=2), Id(raw=4)]"
    return if (got == want) "OK" else got
}
