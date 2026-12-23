fun makeIntArr(): IntArray = intArrayOf(1, 2, 3)
fun makeRefArr(): Array<String> = arrayOf("a", "b")
fun idx(): Int = 1
fun val2(): Int = 9
fun valStr(): String = "c"

fun testArrayIterator(): Int {
    val it1 = makeIntArr()
        .iterator()
    val it2 = makeRefArr()
        .iterator()
    return if (it1.hasNext() && it2.hasNext()) it1.nextInt() + it2.next().length else 0
}

fun testArraySetAndGet(): Int {
    val ints = makeIntArr()
    ints
        .set(
            idx(),
            val2()
        )
    val refs = makeRefArr()
    refs
        .set(
            idx(),
            valStr()
        )
    val x = ints
        .get(
            idx()
        )
    val n = ints
        .size
    return x + n + refs[1].length
}

fun box(): String {
    if (testArrayIterator() != 2) return "fail iter"
    if (testArraySetAndGet() != 13) return "fail set/get"
    return "OK"
}
