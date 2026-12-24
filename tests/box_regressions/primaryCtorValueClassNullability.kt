data class ResultHolder(val r: Result<Boolean>, val rn: Result<Boolean>?)

class MixedResultHolder(
    val prop: Result<String>,
    plain: Result<String>,
    val nullableProp: Result<String>?,
) {
    val plainLen: Int = plain.getOrDefault("").length
}

class WithSecondary(val r: Result<Int>) {
    constructor(r: Result<Int>, extra: Int) : this(r)
}

class GenericResultHolder<T>(val r: Result<T>, val raw: T)

fun box(): String {
    val h = ResultHolder(Result.success(true), null)
    if (h.r.getOrNull() != true || h.rn != null) return "fail holder"
    val m = MixedResultHolder(Result.success("a"), Result.success("OK"), null)
    if (m.prop.getOrNull() != "a" || m.plainLen != 2 || m.nullableProp != null) return "fail mixed"
    val s = WithSecondary(Result.success(42), 1)
    if (s.r.getOrNull() != 42) return "fail secondary"
    val g = GenericResultHolder(Result.success("ok"), null)
    if (g.r.getOrNull() != "ok" || g.raw != null) return "fail generic"
    return "OK"
}
