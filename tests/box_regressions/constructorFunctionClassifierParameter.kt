// A constructor parameter written through its function classifier (`Function1<A, R>`) takes a
// lambda exactly like the written `(A) -> R`, and a function with the same parameter does.
class Primary(f: Function1<String, Int>) {
    val result = f("abc")
}

class Property(val f: Function1<String, Int>)

class Secondary {
    val result: Int

    constructor(f: Function1<String, Int>) {
        result = f("hello")
    }
}

class Generic<T>(value: T, f: Function1<T, String>) {
    val result = f(value)
}

class Receiver(f: Function2<String, Int, String>) {
    val result = f("x", 3)
}

class Defaulted(val label: String = "d", f: Function1<String, Int> = { 0 }) {
    val result = f(label)
}

class ExplicitGeneric<T, R>(val t: T, val f: Function1<T, R>) {
    fun r() = f(t)
}

class ExplicitFirstLambda<T>(val f: Function1<T, T>, val t: T) {
    fun r() = f(t)
}

class SameParamGeneric<T>(val t: T, val f: Function1<T, T>) {
    fun r() = f(t)
}

class UnitGeneric<T>(val t: T, val f: Function1<T, Unit>) {
    fun run() = f(t)
}

fun function(f: Function1<String, Int>) = f("xy")

fun one(x: Any?) = x

fun inferredExplicitGeneric() = ExplicitGeneric<Int, Any>(1) { it }

val inferredExplicitGenericProp = ExplicitGeneric<Int, Any>(1) { 2 }

fun inferredSameParamGeneric() = SameParamGeneric<Int>(1) { it }

fun inferredUnitGeneric() = UnitGeneric<Int>(1) { 42 }

fun box(): String {
    if (Primary { it.length }.result != 3) return "Primary"
    if (Property { it.length }.f("four") != 4) return "Property"
    if (Secondary { it.length }.result != 5) return "Secondary"
    if (Generic(7) { "v$it" }.result != "v7") return "Generic"
    if (ExplicitGeneric<Int, Any>(1) { it }.r() != 1) return "ExplicitGeneric"
    if (ExplicitFirstLambda<Int>({ it + 1 }, 2).r() != 3) return "ExplicitFirstLambda"
    if (inferredExplicitGeneric().r() != 1) return "inferredExplicitGeneric"
    if (inferredExplicitGenericProp.r() != 2) return "inferredExplicitGenericProp"
    if (inferredSameParamGeneric().r() != 1) return "inferredSameParamGeneric"
    inferredUnitGeneric().run()
    if (one(ExplicitGeneric<Int, Any>(1) { it }.r()) != 1) return "one"
    println(ExplicitGeneric<Int, Any>(1) { it }.r())
    if (Receiver { s, n -> s.repeat(n) }.result != "xxx") return "Receiver"
    if (Defaulted(f = { it.length * 2 }).result != 2) return "Defaulted"
    if (Defaulted("zz") { it.length }.result != 2) return "Defaulted trailing"
    if (function { it.length } != 2) return "function"
    return "OK"
}
