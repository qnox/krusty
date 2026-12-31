// A generic interface of a library called with `Unit` for its type parameter: the argument is the
// `Unit` instance in the erased reference slot, through a safe call, a non-null call and a local.
// MODULE: lib
interface Completable<T> {
    fun complete(value: T): Boolean
    fun describe(): String
}

private class CompletableImpl<T> : Completable<T> {
    private var held: Any? = null

    override fun complete(value: T): Boolean {
        val first = held == null
        held = value
        return first
    }

    override fun describe(): String = held.toString()
}

fun <T> completable(): Completable<T> = CompletableImpl()

// MODULE: main(lib)
fun box(): String {
    val cell: Completable<Unit>? = completable()
    val unit = Unit
    val first = cell?.complete(Unit)
    val second = cell!!.complete(unit)
    return if (first == true && second == false && cell.describe() == "kotlin.Unit") "OK"
    else "fail: $first $second ${cell.describe()}"
}
