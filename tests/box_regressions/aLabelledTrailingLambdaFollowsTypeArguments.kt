// `callee<T> label@{ … }` passes the labelled lambda to the generic call.

fun <T> produce(block: () -> T): T = block()

class Holder {
    fun <T> pass(value: T, block: (T) -> T): T = block(value)

    inline fun <reified T> first(block: () -> T): T = block()
}

fun box(): String {
    val early = produce<String> outer@{
        if (Holder().first<Int> { 1 } == 1) return@outer "O"
        "no"
    }
    val late = produce<String> only@{ return@only "K" }
    return early + late
}
