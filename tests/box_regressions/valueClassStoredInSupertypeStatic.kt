// A static declared as a supertype of the value class it holds keeps the box: a top-level `val`,
// `var` and private `val`, their later writes, and a companion's properties. So does a property of
// an object or a class written through its setter. Branches that build different value classes, or
// one value class under a `when`, are boxed where they join a supertype, a `try` and its handlers
// included.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val x: Int)

interface Named {
    fun name(): String
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String) : Named {
    override fun name(): String = text
}

val top: Any = Id(1)
var changing: Any = Id(2)
private val hidden: Any = Id(3)
var nullable: Any? = null
val named: Named = Label("n")
var unsigned: Any = 1u

OPTIONAL_JVM_INLINE_ANNOTATION
value class Word(val s: String)

val flag = true
val either: Any = if (!flag) Id(11) else Word("e")

object Chosen {
    val held: Any = when {
        flag -> Word("oy")
        else -> Word("z")
    }
}

fun eitherLocal(f: Boolean): String {
    val held: Any = if (f) Id(12) else Word("l")
    return held.toString()
}

fun chosenLocal(f: Boolean): String {
    val held: Any = when { f -> Word("y"); else -> Word("n") }
    return held.toString()
}

fun widened(f: Boolean): Any = if (f) "x" else Id(13)

fun fail(f: Boolean) {
    if (f) throw RuntimeException()
}

val caught: Any = try { fail(flag); Word("t") } catch (e: Exception) { Id(14) }
val completed: Any = try { fail(!flag); Word("c") } catch (e: Exception) { Id(15) }
val oneClass: Any = try { fail(flag); Id(16) } catch (e: Exception) { Id(17) }
val whole: Any = try { fail(flag); Word("w") } catch (e: Exception) { Word("h") }
val rethrown: Any = try { Word("r") } catch (e: Exception) { throw e }
val nested: Any = try { try { fail(flag); Word("x") } finally { fail(!flag) } } catch (e: Exception) { Id(18) }

val orNull: Any? = try { fail(!flag); Id(20) } catch (e: Exception) { null }
val handledNull: Any? = try { fail(flag); Id(21) } catch (e: Exception) { null }
val nullFirst: Any? = try { fail(flag); null } catch (e: Exception) { Id(22) }
val typed: Id? = try { fail(!flag); Id(23) } catch (e: Exception) { null }

class Guarded {
    val held: Any = try { fail(flag); Word("g") } catch (e: Exception) { Id(19) }
}

object Single {
    var held: Any = 0
}

class Plain {
    var held: Any = 0
}

class Holder {
    companion object {
        val held: Any = Id(4)
        var rewritten: Any = Id(5)
    }
}

fun box(): String {
    if (top.toString() != "Id(x=1)") return "top: $top"
    if (changing.toString() != "Id(x=2)") return "var: $changing"
    if (hidden.toString() != "Id(x=3)") return "private: $hidden"
    changing = Id(6)
    if (changing.toString() != "Id(x=6)") return "write: $changing"
    nullable = Id(7)
    if (nullable.toString() != "Id(x=7)") return "nullable: $nullable"
    if (named !is Label || named.name() != "n") return "interface: $named"
    if (unsigned !is UInt) return "unsigned: $unsigned"
    unsigned = 2u
    if (unsigned !is UInt) return "unsigned write: $unsigned"
    if (Holder.held.toString() != "Id(x=4)") return "companion: ${Holder.held}"
    Holder.rewritten = Id(8)
    if (Holder.rewritten.toString() != "Id(x=8)") return "companion write: ${Holder.rewritten}"
    Single.held = Id(9)
    if (Single.held.toString() != "Id(x=9)") return "object write: ${Single.held}"
    val plain = Plain()
    plain.held = Id(10)
    if (plain.held.toString() != "Id(x=10)") return "class write: ${plain.held}"
    if (either.toString() != "Word(s=e)") return "branches: $either"
    if (Chosen.held.toString() != "Word(s=oy)") return "when: ${Chosen.held}"
    if (eitherLocal(true) != "Id(x=12)" || eitherLocal(false) != "Word(s=l)") {
        return "local branches: ${eitherLocal(true)} ${eitherLocal(false)}"
    }
    if (chosenLocal(true) != "Word(s=y)") return "local when: ${chosenLocal(true)}"
    if (widened(true) != "x" || widened(false).toString() != "Id(x=13)") {
        return "returned: ${widened(false)}"
    }
    if (caught.toString() != "Id(x=14)") return "catch: $caught"
    if (completed.toString() != "Word(s=c)") return "try: $completed"
    if (oneClass.toString() != "Id(x=17)") return "one class: $oneClass"
    if (whole.toString() != "Word(s=h)") return "whole try: $whole"
    if (rethrown.toString() != "Word(s=r)") return "rethrown: $rethrown"
    if (nested.toString() != "Id(x=18)") return "nested try: $nested"
    if (Guarded().held.toString() != "Id(x=19)") return "class try: ${Guarded().held}"
    if (orNull.toString() != "Id(x=20)") return "value or null: $orNull"
    if (handledNull != null) return "handled null: $handledNull"
    if (nullFirst.toString() != "Id(x=22)") return "null first: $nullFirst"
    if (typed.toString() != "Id(x=23)") return "nullable static: $typed"
    return "OK"
}
