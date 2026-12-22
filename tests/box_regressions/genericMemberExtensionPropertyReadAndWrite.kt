class Host {
    var log = ""

    val <T> T.self: T
        get() = this

    var <T> List<T>.head: T
        get() = this[0]
        set(value) {
            log += "set:$value;"
        }

    fun run(): String {
        val text = "a".self
        val number = 7.self
        val words = listOf("x", "y")
        words.head = "z"
        val head = words.head
        return "$text$number$head$log"
    }
}

fun box(): String {
    val result = Host().run()
    return if (result == "a7xset:z;") "OK" else "fail:$result"
}
