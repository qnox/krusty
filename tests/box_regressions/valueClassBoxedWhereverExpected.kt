// WITH_STDLIB
// A value class is boxed wherever the expected type isn't that class, whatever form yields it.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wide(val n: Long)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Held<T>(val item: T)

class Shelf(val held: Held<String>)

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

fun assignedNonNull(): Id {
    val id: Id
    id = Id(5)
    return id
}

fun assignedBranches(first: Boolean): String {
    val id: Id
    if (first) id = Id(5) else id = Id(6)
    return "$id"
}

fun assignedReference(named: Boolean): String {
    val name: Name?
    name = if (named) Name("q") else null
    return "$name"
}

fun assignedEitherReference(named: Boolean): Name? {
    val name: Name?
    if (named) name = Name("r") else name = null
    return name
}

fun capturedNullable(wide: Boolean): Wide? {
    var held: Wide? = null
    if (wide) held = Wide(1L)
    val read = { held }
    return read()
}

fun writtenInLambda(wide: Boolean): Wide? {
    var held: Wide? = null
    val write = { if (wide) held = Wide(2L) }
    write()
    return held
}

fun cellOfPrimitive(first: Boolean): Id {
    var id: Id
    if (first) id = Id(7) else id = Id(8)
    val read = { id }
    return read()
}

fun cellOfReference(first: Boolean): Name {
    var name: Name
    if (first) name = Name("s") else name = Name("t")
    val read = { name }
    return read()
}

fun cellRendered(): String {
    var wide: Wide
    wide = Wide(3L)
    val read = { "$wide" }
    return read()
}

fun cellOfNullableReference(named: Boolean): Name? {
    var name: Name?
    if (named) name = Name("u") else name = null
    val read = { name }
    return read()
}

fun cellWrittenLater(): Long {
    var wide: Wide
    wide = Wide(4L)
    val write = { wide = Wide(5L) }
    write()
    return wide.n
}

fun cellWithInitializer(): String {
    var name: Name = Name("v")
    name = Name("w")
    val read = { "$name${name.text}" }
    return read()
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

fun heldOrName(named: Boolean): Any? = run { if (named) Name("h") else Held("g") }

fun heldOrNameDirect(named: Boolean): Any? = if (named) Name("h") else Held("g")

fun heldOrNumber(number: Boolean): Any? = run { if (number) 1 else Held("g") }

fun heldNumber(named: Boolean): Any? = run { if (named) Name("h") else Held(1) }

fun heldOrShelf(held: Boolean, shelf: Shelf): Any = if (held) shelf.held else shelf

fun heldAssigned(held: Boolean): Any? {
    val value: Held<String>
    value = Held("g")
    return if (held) value else 1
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
        assignedNonNull(), assignedBranches(true), assignedBranches(false),
        assignedReference(true), assignedReference(false),
        assignedEitherReference(true), assignedEitherReference(false),
        capturedNullable(true), capturedNullable(false),
        writtenInLambda(true), writtenInLambda(false),
        cellOfPrimitive(true), cellOfPrimitive(false),
        cellOfReference(true), cellOfReference(false),
        cellRendered(), cellOfNullableReference(true), cellOfNullableReference(false),
        cellWrittenLater(), cellWithInitializer(),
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
        heldOrName(false), heldOrNameDirect(false), heldOrNumber(false), heldNumber(false),
        heldOrShelf(true, Shelf(Held("h"))), heldAssigned(true),
    ).joinToString(";")
    val want = "Id(raw=1);Id(raw=2);null;null;" +
        "Id(raw=5);Id(raw=5);Id(raw=6);Name(text=q);null;Name(text=r);null;" +
        "Wide(n=1);null;Wide(n=2);null;" +
        "Id(raw=7);Id(raw=8);Name(text=s);Name(text=t);Wide(n=3);Name(text=u);null;" +
        "5;Name(text=w)w;" +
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
        "Id(raw=1);Id(raw=2);[Id(raw=1), Id(raw=3)];[Id(raw=2), Id(raw=4)];" +
        "Held(item=g);Held(item=g);Held(item=g);Held(item=1);Held(item=h);Held(item=g)"
    return if (got == want) "OK" else got
}
