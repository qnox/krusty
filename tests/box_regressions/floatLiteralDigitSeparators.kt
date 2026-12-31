const val HOUR_MILLIS = 3_600_000.0
private const val PER_MINUTE = 6_0_000.0f

fun box(): String {
    val ms = 7_200_000L
    if (HOUR_MILLIS != 3600000.0) return "const double $HOUR_MILLIS"
    if (ms / HOUR_MILLIS != 2.0) return "division ${ms / HOUR_MILLIS}"
    if (PER_MINUTE != 60000.0f) return "const float $PER_MINUTE"
    if (1_0.5 != 10.5) return "fraction ${1_0.5}"
    if (1.2_5 != 1.25) return "fraction digits ${1.2_5}"
    if (1_000.5e2 != 100050.0) return "exponent ${1_000.5e2}"
    if (2_5e-1 != 2.5) return "negative exponent ${2_5e-1}"
    if (1_000.5f != 1000.5f) return "float ${1_000.5f}"
    if (9_9f != 99.0f) return "float suffix ${9_9f}"
    return "OK"
}
