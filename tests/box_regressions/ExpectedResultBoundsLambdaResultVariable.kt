// The type expected of a call bounds its type variables by their variance in the result. Where a
// variable sits in a covariant position and only a lambda's result evidences it, that result
// solves the variable and the expectation is only its upper bound, so the lambda is typed by its
// own body. An invariant position fixes the variable to the expectation, and a variable a lambda
// reads as an input takes the expected type.
interface Out<out T> {
    fun get(): T
}

interface In<in T> {
    fun put(value: T)
}

interface Both<T> {
    fun get(): T
}

interface Animal {
    fun name(): String
}

class Cat : Animal {
    override fun name() = "cat"
}

class Dog : Animal {
    override fun name() = "dog"
}

class Bx<T>(val t: T?)

class Fac {
    fun <T> o(f: () -> T): Out<T> = Factory.out(f)
}

class ListFac {
    fun <T> o(f: () -> T): List<T> = listOf(f())
}

val fc = Fac()

fun <T> mk(): T = TODO()

object Factory {
    fun <T> out(make: () -> T): Out<T> = object : Out<T> {
        override fun get(): T = make()
    }

    fun <T> both(make: () -> T): Both<T> = object : Both<T> {
        override fun get(): T = make()
    }

    fun <T> consumer(use: (T) -> Unit): In<T> = object : In<T> {
        override fun put(value: T) = use(value)
    }

    fun <T> twoResults(first: () -> T, second: () -> T): Out<T> = object : Out<T> {
        override fun get(): T = first()
    }

    fun <T> valueAndResult(first: T, second: () -> T): Out<T> = object : Out<T> {
        override fun get(): T = first
    }

    fun implicitCovariant(): Out<Animal> = out { Cat() }
}

fun covariant(): Out<Animal> = Factory.out { Cat() }

fun nullable(): Out<Animal?> = Factory.out { Cat() }

fun invariant(): Both<Animal> = Factory.both { Cat() }

fun branches(cat: Boolean): Out<Animal> = Factory.out { if (cat) Cat() else Dog() }

fun contravariant(sink: StringBuilder): In<Cat> = Factory.consumer { cat -> sink.append(cat.name()) }

fun twoLambdas(): Out<Animal> = Factory.twoResults({ Cat() }, { Dog() })

fun twoSame(): Out<Animal> = Factory.twoResults({ Cat() }, { Cat() })

fun twoNullAndCat(): Out<Any?> = Factory.twoResults({ null }, { Cat() })

fun valueAndLambda(): Out<Animal> = Factory.valueAndResult(Cat()) { Dog() }

fun valSame(): Out<Animal> = Factory.valueAndResult(Cat()) { Cat() }

fun explicit(): Out<Animal> = Factory.out<Animal> { Cat() }

fun functionResult(): Out<(String) -> Int> = Factory.out { { it.length } }

fun a1(): Out<Long> = Factory.out { 1 }

fun a2(x: Boolean): Out<Long> = Factory.out { if (x) 1 else 2 }

fun a3(): Out<List<Long>> = Factory.out { listOf(1) }

fun a4(): Out<MutableList<Any>> = Factory.out { mutableListOf("a") }

fun a5(): Out<String> = Factory.out { mk() }

fun a6(): Out<(Int) -> Int> = Factory.out { { it + 1 } }

fun a7(): Out<Comparator<String>> = Factory.out { Comparator { x, y -> x.length - y.length } }

fun a8(): Out<Unit> = Factory.out { 1 }

fun a9(): Out<() -> Unit> = Factory.out { { 1 } }

fun a10(): Out<Byte?> = Factory.out { 1 }

fun a11(): Out<Bx<String>> = Factory.out { Bx(null) }

fun c1(): Out<Any?> = Factory.out { null }

fun c2(): Out<String?> = Factory.out { null }

fun instanceCovariant(): Out<Animal> = fc.o { Cat() }

fun instanceLong(): Out<Long> = fc.o { 1 }

fun instanceNull(): Out<Any?> = fc.o { null }

fun instanceList(): List<Any> = ListFac().o { "OK" }

fun box(): String {
    if (covariant().get().name() != "cat") return "covariant"
    if (Factory.implicitCovariant().get().name() != "cat") return "implicitCovariant"
    if (nullable().get()?.name() != "cat") return "nullable"
    if (invariant().get().name() != "cat") return "invariant"
    if (branches(false).get().name() != "dog") return "branches"
    val sink = StringBuilder()
    contravariant(sink).put(Cat())
    if (sink.toString() != "cat") return "contravariant"
    if (twoLambdas().get().name() != "cat") return "twoLambdas"
    if (twoSame().get().name() != "cat") return "twoSame"
    if (twoNullAndCat().get() != null) return "twoNullAndCat"
    if (valueAndLambda().get().name() != "cat") return "valueAndLambda"
    if (valSame().get().name() != "cat") return "valSame"
    if (explicit().get().name() != "cat") return "explicit"
    if (functionResult().get()("ab") != 2) return "functionResult"
    if (a1().get() != 1L) return "a1"
    if (a2(true).get() != 1L || a2(false).get() != 2L) return "a2"
    if (a3().get() != listOf(1L)) return "a3"
    if (a4().get() != mutableListOf<Any>("a")) return "a4"
    val deferred: Out<String> = a5()
    if (deferred.toString().isEmpty()) return "a5"
    if (a6().get()(41) != 42) return "a6"
    if (a7().get().compare("abc", "a") <= 0) return "a7"
    if (a8().get() != Unit) return "a8"
    if (a9().get()() != Unit) return "a9"
    if (a10().get() != 1.toByte()) return "a10"
    if (a11().get().t != null) return "a11"
    if (c1().get() != null) return "c1"
    if (c2().get() != null) return "c2"
    if (instanceCovariant().get().name() != "cat") return "instanceCovariant"
    if (instanceLong().get() != 1L) return "instanceLong"
    if (instanceNull().get() != null) return "instanceNull"
    if (instanceList().single() != "OK") return "instanceList"
    return "OK"
}
