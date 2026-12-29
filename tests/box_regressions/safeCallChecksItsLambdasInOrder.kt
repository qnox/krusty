class Own<T> {
    fun <A, B> run2(producer: () -> A, job: (A) -> B): B = job(producer())
    fun <A, B> run1(value: A, job: (A) -> B): B = job(value)
}

fun <T, A, B> T.ext2(producer: () -> A, job: (A) -> B): B = job(producer())

fun member(own: Own<Int>?): Any? =
    own?.run2({ "abc" }) { x -> try { x.length } catch (e: Exception) { -1 } }

fun extension(own: Own<Int>?): Any? =
    own?.ext2({ "abcd" }) { x -> try { x.length } finally { } }

fun inferred(own: Own<Int>?): Int? = own?.run2({ 1 }) { x -> x + 1 }

// The expected type only bounds a lambda's result: it keeps its own type.
fun wider(own: Own<Int>?): Number? = own?.run2({ "abc" }) { x -> x.length }

fun single(own: Own<Int>?): Any? = own?.run1("ab") { x -> x.length }

fun literal(own: Own<Int>?): Long? = own?.run1("a") { 1 }

fun box(): String {
    val own = Own<Int>()
    val got = "${member(own)} ${extension(own)} ${inferred(own)} ${member(null)}" +
        " ${wider(own)} ${single(own)} ${literal(own)}"
    return if (got == "3 4 2 null 3 2 1") "OK" else got
}
