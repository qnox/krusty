@Target(AnnotationTarget.TYPE)
annotation class Tag

typealias TaggedInt = @Tag Int

open class Task(val seed: Int = 0) {
    open fun run(x: TaggedInt): Int = seed + x
}

fun create(f: ((TaggedInt) -> Int) -> Task): Task = f { it }

fun createBg(flag: Boolean = true) = create { runCb ->
    object : Task(if (flag) 10 else 0) {
        override fun run(x: TaggedInt) = runCb(x + seed)
    }
}

val topBg = create { cb ->
    val obj = object : Task(5) {
        fun compute(x: Int) = cb(x) + seed
        fun Int.scale() = cb(this) * 2
        val bonus = cb(1) * 3
        val Int.doubled get() = cb(1) * 3
        override fun run(x: TaggedInt): Int = compute(x) + bonus
    }
    obj
}

fun createLocalClass(offset: Int) = create { cb ->
    class Local(val a: Int) : Task(offset) {
        fun compute(x: Int) = cb(a + x) + seed
        override fun run(x: TaggedInt): Int = compute(x)
    }
    Local(3)
}

fun box(): String {
    val t1 = createBg()
    if (t1.run(5) != 15) return "fail1: ${t1.run(5)}"
    val t2 = createBg(false)
    if (t2.run(5) != 5) return "fail2: ${t2.run(5)}"
    if (topBg.run(4) != 12) return "fail3: ${topBg.run(4)}"
    val t4 = createLocalClass(20)
    if (t4.run(7) != 30) return "fail4: ${t4.run(7)}"
    return "OK"
}
