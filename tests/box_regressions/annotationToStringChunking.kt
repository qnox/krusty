annotation class SmallAnn(val a: Int, val b: String)

annotation class LargeAnn(
    val m1: Int,
    val m2: Int,
    val m3: Int,
    val m4: Int,
    val m5: Int,
    val m6: Int,
    val m7: Int,
    val m8: Int,
    val m9: Int,
    val m10: Int,
    val m11: Int,
)

fun makeSmall() = SmallAnn(1, "x").toString()
fun makeLarge() = LargeAnn(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11).toString()

fun box(): String {
    val small = makeSmall()
    if (small != "@SmallAnn(a=1, b=x)") return "small:$small"
    val large = makeLarge()
    val expectedLarge =
        "@LargeAnn(m1=1, m2=2, m3=3, m4=4, m5=5, m6=6, m7=7, m8=8, m9=9, m10=10, m11=11)"
    if (large != expectedLarge) return "large:$large"
    return "OK"
}
