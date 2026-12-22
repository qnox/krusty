// A member inline call whose generic result is `Unit`, in an arm of a statement `when` that
// dispatches through a switch: kotlinc discards the erased result where the inlined body produces
// it and casts nothing to `Unit` in front of the joined value's `pop`. A call that leaves a
// defaulted argument out goes through the `$default` stub, whose erased result is cast to `Unit`.

class Channel {
    var log = ""

    inline fun <R> send(first: () -> R, second: () -> R, useFirst: Boolean): R =
        if (useFirst) first() else second()

    inline fun <R> sendOrFail(first: () -> R, second: () -> R = { error("unexpected") }): R = first()

    inline fun <R> retry(value: Int, onFirst: () -> R, onSecond: () -> R): R {
        var index = value
        while (true) {
            when (index) {
                0 -> return onFirst()
                1 -> return onSecond()
            }
            index++
        }
    }

    fun dispatch(value: Int, onFirst: () -> Unit, onSecond: () -> Unit) {
        when (value) {
            0 -> onFirst()
            1 -> onSecond()
            else -> send(onFirst, onSecond, value == 2)
        }
    }

    fun dispatchLeavingDefault(value: Int, onFirst: () -> Unit, onSecond: () -> Unit) {
        when (value) {
            0 -> onFirst()
            1 -> onSecond()
            else -> sendOrFail(onFirst)
        }
    }

    fun dispatchRetrying(value: Int, onFirst: () -> Unit, onSecond: () -> Unit) {
        when (value) {
            0 -> onFirst()
            1 -> onSecond()
            else -> retry(value - 2, onFirst, onSecond)
        }
    }
}

fun box(): String {
    val channel = Channel()
    val first = { channel.log += "first;" }
    val second = { channel.log += "second;" }
    channel.dispatch(0, first, second)
    channel.dispatch(1, first, second)
    channel.dispatch(2, first, second)
    channel.dispatch(3, first, second)
    channel.dispatchLeavingDefault(2, first, second)
    channel.dispatchRetrying(2, first, second)
    channel.dispatchRetrying(3, first, second)
    if (channel.log != "first;second;first;second;first;first;second;") return "FAIL: ${channel.log}"
    return "OK"
}
