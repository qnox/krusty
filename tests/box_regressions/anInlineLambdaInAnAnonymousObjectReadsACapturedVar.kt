class Switch {
    var on = false
}

open class Gate {
    open fun pass(switch: Switch): Int = 0
}

fun gate(): Gate {
    var open = false
    val result =
        object : Gate() {
            override fun pass(switch: Switch): Int {
                switch.apply { if (open) on = true }
                return switch.let { if (open && it.on) 1 else 2 }
            }
        }
    open = true
    return result
}

fun counter(): Gate {
    var count = 0
    return object : Gate() {
        override fun pass(switch: Switch): Int {
            switch.also { count++ }
            return run { count }
        }
    }
}

fun box(): String {
    val counted = counter()
    val result = "${gate().pass(Switch())}${counted.pass(Switch())}${counted.pass(Switch())}"
    return if (result == "112") "OK" else result
}
