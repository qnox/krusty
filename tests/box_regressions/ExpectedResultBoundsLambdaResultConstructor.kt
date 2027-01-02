// A constructor call's expected type bounds the class variables by their variance in the
// constructed class's supertype. A variable in a covariant position that only a lambda argument's
// result evidences is solved by that result, so the lambda is typed by its own body, whether the
// constructor is reached by a bare name or through a qualifier. An invariant supertype fixes the
// variable to the expectation.
interface Res<out T>

interface Holder<T>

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

class Plain<T>(val make: () -> T) : Res<T>

class PlainTwo<T>(val first: () -> T, val second: () -> T) : Res<T>

class Outer {
    class Nested<T>(val make: () -> T) : Res<T>

    class NestedTwo<T>(val first: () -> T, val second: () -> T) : Res<T>

    class Fixed<T>(val make: () -> T) : Holder<T>
}

fun fail(): Nothing = fail()

fun <T> mk(): T = fail()

fun bare(): Res<Animal> = Plain { Cat() }

fun qualified(): Res<Animal> = Outer.Nested { Dog() }

fun nullable(): Res<Animal?> = Outer.Nested { Cat() }

fun invariant(): Holder<Animal> = Outer.Fixed { Cat() }

fun nestedInCall(): Res<Animal> = run { Outer.Nested { Cat() } }

fun name(result: Res<Animal>): String = when (result) {
    is Plain<*> -> (result.make() as Animal).name()
    is Outer.Nested<*> -> (result.make() as Animal).name()
    else -> "other"
}

fun functionResult(): Res<(String) -> Int> = Outer.Nested { { it.length } }

fun <T> branches(text: String?, transform: (String) -> T): Res<T> = when (text) {
    null -> Outer.Nested { transform("") }
    else -> Outer.Nested { transform(text) }
}

fun joined(flag: Boolean): Res<Animal> = if (flag) Plain { Cat() } else Plain { Dog() }

fun twoNullCatBare(): Res<Any?> = PlainTwo({ null }, { Cat() })

fun twoNullCatQual(): Res<Any?> = Outer.NestedTwo({ null }, { Cat() })

fun explicitBare(): Res<Animal> = Plain<Animal> { Cat() }

fun explicitQual(): Res<Animal> = Outer.Nested<Animal> { Cat() }

fun longBare(): Res<Long> = Plain { 1 }

fun longQual(): Res<Long> = Outer.Nested { 1 }

fun longBranchesQual(flag: Boolean): Res<Long> = Outer.Nested { if (flag) 1 else 2 }

fun listLongBare(): Res<List<Long>> = Plain { listOf(1) }

fun listLongQual(): Res<List<Long>> = Outer.Nested { listOf(1) }

fun mutableAnyQual(): Res<MutableList<Any>> = Outer.Nested { mutableListOf("a") }

fun mkStrBare(): Res<String> = Plain { mk() }

fun mkStrQual(): Res<String> = Outer.Nested { mk() }

fun nestedFunBare(): Res<(Int) -> Int> = Plain { { it + 1 } }

fun nestedFunQual(): Res<(Int) -> Int> = Outer.Nested { { it + 1 } }

fun comparatorBare(): Res<Comparator<String>> = Plain { Comparator { x, y -> x.length - y.length } }

fun comparatorQual(): Res<Comparator<String>> = Outer.Nested { Comparator { x, y -> x.length - y.length } }

fun unitBare(): Res<Unit> = Plain { 1 }

fun unitQual(): Res<Unit> = Outer.Nested { 1 }

fun funUnitBare(): Res<() -> Unit> = Plain { { 1 } }

fun funUnitQual(): Res<() -> Unit> = Outer.Nested { { 1 } }

fun byteNullBare(flag: Boolean): Res<Byte?> = Plain { if (flag) 1 else null }

fun byteNullQual(flag: Boolean): Res<Byte?> = Outer.Nested { if (flag) 1 else null }

fun bxNullQual(): Res<Bx<String>> = Outer.Nested { Bx(null) }

fun nullAnyQual(): Res<Any?> = Outer.Nested { null }

fun nullStrBare(): Res<String?> = Plain { null }

fun nullStrQual(): Res<String?> = Outer.Nested { null }

fun nothingAnyQual(): Res<Any?> = Outer.Nested { fail() }

fun emptyListQual(): Res<List<String>> = Outer.Nested { emptyList() }

