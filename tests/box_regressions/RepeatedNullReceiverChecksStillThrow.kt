// WITH_STDLIB
// JVM_PLATFORM_BEHAVIOR: NullReceiverIsNotChecked, NullCastToNonNullTypeIsClassCast
// A member call on a value that an earlier call on the same value already found not null needs no
// second look, but only where that earlier call is on every path: a call in a branch not taken, in
// a loop that did not run, in a `try` that threw, or on the value a `var` held before, proves
// nothing about this one.
interface Named {
    fun size(): Int
}

class Word(private val text: String) : Named {
    override fun size(): Int = text.length
}

// A holder whose `get` hands back its null as a `T`: the unchecked cast is erased, so only the
// call on the result can fail.
class Holder<T>(private val value: Any?) {
    @Suppress("UNCHECKED_CAST")
    fun get(): T = value as T
}

fun caught(call: () -> Int): String =
    try {
        call().toString()
    } catch (e: NullPointerException) {
        "null"
    }

fun repeated(name: Holder<Named>): Int {
    val value = name.get()
    return value.size() + value.size() * 10 + value.size() * 100
}

fun afterBranch(name: Holder<Named>, first: Boolean): Int {
    val value = name.get()
    var total = 0
    if (first) total += value.size() else total += 1
    return total + value.size()
}

fun afterLoop(name: Holder<Named>, times: Int): Int {
    val value = name.get()
    var total = 0
    for (round in 0 until times) total += value.size()
    var left = times
    while (left > 0 && value.size() > 0) left--
    return total * 10 + value.size()
}

fun afterCatch(name: Holder<Named>): String {
    val value = name.get()
    val first = try {
        value.size().toString()
    } catch (e: NullPointerException) {
        "caught"
    }
    return first + ";" + caught { value.size() }
}

fun afterAssignment(first: Holder<Named>, second: Holder<Named>): Int {
    var value = first.get()
    val before = value.size()
    value = second.get()
    return before * 10 + value.size()
}

fun inBothArms(name: Holder<Named>, first: Boolean): Int {
    val value = name.get()
    val arm = if (first) value.size() else value.size() * 2
    return arm * 10 + value.size()
}

fun box(): String {
    val word = Holder<Named>(Word("four"))
    val none = Holder<Named>(null)

    if (caught { repeated(word) } != "444") return "repeated"
    if (caught { repeated(none) } != "null") return "repeated null"

    if (caught { afterBranch(word, true) } != "8") return "branch taken"
    if (caught { afterBranch(word, false) } != "5") return "branch not taken"
    if (caught { afterBranch(none, true) } != "null") return "null in the branch"
    if (caught { afterBranch(none, false) } != "null") return "null after the branch not taken"

    if (caught { afterLoop(word, 2) } != "84") return "loop ran"
    if (caught { afterLoop(word, 0) } != "4") return "loop did not run"
    if (caught { afterLoop(none, 2) } != "null") return "null in the loop"
    if (caught { afterLoop(none, 0) } != "null") return "null after the loop that did not run"

    if (afterCatch(word) != "4;4") return "catch not entered"
    if (afterCatch(none) != "caught;null") return "null again after the catch"

    if (caught { afterAssignment(word, word) } != "44") return "assignment"
    if (caught { afterAssignment(word, none) } != "null") return "null assigned after a call"
    if (caught { afterAssignment(none, word) } != "null") return "null before the assignment"

    if (caught { inBothArms(word, true) } != "44") return "first arm"
    if (caught { inBothArms(word, false) } != "84") return "second arm"
    if (caught { inBothArms(none, true) } != "null") return "null in the first arm"
    if (caught { inBothArms(none, false) } != "null") return "null in the second arm"
    return "OK"
}
