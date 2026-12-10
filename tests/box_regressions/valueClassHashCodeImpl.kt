import kotlin.time.Duration.Companion.seconds

fun box(): String {
    val u = 7u
    val l = 9uL
    val d = 3.seconds
    val r = Result.success(1)
    val direct = u.hashCode() + l.hashCode() + (d.hashCode() - d.hashCode()) + (r.hashCode() - r.hashCode())
    val f = u::hashCode
    val g = l::hashCode
    val h = d::hashCode
    val i = r::hashCode
    if (direct != 7 + 9) return "FAIL direct $direct"
    if (f() != 7 || g() != 9) return "FAIL unsigned reference ${f()} ${g()}"
    if (h() != d.hashCode() || i() != r.hashCode()) return "FAIL library value class reference"
    return "OK"
}
