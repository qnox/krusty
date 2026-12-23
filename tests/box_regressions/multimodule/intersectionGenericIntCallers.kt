// MODULE: lib
// FILE: GenIntDefs.kt
interface IGen<T> {
    fun qux(x: T): Any
}

interface IInt {
    fun qux(x: Int): Int
}

interface IGenInt : IGen<Int>, IInt

interface IIntGen : IInt, IGen<Int>

class GenIntImpl : IGenInt, IIntGen {
    override fun qux(x: Int): Int = x + 1
}

// MODULE: main(lib)
// FILE: IntersectionGenericIntCallers.kt
fun callGenInt(x: IGenInt, v: Int): Int = x.qux(v)

fun callIntGen(x: IIntGen, v: Int): Int = x.qux(v)

fun box(): String {
    val gi = GenIntImpl()
    return if (callGenInt(gi, 10) == 11 && callIntGen(gi, 20) == 21) "OK" else "FAIL"
}
