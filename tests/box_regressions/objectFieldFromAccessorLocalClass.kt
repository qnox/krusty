// A local class in an accessor of an object's property reaches the private backing field through
// the object's accessors.
object Held {
    var value = "no"
        get() {
            class Reader {
                fun read(): String = field
            }
            return Reader().read()
        }
        set(argument) {
            class Writer {
                fun write() {
                    field = argument
                }
            }
            Writer().write()
        }
}

fun box(): String {
    Held.value = "OK"
    return Held.value
}
