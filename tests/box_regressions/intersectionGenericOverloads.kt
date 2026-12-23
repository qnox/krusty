interface IGen<T> {
    fun qux(x: T): Any
}

interface IStr {
    fun qux(x: String): CharSequence
}

interface IGenStr : IGen<String>, IStr

interface IStrGen : IStr, IGen<String>

interface IGenIntStr : IGen<Int>, IStr

interface IOver1 {
    fun baz(x: Any): Any
}

interface IOver2 {
    fun baz(x: String): CharSequence
}

interface IOver12 : IOver1, IOver2

class GenStrImpl : IGenStr, IStrGen {
    override fun qux(x: String): String = x
}

class GenIntStrImpl : IGenIntStr {
    override fun qux(x: Int): Any = x

    override fun qux(x: String): CharSequence = x
}

class OverImpl : IOver12 {
    override fun baz(x: Any): Any = x

    override fun baz(x: String): CharSequence = x
}

fun callGenStr(x: IGenStr, s: String): CharSequence = x.qux(s)

fun callStrGen(x: IStrGen, s: String): CharSequence = x.qux(s)

fun callGenIntStr(x: IGenIntStr, s: String): CharSequence = x.qux(s)

fun callOver12(x: IOver12, s: String): CharSequence = x.baz(s)

fun box(): String {
    val gs = GenStrImpl()
    val gis = GenIntStrImpl()
    val ov = OverImpl()
    return if (
        callGenStr(gs, "a") == "a" &&
        callStrGen(gs, "b") == "b" &&
        callGenIntStr(gis, "c") == "c" &&
        callOver12(ov, "d") == "d"
    ) "OK" else "FAIL"
}
