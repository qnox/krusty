interface IFoo {
    fun foo(): String
}

interface IBar {
    fun bar(): String
}

abstract class Base(val x: IFoo)

abstract class BaseFn(val fn: () -> RefEnum)

enum class RefEnum : IFoo, IBar {
    FOO {
        inner class SuperArg : Base(FOO)

        inner class PropInit {
            val implicitCall = foo()
            val fromProp = FOO.foo()
            val anyRef: Any = FOO
            val ifooRef: IFoo = FOO
        }

        inner class Delegated : IFoo by FOO

        inner class SuperLambda : BaseFn({ FOO })

        val a = SuperArg()
        val p = PropInit()
        val d = Delegated()
        val l = SuperLambda()

        fun eqAny(x: Any?): Boolean = this == x

        override fun foo() = "OK"

        override fun selfRef(): RefEnum = FOO

        override fun bar(): String {
            if (selfRef() !== this) return "selfRef"
            if (this != FOO || !(this == FOO) || !eqAny(FOO) || eqAny("other")) return "eq"
            if (a.x.foo() != "OK") return "superArg"
            if (p.implicitCall != "OK" || p.fromProp != "OK") return "propInit"
            if (p.anyRef !== this || p.ifooRef !== this) return "propRef"
            if (d.foo() != "OK") return "delegated"
            if (l.fn().foo() != "OK") return "superLambda"
            return "OK"
        }
    };

    abstract fun selfRef(): RefEnum
}

class Outer(val prefix: String) {
    fun make(y: Int): IFoo = object : IFoo {
        override fun foo() = "$prefix:$y"
    }

    inner class Inner(y: Int) : IFoo by make(y) {
        var extra: String = ""

        constructor() : this(1) {
            extra = prefix
        }
    }
}

fun box(): String {
    val enumResult = RefEnum.FOO.bar()
    if (enumResult != "OK") return enumResult

    val outer = Outer("O")
    val direct = outer.Inner(2)
    if (direct.foo() != "O:2" || direct.extra != "") return "direct:${direct.foo()}:${direct.extra}"

    val secondary = outer.Inner()
    if (secondary.foo() != "O:1" || secondary.extra != "O") return "secondary:${secondary.foo()}:${secondary.extra}"

    return "OK"
}
