// The three `kotlin.Any` members, which Kotlin's own declaration answers by the bounds.
fun box(): String {
    if (0.0..2.0 != 0.0..2.0) return "fail equal"
    if (0.0..2.0 == 0.0..3.0) return "fail unequal"
    if ((0.0..2.0).hashCode() != (0.0..2.0).hashCode()) return "fail hashCode"
    // Every empty range equals every other, which is what makes a NaN bound compare
    // at all: NaN is equal to no number, its own self included.
    val nan = Double.NaN
    if (nan..nan != 2.0..0.0) return "fail empty"
    if ("" + (0.0..2.0) != "0.0..2.0") return "fail toString"
    // A `Float` range is never a `Double` one, whatever its bounds.
    if ((0.0f..2.0f) as Any == (0.0..2.0) as Any) return "fail widths"
    return "OK"
}
