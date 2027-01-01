// WITH_STDLIB
interface I
interface I2 : I {
    fun func(): String
}
class A : I2 {
    override fun func(): String = "OK"
}
class B : I2 {
    override fun func(): String = "B"
}
class MyThrowable : Throwable("")
fun <T : I2> materialize(): T = A() as T
var b = true
var b2 = true
var propI: I = object : I {}
class Holder {
    var p: I = object : I {}
}
fun takeI(x: I) {}
fun myRun(x: () -> String): String = x()

fun tryAssignSmartCast(): String {
    val i: I
    i = try {
        materialize()
    } catch (e: MyThrowable) {
        B()
    }
    return i.func()
}

fun whenAssignSmartCast(): String {
    val i: I
    i = when (b) {
        true -> materialize()
        else -> B()
    }
    return i.func()
}

fun capturedWhenAssign(): String {
    var i: I = object : I {}
    return myRun {
        i = when (b) {
            true -> materialize()
            else -> B()
        }
        i.func()
    }
}

fun capturedTryAssign(): String {
    var i: I = object : I {}
    return myRun {
        i = try {
            materialize()
        } catch (e: MyThrowable) {
            B()
        }
        i.func()
    }
}

fun valWhenDecl(): I {
    val x: I = when (b) {
        true -> A()
        else -> B()
    }
    return x
}

fun retWhenDecl(): I = when (b) {
    true -> A()
    else -> B()
}

fun sameTypeIfAssignSmartCast(): String {
    val x: I
    x = if (b) A() else A()
    return x.func()
}

fun propWrites(h: Holder) {
    propI = when (b) {
        true -> A()
        else -> B()
    }
    h.p = when (b) {
        true -> A()
        else -> B()
    }
}

fun numbers(): Number {
    val x: Number = if (b) 1 else 2
    return x
}

fun nullableInt(): Int? {
    val x: Int? = if (b) 1 else 2
    return x
}

fun elvisAssign(a: A?): I {
    val x: I
    x = a ?: B()
    return x
}

fun elvisNothingAssign(a: A?): String {
    val x: I
    x = a ?: return "null"
    return x.func()
}

fun callArg(): String {
    takeI(when (b) {
        true -> A()
        else -> B()
    })
    return "OK"
}

fun nestedIf(): I {
    val x: I = if (b) {
        if (b2) A() else B()
    } else {
        B()
    }
    return x
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Inlined(val x: Int) : I

fun vcIf(): I = if (b) Inlined(0) else Inlined(1)

fun anyExpected(): Any {
    val x: Any = when (b) {
        true -> A()
        else -> B()
    }
    return x
}

fun anyIfAssignSmartCast(b: Boolean): Int {
    val x: Any
    x = if (b) "a" else "bb"
    return x.length
}

fun box(): String {
    val h = Holder()
    propWrites(h)
    val r1 = tryAssignSmartCast()
    val r2 = whenAssignSmartCast()
    val r3 = capturedWhenAssign()
    val r4 = capturedTryAssign()
    val r5 = sameTypeIfAssignSmartCast()
    val r7 = elvisNothingAssign(A())
    if (r1 != "OK" || r2 != "OK" || r3 != "OK" || r4 != "OK" ||
        r5 != "OK" || elvisAssign(A()) !is A || r7 != "OK" ||
        valWhenDecl() !is A || retWhenDecl() !is A ||
        numbers() != 1 || nullableInt() != 1 || callArg() != "OK" ||
        nestedIf() !is A || anyExpected() !is A ||
        anyIfAssignSmartCast(true) != 1 || anyIfAssignSmartCast(false) != 2 ||
        propI !is A || h.p !is A || vcIf() !is Inlined) {
        return "FAIL"
    }
    return "OK"
}
