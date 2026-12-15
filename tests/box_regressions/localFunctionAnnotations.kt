// WITH_STDLIB

@Retention(AnnotationRetention.RUNTIME)
annotation class RT(val value: String)

@Retention(AnnotationRetention.BINARY)
annotation class BIN(val value: String)

@Retention(AnnotationRetention.SOURCE)
annotation class SRC(val value: String)

fun outer(cap: Int): String {
    @RT("local")
    @BIN("bin")
    @SRC("src")
    fun String.local(@RT("param") x: Int): String = "$this:$cap:$x"

    @RT("def")
    fun withDefault(@RT("d") x: Int = 1): Int = cap + x

    return "a".local(1) + "|" + withDefault()
}

class Host(val k: Int) {
    fun run(cap: Int): String {
        @RT("memberLocal")
        fun String.local(@RT("p") x: Int): String = "$this:$k:$cap:$x"

        @RT("dep")
        @Deprecated("old")
        fun depLocal(a: Int, @BIN("p2") b: String): String = "$cap:$a:$b"

        return "m".local(2) + "|" + depLocal(3, "z")
    }
}

fun box(): String {
    val a = outer(10)
    if (a != "a:10:1|11") return "FAIL1: $a"
    val b = Host(7).run(4)
    if (b != "m:7:4:2|4:3:z") return "FAIL2: $b"
    return "OK"
}
