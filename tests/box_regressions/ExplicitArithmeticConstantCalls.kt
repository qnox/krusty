annotation class Ann(val value: Int, val wide: Long, val real: Double)

const val SUM = 5.plus(3)
const val CHAIN = SUM
const val WIDE = 7L.minus(3).times(2L).div(2L)
const val REAL = 7.5.rem(2.0)
const val LETTER = 'a'.plus(2)
const val DISTANCE = 'd'.minus('a')

@Ann(5.plus(3), 7L.minus(3).times(2L).div(2L), 7.5.rem(2.0))
class Direct

@Ann(CHAIN, SUM.rem(3).toLong(), 1.0)
class ThroughConst

fun box(): String {
    if (CHAIN != 8) return "chain " + CHAIN
    if (WIDE != 4L) return "wide " + WIDE
    if (REAL != 1.5) return "real " + REAL
    if (LETTER != 'c') return "letter " + LETTER
    if (DISTANCE != 3) return "distance " + DISTANCE
    return "OK"
}
