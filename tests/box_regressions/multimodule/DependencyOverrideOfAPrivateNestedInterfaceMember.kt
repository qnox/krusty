// A library class private to its enclosing class implements a member of a nested interface of a
// private sealed interface, and an inline member calls that member through the interface, as
// ktor's `ByteChannel` calls `Slot.Task.resume`. The members of both serialize under public
// signatures although no provider publishes them.
// MODULE: lib
class Channel {
    private sealed interface Slot {
        object Empty : Slot

        sealed interface Task : Slot {
            val weight: Int

            fun resume()
        }

        class Read(override val weight: Int, val channel: Channel) : Task {
            override fun resume() {
                channel.woken += weight
            }
        }
    }

    private var slot: Slot = Slot.Empty
    var woken = 0

    private inline fun <reified T : Slot.Task> park(task: T) {
        slot = task
        task.resume()
    }

    private inline fun <reified T : Slot.Task> sleepWhile(
        crossinline createTask: (Int) -> T,
        crossinline shouldSleep: () -> Boolean,
    ) {
        while (shouldSleep()) {
            park(createTask(2))
        }
    }

    fun read(limit: Int) {
        sleepWhile({ Slot.Read(it, this) }, { woken < limit })
    }
}

// MODULE: main(lib)
fun box(): String {
    val channel = Channel()
    channel.read(6)
    if (channel.woken != 6) return "fail: woken ${channel.woken}"
    return "OK"
}
