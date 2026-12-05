fun outside(x: Int): Boolean = x !in 1..10
fun outsideIndices(array: IntArray, x: Int): Boolean = x !in array.indices
fun notInside(array: IntArray, x: Int): Boolean = !(x in array.indices)

fun box(): String {
    if (!outside(0) || outside(5) || !outside(11)) return "fail range"
    val array = intArrayOf(1, 2, 3)
    if (!outsideIndices(array, -1) || outsideIndices(array, 2) || !outsideIndices(array, 3)) return "fail indices"
    if (!notInside(array, 3) || notInside(array, 0)) return "fail not"
    return "OK"
}
