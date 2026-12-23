// A library interface private to its enclosing class declares a member with a default body, which
// the interface's implementation inherits and an inline member calls, as ktor's
// `ByteChannel.Slot.Task.resume` does. The default reads an abstract member of the interface.
// MODULE: lib
class Channel {
    private sealed interface Slot {
        object Empty : Slot

        sealed interface Task : Slot {
            val weight: Int

            fun channel(): Channel

            fun resume() {
                channel().woken += weight
            }
        }

        class Read(override val weight: Int, private val owner: Channel) : Task {
            override fun channel(): Channel = owner
        }

        class Write(override val weight: Int, private val owner: Channel) : Task {
            override fun channel(): Channel = owner

            override fun resume() {
                owner.woken += weight * 10
            }
        }
    }

    private var slot: Slot = Slot.Empty
    var woken = 0

    private inline fun <reified T : Slot.Task> park(task: T) {
        slot = task
        task.resume()
    }

    fun read(weight: Int) {
        park(Slot.Read(weight, this))
    }

    fun write(weight: Int) {
        park(Slot.Write(weight, this))
    }
}

// MODULE: main(lib)
fun box(): String {
    val channel = Channel()
    channel.read(2)
    if (channel.woken != 2) return "fail: default ${channel.woken}"
    channel.write(3)
    if (channel.woken != 32) return "fail: override ${channel.woken}"
    return "OK"
}
