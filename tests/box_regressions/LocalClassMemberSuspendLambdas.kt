// A suspend lambda written in a member class of a local class is a class named under that member.
fun box(): String {
    class Outer(val k: String) {
        inner class Inner {
            fun deferred(): suspend () -> String = { k }

            fun letters(): Sequence<String> = sequence {
                yield("O")
                yield(k)
            }
        }
    }
    val inner = Outer("K").Inner()
    inner.deferred()
    var joined = ""
    for (letter in inner.letters()) joined += letter
    return joined
}
