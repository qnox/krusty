typealias MyList<T> = kotlin.collections.ArrayList<T>
typealias Erased<T> = String

class Box<T>(val v: T)

fun <T> fromNullable(x: T?): MyList<T> = arrayListOf()
fun <T> fromNullable2(x: T?, y: T): MyList<T> = arrayListOf()
fun <T> fromOut(x: Box<out T>): MyList<T> = arrayListOf()
fun <T> fromIn(x: Box<in T>): MyList<T> = arrayListOf()
fun <T> erasedVararg(vararg xs: T): Erased<T> = ""
fun <T> erasedOut(x: Box<out T>): Erased<T> = ""
fun <T> erasedNullable(x: T?): Erased<T> = ""
fun <T> erasedNullable2(x: T?, y: T): Erased<T> = ""

val a1 = arrayListOf(1, 2, 3)
val a2 = arrayListOf<Int?>(1, null)
val a3 = arrayListOf(1, null)
val n1 = fromNullable(1 as Int?)
val n2 = fromNullable2(1 as Int?, null as Int?)
val o1 = fromOut(Box(1) as Box<out Int>)
val o2 = fromOut(Box(1) as Box<out Int?>)
val o3 = fromOut(Box(1) as Box<*>)
val i1 = fromIn(Box(1) as Box<in Int>)
val i2 = fromIn(Box(1) as Box<in Int?>)
val e1 = erasedVararg(1, 2)
val e2 = erasedVararg(1, null)
val eo1 = erasedOut(Box(1) as Box<out Int>)
val eo2 = erasedOut(Box(1) as Box<*>)
val en1 = erasedNullable(1 as Int?)
val en2 = erasedNullable2(1 as Int?, null as Int?)

fun box(): String {
    if (a1.size != 3) return "Fail a1: ${a1.size}"
    if (a2.size != 2 || a3.size != 2) return "Fail a2/a3"
    if (n1.size + n2.size != 0) return "Fail n"
    if (o1.size + o2.size + o3.size != 0) return "Fail o"
    if (i1.size + i2.size != 0) return "Fail i"
    if (e1 + e2 + eo1 + eo2 + en1 + en2 != "") return "Fail e"
    return "OK"
}
