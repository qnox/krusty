interface X {
    fun foo() = "O"
}
interface Z {
    fun bar() = "K"
}

interface A : X, Z
interface B : X, Z

fun interface IFoo<T> where T : X, T : Z {
    fun accept(t: T)
}

fun interface Bounded<T : X> {
    fun accept(t: T)
}

fun <T> sel(x: T, y: T) = x

class G<T>(private val y: T) where T : X, T : Z {
    fun check(x: IFoo<in T>) {
        x.accept(y)
    }

    fun bounded(x: Bounded<in T>) {
        x.accept(y)
    }
}

fun interface Chars<T : CharSequence> { fun accept(t: T) }
class Source<T : CharSequence>(private val y: T) {
    fun chars(x: Chars<in T>) { x.accept(y) }
}

fun box(): String {
    var seen = ""
    Source("a").chars { seen += it.length }
    if (seen != "1") return seen
    val g = sel(G<A>(object : A {}), G<B>(object : B {}))
    var s = ""
    g.check {
        s += it.foo()
        s += it.bar()
    }
    g.bounded {
        s += it.foo()
    }
    return if (s == "OKO") "OK" else s
}
