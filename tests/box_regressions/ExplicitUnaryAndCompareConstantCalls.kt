annotation class Ann(val order: Int, val flag: Boolean, val wide: Long)

const val NEGATED = 7.unaryMinus()
const val CHAIN = NEGATED
const val NOT = true.not()
const val INT_ORDER = 5.compareTo(3)
const val TEXT_ORDER = "ab".compareTo("c")
const val LONGER = "abc".compareTo("ab")
const val CHAR_ORDER = 'a'.compareTo('b')
const val ZEROS = (-0.0).compareTo(0.0)
const val NAN_ABOVE = Double.NaN.compareTo(1.0)
const val NAN_SAME = Double.NaN.compareTo(Double.NaN)
const val FLAG_ORDER = false.compareTo(true)
const val MIXED_FLOAT = 16777217.compareTo(16777216f)
const val MIXED_DOUBLE = 3L.compareTo(2.5)

@Ann(5.compareTo(3), true.not(), 5.unaryPlus().toLong())
class Numeric

@Ann("ab".compareTo("c"), 'a'.compareTo('b') < 0, -5L.unaryMinus())
class Text

@Ann(5.compareTo(3L), 5.compareTo(3L) > 0, CHAIN.toLong())
class Mixed

@Ann((-0.0).compareTo(0.0), Double.NaN.compareTo(1.0) > 0, 2.5f.unaryMinus().toLong())
class Floating

fun box(): String {
    if (CHAIN != -7) return "chain " + CHAIN
    if (NOT) return "not"
    if (INT_ORDER != 1) return "int " + INT_ORDER
    if (TEXT_ORDER != -2) return "text " + TEXT_ORDER
    if (LONGER != 1) return "longer " + LONGER
    if (CHAR_ORDER != -1) return "char " + CHAR_ORDER
    if (ZEROS != -1) return "zeros " + ZEROS
    if (NAN_ABOVE != 1) return "nan above " + NAN_ABOVE
    if (NAN_SAME != 0) return "nan same " + NAN_SAME
    if (FLAG_ORDER != -1) return "flag " + FLAG_ORDER
    if (MIXED_FLOAT != 0) return "mixed float " + MIXED_FLOAT
    if (MIXED_DOUBLE != 1) return "mixed double " + MIXED_DOUBLE
    return "OK"
}
