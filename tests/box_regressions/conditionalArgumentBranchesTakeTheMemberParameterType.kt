class Box<E>(val tag: String = "box")

class Sink {
    var got = ""
    fun put(x: Box<String>) {
        got += x.tag + ";"
    }
}

class Holder<T> {
    var got = ""
    fun put(x: T) {
        got += (if (x is Box<*>) x.tag else "list") + ";"
    }
    fun putAll(x: Box<T>) {
        got += x.tag + ";"
    }
}

fun <E> boxOf(tag: String): Box<E> = Box(tag)

fun box(): String {
    val sink = Sink()
    val holder = Holder<Box<String>>()
    val strings = Holder<String>()
    val list = Holder<ArrayList<String>>()
    var flag = true
    fun both() {
        sink.put(if (flag) Box() else Box())
        sink.put(
            when {
                flag -> Box("when")
                else -> Box()
            },
        )
        sink.put(if (flag) { Box("block") } else { Box() })
        sink.put(if (flag) boxOf("call") else boxOf("other"))
        holder.put(if (flag) Box() else Box())
        holder.put(if (flag) boxOf("held") else Box())
        strings.putAll(if (flag) Box("all") else Box())
        list.put(if (flag) ArrayList() else ArrayList())
    }
    both()
    flag = false
    both()
    if (sink.got != "box;when;block;call;box;box;box;other;")
        return "sink: " + sink.got
    if (holder.got != "box;held;box;box;")
        return "holder: " + holder.got
    if (strings.got != "all;box;")
        return "strings: " + strings.got
    if (list.got != "list;list;")
        return "list: " + list.got
    return "OK"
}
