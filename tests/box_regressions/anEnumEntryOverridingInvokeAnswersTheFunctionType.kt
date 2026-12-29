// An enum entry overriding `invoke` answers a call through the function type, where the enum class
// inherits a default for it and where it leaves it abstract.

interface Prim : (Int, Long) -> String {
    override fun invoke(a: Int, b: Long): String = "default"
}

enum class Inherited : Prim {
    A,
    B {
        override fun invoke(a: Int, b: Long) = "entry"
    }
}

enum class Abstract : (Int, Long) -> String {
    A {
        override fun invoke(a: Int, b: Long) = "A"
    },
    B {
        override fun invoke(a: Int, b: Long) = "B"
    }
}

class X : (Int, Long) -> String {
    override fun invoke(a: Int, b: Long) = "X"
}

class Y : (Int, Long) -> String {
    override fun invoke(a: Int, b: Long) = "Y"
}

fun prim(f: (Int, Long) -> String) = f(1, 2)

fun box(): String {
    if (prim(X()) != "X" || prim(Y()) != "Y") return "class"
    if (prim(Inherited.A) != "default") return "default"
    if (prim(Inherited.B) != "entry") return "entry"
    if (prim(Abstract.A) != "A") return "abstract A"
    if (prim(Abstract.B) != "B") return "abstract B"
    return "OK"
}
