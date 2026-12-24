fun negatedDouble(): Double {
    val nan = Double.NaN
    val minus = -Double.NaN
    return nan + minus
}
fun negatedFloat(): Float = -Float.NaN
fun box(): String = if (negatedDouble().isNaN() && negatedFloat().isNaN()) "OK" else "fail"
