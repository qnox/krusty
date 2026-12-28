enum class Eager(val n: Int) {
    A(with(3) { this + 1 }),
    B(2);

    val viaRun = run { n + 1 }
    val plain = n
    val viaWith: Int = with(n) {
        val twice = this * 2
        twice + 1
    }
    var late = listOf(n).map { it + 1 }.first()
}

enum class Bodied {
    X {
        val viaRun = with(5) { this + 1 }
        val viaWith = with(viaRun) { this * 2 }

        override fun sum() = viaRun + viaWith
    };

    abstract fun sum(): Int
}

fun box(): String {
    val seen = "${Eager.A.viaRun} ${Eager.B.viaWith} ${Eager.B.late} ${Bodied.X.sum()}"
    return if (seen == "5 5 3 18") "OK" else seen
}
