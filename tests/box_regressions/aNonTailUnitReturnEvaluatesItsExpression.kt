// Two `return`s from a `Unit` inline function each carry another inline call. The exit loop has
// no result local, and the returned call still has to run.

var even = 0
var odd = 0
inline fun f2(x: Int) {
    if (x % 2 == 0) {
        even += x
        return
    }
    odd += x
    return
}
inline fun f1(flag: Boolean, y: Int, z: Int) {
    if (flag) return f2(y)
    return f2(z)
}
fun box(): String {
    f1(true, 2, 1)
    f1(false, 2, 1)
    return if (even == 2 && odd == 1) "OK" else "even=$even odd=$odd"
}
