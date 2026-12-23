// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmField` is a JVM-only annotation; other targets have no equivalent.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int) {
    companion object {
        const val C = 7
        val zero = Id(0)
        val maybe: Id? = Id(1)
        @JvmField val jf = "j"
        lateinit var late: String
        var counter = 0
        init {
            counter += 2
            late = "L"
        }
        val after = counter + 1
    }
}

fun box(): String {
    val ok = Id.zero.raw == 0 && Id.maybe?.raw == 1 && Id.jf == "j" && Id.late == "L" &&
        Id.counter == 2 && Id.after == 3 && Id.C == 7
    return if (ok) "OK" else "fail"
}
