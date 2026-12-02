// Double and Float ranges' members, rendered as Kotlin renders them: bounds, emptiness, membership,
// IEEE equality of empty and signed-zero ranges, hashCode and toString at both widths. An extreme
// bound's text is the platform's `Double.toString`, so that
// range's text is compared with the text of its own bounds.
fun render(): String {
    // The cross-width comparison is a cast of a non-null range to `Any`, kept out of the inlined
    // builder lambda.
    val f = 1.5f..2.5f
    val crossWidth = (f as Any) == (1.5..2.5)
    val extreme = 1e-5..1e10
    return buildString {
        val d = 1.0..2.0
        appendLine("$d ${d.isEmpty()} ${1.0 in d} ${2.0 in d} ${1.5 in d} ${0.5 in d} " +
            "${Double.NaN in d} ${d.hashCode()} ${d.start} ${d.endInclusive}")
        val e = 2.0..1.0
        val n = Double.NaN..1.0
        val nn = Double.NaN..Double.NaN
        appendLine("$e ${e.isEmpty()} ${e.hashCode()} $n ${n.isEmpty()} ${1.0 in n} $nn " +
            "${nn == nn} ${nn.hashCode()} ${e == n}")
        appendLine("${d == (1.0..2.0)} ${(0.0..1.0) == (-0.0..1.0)} ${(0.0..1.0).hashCode()} " +
            "${(-0.0..1.0).hashCode()} ${d == (1.0..3.0)}")
        appendLine("$f ${f.isEmpty()} ${2.0f in f} ${2.6f in f} ${f.hashCode()} " +
            "$crossWidth ${f == (1.5f..2.5f)}")
        val g = 0.1f..0.2f
        appendLine("$g ${g.hashCode()} ${(-0.0f..1.0f) == (0.0f..1.0f)} ${(1e10..1e-5).isEmpty()} " +
            "${"$extreme" == "${extreme.start}..${extreme.endInclusive}"}")
        appendLine("${(Double.NEGATIVE_INFINITY..Double.POSITIVE_INFINITY)} " +
            "${Double.MAX_VALUE in (Double.NEGATIVE_INFINITY..Double.POSITIVE_INFINITY)}")
    }
}

fun box(): String {
    val expected = "1.0..2.0 false true true true false false -32505856 1.0 2.0\n" +
        "2.0..1.0 true -1 NaN..1.0 true false NaN..NaN true -1 true\n" +
        "true true 1072693248 -1074790400 false\n" +
        "1.5..2.5 false true false -127926272 false true\n" +
        "0.1..0.2 -1172727392 true true true\n" +
        "-Infinity..Infinity true\n"
    val actual = render()
    return if (actual == expected) "OK" else "fail:\n$actual"
}
