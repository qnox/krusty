class Holder<T>(val value: T) {
    operator fun invoke(): T = value
}

class Owner(val held: Holder<Int>, val maybe: Holder<Int?>)

class Key<T>(val value: T) : (Int) -> T {
    override fun invoke(index: Int): T = value
}

fun plus(holder: Holder<Int>): Int = holder() + 1

fun same(holder: Holder<Int>): Boolean = holder() == 3

fun swapped(holder: Holder<Int>): Boolean = 3 == holder()

fun less(holder: Holder<Int>): Boolean = holder() < 4

fun function(key: Key<Int>): Int = key(0) + 1

fun safe(owner: Owner?): Int? = owner?.held()

fun safeNullable(owner: Owner?): Int? = owner?.maybe()

fun length(holder: Holder<String>): Int = holder().length

fun box(): String {
    val holder = Holder(3)
    val owner = Owner(holder, Holder<Int?>(null))
    if (plus(holder) != 4) return "fail plus"
    if (!same(holder)) return "fail same"
    if (!swapped(holder)) return "fail swapped"
    if (!less(holder)) return "fail less"
    if (function(Key(5)) != 6) return "fail function"
    if (safe(owner) != 3) return "fail safe"
    if (safe(null) != null) return "fail safe null"
    if (safeNullable(owner) != null) return "fail safe nullable"
    if (length(Holder("four")) != 4) return "fail length"
    return "OK"
}
