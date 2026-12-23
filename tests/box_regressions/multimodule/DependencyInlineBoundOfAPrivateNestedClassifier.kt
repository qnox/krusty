// A library inline member takes a reified type parameter bounded by a nested interface of a
// private sealed interface that extends it, as ktor's `ByteChannel.sleepWhile` does with
// `Slot.Task`. The consumer calls a member that reaches the inline member through the library.
// MODULE: lib
class Channel {
    private sealed interface Slot {
        object Empty : Slot

        sealed interface Task : Slot

        class Read(val times: Int) : Task
    }

    private var slot: Slot = Slot.Empty
    var woken = 0

    private inline fun <reified T : Slot.Task> park(task: T) {
        slot = task
        woken++
    }

    private inline fun <reified T : Slot.Task> sleepWhile(
        crossinline createTask: (Int) -> T,
        crossinline shouldSleep: () -> Boolean,
    ) {
        while (shouldSleep()) {
            park(createTask(1))
        }
    }

    fun read(times: Int) {
        var count = 0
        sleepWhile({ Slot.Read(it) }, { count++ < times })
    }
}

// MODULE: main(lib)
fun box(): String {
    val channel = Channel()
    channel.read(3)
    if (channel.woken != 3) return "fail: woken ${channel.woken}"
    return "OK"
}
