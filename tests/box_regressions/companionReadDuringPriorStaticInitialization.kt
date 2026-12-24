// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks
// The implicit receiver of run in the first block reaches the companion while its earlier
// static initializer is running. It must not move the companion's initializer ahead of it.

var order = ""

class Phased {
    companion {
        val before = run { order += "1"; "O" }
    }
    companion object {
        val middle = run { order += "2"; "M" }
    }
    companion {
        val after = run { order += "3"; "K" }
    }
}

fun box(): String {
    val result = Phased.before + Phased.after
    check(Phased.middle == "M")
    return if (order == "123") result else "order:$order"
}
