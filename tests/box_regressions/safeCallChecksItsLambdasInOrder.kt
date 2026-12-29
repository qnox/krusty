class Own<T> {
    fun <A, B> run2(producer: () -> A, job: (A) -> B): B = job(producer())
}

fun <T, A, B> T.ext2(producer: () -> A, job: (A) -> B): B = job(producer())

fun member(own: Own<Int>?): Any? =
    own?.run2({ "abc" }) { x -> try { x.length } catch (e: Exception) { -1 } }

fun extension(own: Own<Int>?): Any? =
    own?.ext2({ "abcd" }) { x -> try { x.length } finally { } }

fun inferred(own: Own<Int>?): Int? = own?.run2({ 1 }) { x -> x + 1 }

fun box(): String {
    val own = Own<Int>()
    val got = "${member(own)} ${extension(own)} ${inferred(own)} ${member(null)}"
    return if (got == "3 4 2 null") "OK" else got
}
