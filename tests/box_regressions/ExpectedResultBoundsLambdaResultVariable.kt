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
}

fun covariant(): Out<Animal> = Factory.out { Cat() }

fun nullable(): Out<Animal?> = Factory.out { Cat() }

fun invariant(): Both<Animal> = Factory.both { Cat() }

fun branches(cat: Boolean): Out<Animal> = Factory.out { if (cat) Cat() else Dog() }

fun contravariant(sink: StringBuilder): In<Cat> = Factory.consumer { cat -> sink.append(cat.name()) }

fun twoLambdas(): Out<Animal> = Factory.twoResults({ Cat() }, { Dog() })

fun valueAndLambda(): Out<Animal> = Factory.valueAndResult(Cat()) { Dog() }

fun functionResult(): Out<(String) -> Int> = Factory.out { { it.length } }

fun box(): String {
    if (covariant().get().name() != "cat") return "covariant"
    if (nullable().get()?.name() != "cat") return "nullable"
    if (invariant().get().name() != "cat") return "invariant"
    if (branches(false).get().name() != "dog") return "branches"
    val sink = StringBuilder()
    contravariant(sink).put(Cat())
    if (sink.toString() != "cat") return "contravariant"
    if (twoLambdas().get().name() != "cat") return "twoLambdas"
    if (valueAndLambda().get().name() != "cat") return "valueAndLambda"
    if (functionResult().get()("ab") != 2) return "functionResult"
    return "OK"
}
