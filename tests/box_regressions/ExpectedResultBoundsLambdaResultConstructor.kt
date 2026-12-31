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

class Plain<T>(val make: () -> T) : Res<T>

class Outer {
    class Nested<T>(val make: () -> T) : Res<T>

    class Fixed<T>(val make: () -> T) : Holder<T>
}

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

fun box(): String {
    if (name(bare()) != "cat") return "FAIL bare"
    if (name(qualified()) != "dog") return "FAIL qualified"
    if (name(nestedInCall()) != "cat") return "FAIL nested"
    if ((nullable() as Outer.Nested<*>).make().let { (it as Animal).name() } != "cat") return "FAIL nullable"
    if ((invariant() as Outer.Fixed<*>).make().let { (it as Animal).name() } != "cat") return "FAIL invariant"
    if ((functionResult() as Outer.Nested<*>).make().let { @Suppress("UNCHECKED_CAST") (it as (String) -> Int)("ab") } != 2) return "FAIL functionResult"
    if ((branches("x") { it + "!" } as Outer.Nested<*>).make() != "x!") return "FAIL branches"
    if (name(joined(false)) != "dog") return "FAIL joined"
    return "OK"
}
