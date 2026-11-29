class WithDefault(val value: String, val suffix: String = "")

class WithVararg(vararg val values: String)

class Foo {
    inner class Bar(val value: String, val tail: String = "")
}

fun box(): String {
    val withDefault: (String) -> WithDefault = ::WithDefault
    val withVararg: (String) -> WithVararg = ::WithVararg
    val inner: Foo.(String) -> Foo.Bar = Foo::Bar
    if (withVararg("x").values.size != 1) return "fail"
    return withDefault("O").value + Foo().inner("K").value
}
