// A lambda in a local class member takes the values its body reads first, the class's captured
// values among them, ahead of the instance and of what a construction inside it includes.
fun box(): String {
    var log = ""
    val body = 10

    class Copying(var x: Int) {
        var y = 0

        fun copier(): () -> Copying {
            return {
                log += "copy;"
                val result = Copying(x)
                result.y += body
                result
            }
        }

        init {
            y += x
        }
    }

    class Reading(val x: Int) {
        fun reader(): () -> String = { log + x }
    }

    class Prefixed(val x: Int) {
        fun prefixed(): () -> String = { "$x$log$body" }
    }

    val copied = Copying(100).copier()()
    val result = log + copied.y + Reading(1).reader()() + Prefixed(2).prefixed()()
    return if (result == "copy;110copy;12copy;10") "OK" else result
}
