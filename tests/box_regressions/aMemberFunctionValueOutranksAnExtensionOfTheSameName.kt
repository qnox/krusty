class Holder(val run: (Int) -> Unit, val let: (String) -> String, val apply: (Int, Int) -> Int)

class Sink(val also: (String) -> Unit)

class Tagged(val tag: String, val run: (Int) -> String)

class Taker(val run: (Taker.() -> String) -> String)

class NullableHolder(val run: (Int) -> Int)

fun safeRun(n: NullableHolder?): Int? = n?.run(6)

class InternalHolder(internal val run: (Int) -> Int)

fun internalRun(h: InternalHolder): Int = h.run(1)

class PrivateHolder(private val run: (Int) -> Int) {
    fun g(h: PrivateHolder): Int = h.run(1)
}

open class ProtectedHolder(protected val run: (Int) -> Int) {
    fun g(h: ProtectedHolder): Int = h.run(1)
}

class Inv {
    operator fun invoke(a: Int): Int = a * 100
}

class InvHolder(val run: Inv)

fun invRun(h: InvHolder): Int = h.run(1)

object O {
    val run = { a: Int -> a - 1 }
}

class C {
    companion object {
        val also = { a: Int -> a - 1 }
    }
}

fun objectRun(): Int = O.run(5)

fun companionAlso(): Int = C.also(5)

fun explicitCompanionAlso(): Int = C.Companion.also(5)

fun objectRunLambda(): Int = O.run { 7 }

fun box(): String {
    val holder = Holder({ }, { it + "!" }, { a, b -> a + b })
    var seen = 0
    val recorder = Holder({ seen += it }, { it }, { a, _ -> a })
    recorder.run(5)
    holder.run(1)
    if (seen != 5) return "Fail run: $seen"
    if (holder.let("a") != "a!") return "Fail let"
    if (holder.apply(2, 3) != 5) return "Fail apply"
    val collected = StringBuilder()
    val sink = Sink { collected.append(it) }
    sink.also("x")
    if (collected.toString() != "x") return "Fail also: $collected"
    // A lambda argument keeps kotlinc's choice of the standard library extension, whose receiver
    // the lambda sees; a function value argument both candidates accept goes to the member.
    val tagged = Tagged("t") { "member$it" }
    if (tagged.run { tag + 1 } != "t1") return "Fail lambda"
    val body: Taker.() -> String = { "arg" }
    if (Taker { "member" }.run(body) != "member") return "Fail value argument"
    if (safeRun(NullableHolder { it * 10 }) != 60) return "Fail safe non-null"
    if (safeRun(null) != null) return "Fail safe null"
    if (internalRun(InternalHolder { it + 10 }) != 11) return "Fail internal"
    if (PrivateHolder { it + 20 }.g(PrivateHolder { it + 30 }) != 31) return "Fail private"
    if (ProtectedHolder { it + 40 }.g(ProtectedHolder { it + 50 }) != 51) return "Fail protected"
    if (invRun(InvHolder(Inv())) != 100) return "Fail inv"
    if (objectRun() != 4) return "Fail object run"
    if (companionAlso() != 4) return "Fail companion also"
    if (explicitCompanionAlso() != 4) return "Fail explicit companion also"
    if (objectRunLambda() != 7) return "Fail object run lambda"
    return boxExtensionPropertyBesideFunction()
}

class Plain

val Plain.pick: (Int) -> String get() = { "property" }

fun Plain.pick(x: Int): String = "function"

fun boxExtensionPropertyBesideFunction(): String =
    if (Plain().pick(1) == "function") "OK" else "Fail: an extension function precedes an extension property's invoke"
