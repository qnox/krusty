fun d(x: Double) = x
fun f(x: Float) = x

fun box(): String {
    val nan = d(0.0 / d(0.0))
    val inf = d(1.0 / d(0.0))
    val zero = d(0.0)
    val negativeZero = d(-0.0)
    // Ordered operands that differ answer -1 or 1.
    if (d(1.0).compareTo(d(2.0)) != -1) return "1 < 2"
    if (d(2.0).compareTo(d(1.0)) != 1) return "2 > 1"
    if (d(-3.5).compareTo(d(-3.25)) != -1) return "-3.5 < -3.25"
    if (inf.compareTo(d(1.0)) != 1) return "inf > 1"
    if ((-inf).compareTo(d(1.0)) != -1) return "-inf < 1"
    // Equal and not zero is 0.
    if (d(1.5).compareTo(d(1.5)) != 0) return "1.5 == 1.5"
    if (inf.compareTo(inf) != 0) return "inf == inf"
    // The zeros are ordered by sign and equal at the same sign.
    if (zero.compareTo(negativeZero) != 1) return "0.0 > -0.0"
    if (negativeZero.compareTo(zero) != -1) return "-0.0 < 0.0"
    if (zero.compareTo(zero) != 0) return "0.0 == 0.0"
    if (negativeZero.compareTo(negativeZero) != 0) return "-0.0 == -0.0"
    // NaN is greater than everything, and equal to itself.
    if (nan.compareTo(nan) != 0) return "NaN == NaN"
    if (nan.compareTo(d(1.0)) != 1) return "NaN > 1"
    if (d(1.0).compareTo(nan) != -1) return "1 < NaN"
    if (nan.compareTo(inf) != 1) return "NaN > inf"
    if ((-inf).compareTo(nan) != -1) return "-inf < NaN"
    if (nan.compareTo(zero) != 1) return "NaN > 0.0"
    if (negativeZero.compareTo(nan) != -1) return "-0.0 < NaN"

    val fnan = f(0.0f / f(0.0f))
    val finf = f(1.0f / f(0.0f))
    val fzero = f(0.0f)
    val fnegativeZero = f(-0.0f)
    if (f(1f).compareTo(f(2f)) != -1) return "float 1 < 2"
    if (f(2f).compareTo(f(1f)) != 1) return "float 2 > 1"
    if (f(1.5f).compareTo(f(1.5f)) != 0) return "float 1.5 == 1.5"
    if (finf.compareTo(finf) != 0) return "float inf == inf"
    if (fzero.compareTo(fnegativeZero) != 1) return "float 0.0 > -0.0"
    if (fnegativeZero.compareTo(fzero) != -1) return "float -0.0 < 0.0"
    if (fzero.compareTo(fzero) != 0) return "float 0.0 == 0.0"
    if (fnegativeZero.compareTo(fnegativeZero) != 0) return "float -0.0 == -0.0"
    if (fnan.compareTo(fnan) != 0) return "float NaN == NaN"
    if (fnan.compareTo(f(1f)) != 1) return "float NaN > 1"
    if (f(1f).compareTo(fnan) != -1) return "float 1 < NaN"
    if (fnan.compareTo(finf) != 1) return "float NaN > inf"
    if ((-finf).compareTo(fnan) != -1) return "float -inf < NaN"

    // The three-way answer is kept in a variable and tested later.
    val answers = listOf(d(2.0), nan, zero, negativeZero).map { d(1.0).compareTo(it) }
    if (answers != listOf(-1, -1, 1, 1)) return "answers $answers"
    return "OK"
}