@Suppress("UNCHECKED_CAST")
fun box(): String {
    if (name(bare()) != "cat") return "FAIL bare"
    if (name(qualified()) != "dog") return "FAIL qualified"
    if (name(nestedInCall()) != "cat") return "FAIL nested"
    if ((nullable() as Outer.Nested<*>).make().let { (it as Animal).name() } != "cat") return "FAIL nullable"
    if ((invariant() as Outer.Fixed<*>).make().let { (it as Animal).name() } != "cat") return "FAIL invariant"
    if ((functionResult() as Outer.Nested<*>).make().let { (it as (String) -> Int)("ab") } != 2) return "FAIL functionResult"
    if ((branches("x") { it + "!" } as Outer.Nested<*>).make() != "x!") return "FAIL branches"
    if (name(joined(false)) != "dog") return "FAIL joined"
    if ((twoNullCatBare() as PlainTwo<*>).first() != null) return "FAIL twoNullCatBare1"
    if (((twoNullCatBare() as PlainTwo<*>).second() as Animal).name() != "cat") return "FAIL twoNullCatBare2"
    if ((twoNullCatQual() as Outer.NestedTwo<*>).first() != null) return "FAIL twoNullCatQual1"
    if (((twoNullCatQual() as Outer.NestedTwo<*>).second() as Animal).name() != "cat") return "FAIL twoNullCatQual2"
    if (name(explicitBare()) != "cat") return "FAIL explicitBare"
    if (name(explicitQual()) != "cat") return "FAIL explicitQual"
    if ((longBare() as Plain<*>).make() != 1L) return "FAIL longBare"
    if ((longQual() as Outer.Nested<*>).make() != 1L) return "FAIL longQual"
    if ((longBranchesQual(true) as Outer.Nested<*>).make() != 1L) return "FAIL longBranchesQual1"
    if ((longBranchesQual(false) as Outer.Nested<*>).make() != 2L) return "FAIL longBranchesQual2"
    if ((listLongBare() as Plain<*>).make() != listOf(1L)) return "FAIL listLongBare"
    if ((listLongQual() as Outer.Nested<*>).make() != listOf(1L)) return "FAIL listLongQual"
    if ((mutableAnyQual() as Outer.Nested<*>).make() != mutableListOf<Any>("a")) return "FAIL mutableAnyQual"
    val deferredBare: Res<String> = mkStrBare()
    val deferredQual: Res<String> = mkStrQual()
    if (deferredBare.toString().isEmpty() || deferredQual.toString().isEmpty()) return "FAIL mkStr"
    if (((nestedFunBare() as Plain<*>).make() as (Int) -> Int)(41) != 42) return "FAIL nestedFunBare"
    if (((nestedFunQual() as Outer.Nested<*>).make() as (Int) -> Int)(41) != 42) return "FAIL nestedFunQual"
    if (((comparatorBare() as Plain<*>).make() as Comparator<String>).compare("abc", "a") <= 0) return "FAIL comparatorBare"
    if (((comparatorQual() as Outer.Nested<*>).make() as Comparator<String>).compare("abc", "a") <= 0) return "FAIL comparatorQual"
    if ((unitBare() as Plain<*>).make() != Unit) return "FAIL unitBare"
    if ((unitQual() as Outer.Nested<*>).make() != Unit) return "FAIL unitQual"
    if (((funUnitBare() as Plain<*>).make() as () -> Unit)() != Unit) return "FAIL funUnitBare"
    if (((funUnitQual() as Outer.Nested<*>).make() as () -> Unit)() != Unit) return "FAIL funUnitQual"
    if ((byteNullBare(true) as Plain<*>).make() != 1.toByte()) return "FAIL byteNullBare1"
    if ((byteNullBare(false) as Plain<*>).make() != null) return "FAIL byteNullBare2"
    if ((byteNullQual(true) as Outer.Nested<*>).make() != 1.toByte()) return "FAIL byteNullQual1"
    if ((byteNullQual(false) as Outer.Nested<*>).make() != null) return "FAIL byteNullQual2"
    if (((bxNullQual() as Outer.Nested<*>).make() as Bx<*>).t != null) return "FAIL bxNullQual"
    if ((nullAnyQual() as Outer.Nested<*>).make() != null) return "FAIL nullAnyQual"
    if ((nullStrBare() as Plain<*>).make() != null) return "FAIL nullStrBare"
    if ((nullStrQual() as Outer.Nested<*>).make() != null) return "FAIL nullStrQual"
    if (nothingAnyQual().toString().isEmpty()) return "FAIL nothingAnyQual"
    if ((emptyListQual() as Outer.Nested<*>).make() != emptyList<String>()) return "FAIL emptyListQual"
    return "OK"
}
