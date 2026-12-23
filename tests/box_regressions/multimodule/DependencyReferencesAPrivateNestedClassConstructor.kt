// A library member references the constructor of a class private to its enclosing class, as ktor's
// `ByteChannel` does for the slot it parks a reader in. The class is serialized under a public
// signature that no provider publishes, so the reference's constructor is the one its own
// construction selects.
// MODULE: lib
class Channel {
    private class Read(val weight: Int)

    private inline fun <T> build(create: (Int) -> T, weight: Int): T = create(weight)

    fun woken(weight: Int): Int = build(::Read, weight).weight * 2
}

// MODULE: main(lib)
fun box(): String {
    val channel = Channel()
    if (channel.woken(3) != 6) return "fail: ${channel.woken(3)}"
    return "OK"
}
