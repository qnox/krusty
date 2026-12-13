// A call leaving out a default declared on the overridden member keeps the override's own,
// narrower result type.
// MODULE: base
abstract class Base {
    abstract fun read(index: Int, check: Boolean = true): Any
}
abstract class Mid : Base() {
    final override fun read(index: Int, check: Boolean): String = if (check) "OK$index" else "no"
}
class Leaf : Mid()
// MODULE: user(base)
inline fun use(mid: Mid): String = mid.read(1)
fun useNoInline(mid: Mid): String = mid.read(2)
// MODULE: app(user, base)
fun box(): String {
    if (use(Leaf()) != "OK1") return "fail inline"
    if (useNoInline(Leaf()) != "OK2") return "fail"
    return "OK"
}
