import kotlin.math.max
import kotlin.math.min

fun box(): String {
    if (min(0.0, -0.0).toRawBits() != (-0.0).toRawBits()) return "min(0.0, -0.0)"
    if (min(-0.0, 0.0).toRawBits() != (-0.0).toRawBits()) return "min(-0.0, 0.0)"
    if (max(0.0, -0.0).toRawBits() != 0.0.toRawBits()) return "max(0.0, -0.0)"
    if (max(-0.0, 0.0).toRawBits() != 0.0.toRawBits()) return "max(-0.0, 0.0)"
    if (min(0.0f, -0.0f).toRawBits() != (-0.0f).toRawBits()) return "min(0.0f, -0.0f)"
    if (min(-0.0f, 0.0f).toRawBits() != (-0.0f).toRawBits()) return "min(-0.0f, 0.0f)"
    if (max(0.0f, -0.0f).toRawBits() != 0.0f.toRawBits()) return "max(0.0f, -0.0f)"
    if (max(-0.0f, 0.0f).toRawBits() != 0.0f.toRawBits()) return "max(-0.0f, 0.0f)"
    if (min(1.0, 2.0) != 1.0 || max(1.0, 2.0) != 2.0) return "ordinary"
    return "OK"
}
