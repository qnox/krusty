// `0UL == n!!` keeps the literal typed `ULong`. That comparison is still two longs: `lcmp`, not
// `if_icmpne`.

fun isZeroULong(n: ULong?) = n!! == 0UL
fun isZeroULong2(n: ULong?) = 0UL == n!!
fun isNullULong(n: ULong?) = n == null
fun isNullULong2(n: ULong?) = null == n
fun box(): String {
if (isZeroULong(1UL)) return "right nonzero"
if (isZeroULong2(1UL)) return "left nonzero"
if (!isZeroULong(0UL)) return "right zero"
if (!isZeroULong2(0UL)) return "left zero"
if (1UL != 1UL) return "left one"
if (isNullULong(1UL) || isNullULong2(1UL)) return "null value"
if (!isNullULong(null) || !isNullULong2(null)) return "null"
return "OK"
}
