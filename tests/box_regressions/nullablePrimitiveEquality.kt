fun eqInt(a: Int?, b: Int?): Boolean = a == b
fun neInt(a: Int?, b: Int?): Boolean = a != b
fun eqLong(a: Long?, b: Long?): Boolean = a == b
fun neLong(a: Long?, b: Long?): Boolean = a != b
fun eqByte(a: Byte?, b: Byte?): Boolean = a == b
fun neByte(a: Byte?, b: Byte?): Boolean = a != b
fun eqShort(a: Short?, b: Short?): Boolean = a == b
fun neShort(a: Short?, b: Short?): Boolean = a != b

fun notNeNullableInt(a: Int?, b: Int): Boolean = !(a != b)
fun notEqNullableInt(a: Int?, b: Int): Boolean = !(a == b)
fun notNeBothNullableInt(a: Int?, b: Int?): Boolean = !(a != b)
fun notEqBothNullableInt(a: Int?, b: Int?): Boolean = !(a == b)
fun notRefNe(a: Any?, b: Any?): Boolean = !(a !== b)

fun zeroByteEq(nb: Byte?): Boolean = 0.toByte() == nb
fun zeroByteNe(nb: Byte?): Boolean = 0.toByte() != nb
fun zeroShortEq(ns: Short?): Boolean = 0.toShort() == ns
fun zeroShortNe(ns: Short?): Boolean = 0.toShort() != ns

fun box(): String {
    if (!eqInt(null, null) || neInt(null, null)) return "fail int null/null"
    if (eqInt(null, 1) || !neInt(null, 1)) return "fail int null/val"
    if (eqInt(1, null) || !neInt(1, null)) return "fail int val/null"
    if (!eqInt(7, 7) || neInt(7, 7)) return "fail int eq"
    if (eqInt(7, 8) || !neInt(7, 8)) return "fail int ne"

    if (!eqLong(null, null) || neLong(null, null)) return "fail long null/null"
    if (eqLong(null, 1L) || !neLong(null, 1L)) return "fail long null/val"
    if (eqLong(1L, null) || !neLong(1L, null)) return "fail long val/null"
    if (!eqLong(7L, 7L) || neLong(7L, 7L)) return "fail long eq"
    if (eqLong(7L, 8L) || !neLong(7L, 8L)) return "fail long ne"

    val b0: Byte = 0.toByte()
    val b1: Byte = 1.toByte()
    if (!eqByte(null, null) || neByte(null, null)) return "fail byte null/null"
    if (eqByte(null, b1) || !neByte(null, b1)) return "fail byte null/val"
    if (eqByte(b1, null) || !neByte(b1, null)) return "fail byte val/null"
    if (!eqByte(b1, 1.toByte()) || neByte(b1, 1.toByte())) return "fail byte eq"
    if (eqByte(b0, b1) || !neByte(b0, b1)) return "fail byte ne"

    val s0: Short = 0.toShort()
    val s1: Short = 1.toShort()
    if (!eqShort(null, null) || neShort(null, null)) return "fail short null/null"
    if (eqShort(null, s1) || !neShort(null, s1)) return "fail short null/val"
    if (eqShort(s1, null) || !neShort(s1, null)) return "fail short val/null"
    if (!eqShort(s1, 1.toShort()) || neShort(s1, 1.toShort())) return "fail short eq"
    if (eqShort(s0, s1) || !neShort(s0, s1)) return "fail short ne"

    if (!notNeNullableInt(5, 5) || notNeNullableInt(5, 6) || notNeNullableInt(null, 5)) return "fail !ne int"
    if (notEqNullableInt(5, 5) || !notEqNullableInt(5, 6) || !notEqNullableInt(null, 5)) return "fail !eq int"
    if (!notNeBothNullableInt(null, null) || notNeBothNullableInt(null, 5)) return "fail !ne null"
    if (!notNeBothNullableInt(5, 5) || notNeBothNullableInt(5, 6)) return "fail !ne vals"
    if (notEqBothNullableInt(null, null) || !notEqBothNullableInt(null, 5)) return "fail !eq null"
    if (notEqBothNullableInt(5, 5) || !notEqBothNullableInt(5, 6)) return "fail !eq vals"

    val obj1 = Any()
    val obj2 = Any()
    if (!notRefNe(null, null) || notRefNe(null, obj1) || !notRefNe(obj1, obj1) || notRefNe(obj1, obj2)) {
        return "fail !refNe"
    }

    if (!zeroByteEq(b0) || zeroByteEq(b1) || zeroByteEq(null)) return "fail zeroByteEq"
    if (zeroByteNe(b0) || !zeroByteNe(b1) || !zeroByteNe(null)) return "fail zeroByteNe"
    if (!zeroShortEq(s0) || zeroShortEq(s1) || zeroShortEq(null)) return "fail zeroShortEq"
    if (zeroShortNe(s0) || !zeroShortNe(s1) || !zeroShortNe(null)) return "fail zeroShortNe"

    return "OK"
}
