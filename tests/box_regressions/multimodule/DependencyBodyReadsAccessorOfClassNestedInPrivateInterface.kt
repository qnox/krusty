// A library body reads an abstract accessor of a public interface that is nested in an interface
// private to its library. No source names the nested interface, so only the exact identity the
// library's own body serializes reaches its accessor. On Native and Wasm the body is lowered from
// the library's KLIB; the implementor is created and used only inside the library.
// MODULE: lib
private sealed interface Slot {
    interface Task : Slot {
        val continuation: String
    }

    object Idle : Slot
}

private class Resume : Slot.Task {
    override val continuation: String
        get() = "OK"
}

class Channel {
    private var slot: Slot = Slot.Idle

    fun park() {
        slot = Resume()
    }

    fun resume(): String {
        val current = slot
        return if (current is Slot.Task) current.continuation else "idle"
    }
}

// MODULE: main(lib)
fun box(): String {
    val channel = Channel()
    if (channel.resume() != "idle") return "before park: ${channel.resume()}"
    channel.park()
    return channel.resume()
}
