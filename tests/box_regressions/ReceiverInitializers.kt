interface Bounds {
    val high: Float
    val low: Float
}

fun Float.inverted(other: Float) = object : Bounds {
    override val high: Float = this@inverted
    override val low: Float = other
}

fun box(): String {
    val bounds = 2f.inverted(1f)
    return if (bounds.high == 2f && bounds.low == 1f) "OK" else "fail"
}
