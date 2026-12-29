// A local class in a setter that writes `field` reads the instance ahead of the written value, so
// its constructor takes the instance first.
class Held {
    var value: String = "U"
        set(argument) {
            class Writer {
                fun write() {
                    field = argument + "K"
                }
            }
            Writer().write()
        }
}

fun box(): String {
    val held = Held()
    held.value = "O"
    return held.value
}
