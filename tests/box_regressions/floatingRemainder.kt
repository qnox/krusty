fun box(): String {
    if (5.5 % 2.0 != 1.5) return "fail1"
    if (-5.5 % 2.0 != -1.5) return "fail2"
    if (1.0 / (-4.0 % 2.0) != Double.NEGATIVE_INFINITY) return "fail3"
    if (!(1.0 % 0.0).isNaN()) return "fail4"
    if (!(Double.POSITIVE_INFINITY % 2.0).isNaN()) return "fail5"
    if (3.0 % Double.POSITIVE_INFINITY != 3.0) return "fail6"
    if (!(Double.NaN % 2.0).isNaN()) return "fail7"
    val r = 1e300 % 7.0
    if (r < 0.0 || r >= 7.0) return "fail8"
    if (5.5f % 2f != 1.5f) return "fail9"
    if (-5.5f % 2f != -1.5f) return "fail10"
    var d = 7.25
    d %= 2.0
    if (d != 1.25) return "fail11"
    var f = 7.25f
    f %= 2f
    if (f != 1.25f) return "fail12"
    return "OK"
}
