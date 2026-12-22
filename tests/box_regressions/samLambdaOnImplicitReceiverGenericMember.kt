fun interface Action {
    fun run(x: Int)
}

class Host {
    var seen = 0
    fun <T> use(value: T, action: Action) = action.run(value as Int)
    fun test(): String {
        use(1) {
            when (it) {
                0 -> {}
            }
            seen = it
        }
        return if (seen == 1) "OK" else "fail"
    }
}

fun box(): String = Host().test()
