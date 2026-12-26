class Box<E>(val tag: String = "box")

class Sink<E> {
    var got = ""
    fun put(x: E) {
        got += (if (x is Box<*>) x.tag else "other") + ";"
    }
}

class Host(val flag: Boolean) {
    var got = ""
    fun put(x: Box<String>) {
        got += x.tag + ";"
    }
    fun run(): String {
        put(if (flag) Box() else Box())
        return got
    }
}

fun box(): String {
    val sink = Sink<Box<String>>()
    var flag = true
    fun both() {
        with(sink) { put(if (flag) Box() else Box()) }
        sink.run { put(if (flag) Box("run") else Box()) }
    }
    both()
    flag = false
    both()
    if (sink.got != "box;run;box;box;") return "sink: " + sink.got
    val host = Host(false).run()
    if (host != "box;") return "host: " + host
    return "OK"
}
