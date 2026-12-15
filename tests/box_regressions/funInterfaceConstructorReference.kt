OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val text: String)

fun interface KSupplier<T> {
    fun get(): T
}

fun interface KRunnable {
    fun run()
}

fun interface KVc {
    fun accept(v: Tag): String
}

fun interface KExt {
    fun String.accept(s: String): String
}

val ks1: (() -> String) -> KSupplier<String> = ::KSupplier
val ks2: (() -> String) -> KSupplier<String> = ::KSupplier
val kr = ::KRunnable
val kvc: ((Tag) -> String) -> KVc = ::KVc
val kext: (String.(String) -> String) -> KExt = ::KExt

fun box(): String {
    if (ks1 { "a" }.get() != "a") return "fail-supplier"

    var ran = ""
    kr { ran = "ok" }.run()
    if (ran != "ok") return "fail-runnable"

    val tagFn: (Tag) -> String = { it.text }
    if (kvc(tagFn).accept(Tag("tag")) != "tag") return "fail-vc"

    val extFn: String.(String) -> String = { s -> this + s }
    val ext = kext(extFn)
    with(ext) {
        if ("O".accept("K") != "OK") return "fail-ext"
    }

    if (ks1 != ks2 || ks1 == kr) return "fail-eq"
    return "OK"
}
