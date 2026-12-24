fun box(): String {
    val parsedDouble = "1.5".toDouble()
    val sciDouble = "1e2".toDouble()
    val negativeDouble = "-0.25".toDouble()
    val parsedFloat = "2.5".toFloat()
    val negativeFloat = "-3.5".toFloat()
    return if (
        parsedDouble == 1.5 &&
            sciDouble == 100.0 &&
            negativeDouble == -0.25 &&
            parsedFloat == 2.5f &&
            negativeFloat == -3.5f
    ) {
        "OK"
    } else {
        "FAIL:$parsedDouble:$sciDouble:$negativeDouble:$parsedFloat:$negativeFloat"
    }
}
