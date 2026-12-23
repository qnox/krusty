const val ONE = 1

private class CustomList(private val items: Array<String>) : AbstractList<String>() {
    override val size: Int get() = items.size
    override fun get(index: Int): String = items[index]
}

private class CustomSize(val size: Int)

private fun makeIntArray(): IntArray = intArrayOf(10, 20, 30)

private fun sumBooleanArray(a: BooleanArray): Int {
    var acc = 0
    for (i in 0..a.size - 1) if (a[i]) acc += i + 1
    return acc
}

private fun sumByteArray(a: ByteArray): Int {
    var acc = 0
    for (i in 0..a.size - 1) acc += a[i]
    return acc
}

private fun sumShortArray(a: ShortArray): Int {
    var acc = 0
    for (i in 0..a.size - 1) acc += a[i]
    return acc
}

private fun sumCharArray(a: CharArray): Int {
    var acc = 0
    for (i in 0..a.size - 1) acc += a[i].code
    return acc
}

private fun sumIntArray(a: IntArray): Int {
    var acc = 0
    for (i in 0..a.size - 1) acc += a[i]
    return acc
}

private fun sumLongArray(a: LongArray): Long {
    var acc = 0L
    for (i in 0..a.size - 1) acc += a[i]
    return acc
}

private fun sumFloatArray(a: FloatArray): Int {
    var acc = 0
    for (i in 0..a.size - 1) acc += a[i].toInt()
    return acc
}

private fun sumDoubleArray(a: DoubleArray): Int {
    var acc = 0
    for (i in 0..a.size - 1) acc += a[i].toInt()
    return acc
}

private fun sumCollections(
    list: List<Int>,
    mutableList: MutableList<Int>,
    set: Set<Int>,
    mutableSet: MutableSet<Int>,
    map: Map<Int, Int>,
    mutableMap: MutableMap<Int, Int>,
    cs: CharSequence,
    str: String,
): Int {
    var acc = 0
    for (i in 0..list.size - 1) acc += list[i]
    for (i in 0..mutableList.size - 1) acc += mutableList[i]
    for (i in 0..set.size - 1) acc += i + 1
    for (i in 0..mutableSet.size - 1) acc += i + 1
    for (i in 0..map.size - 1) acc += map[i] ?: 0
    for (i in 0..mutableMap.size - 1) acc += mutableMap[i] ?: 0
    for (i in 0..cs.length - 1) acc += cs[i].code
    for (i in 0..str.length - 1) acc += str[i].code
    return acc
}

private fun sumFormsAndReceivers(
    a: IntArray,
    start: Int,
    longStart: Long,
): Long {
    var acc = 0L
    for (i in longStart..a.size - 1) acc += i
    for (i in start..a.size - 1) acc += a[i]
    for (i in 0.rangeTo(a.size - 1)) acc += a[i]
    for (i in (0..a.size - 1)) acc += a[i]
    for (i in 0..(a.size - 1)) acc += a[i]
    for (i in 0..a.size - ONE) acc += a[i]
    for (i in 0..a.size - (2 - 1)) acc += a[i]
    for ((idx, v) in (0..a.size - 1).withIndex()) acc += idx + v
    for (i in 0..makeIntArray().size - 1) acc += i
    var updated = intArrayOf(1, 2)
    for (i in 0..updated.size - 1) {
        acc += updated[i]
        updated = intArrayOf(10, 20, 30)
    }
    return acc
}

private fun sumNullableList(nullableList: List<Int>?): Int {
    var acc = 0
    if (nullableList != null) {
        for (i in 0..nullableList.size - 1) acc += nullableList[i]
    }
    return acc
}

private fun <T : List<Int>> sumGenericList(list: T): Int {
    var acc = 0
    for (i in 0..list.size - 1) acc += list[i]
    return acc
}

private fun <T> sumMultiBound(value: T): Int where T : List<Char>, T : CharSequence {
    var acc = 0
    for (i in 0..value.size - 1) acc += (value as List<Char>)[i].code
    for (i in 0..value.length - 1) acc += (value as CharSequence)[i].code
    return acc
}

private interface SubList : List<String>

private class SubListImpl(private val items: Array<String>) : AbstractList<String>(), SubList {
    override val size: Int get() = items.size
    override fun get(index: Int): String = items[index]
}

private fun sumSubList(x: SubList): Int {
    var acc = 0
    for (i in 0..x.size - 1) acc += x[i].length
    return acc
}

private fun <T : ArrayList<Int>> sumGenericArrayList(x: T): Int {
    var acc = 0
    for (i in 0..x.size - 1) acc += x[i]
    return acc
}

private fun IntArray.extSizeLoop(): Int {
    var acc = 0
    for (i in 0..size - 1) acc += this[i]
    return acc
}

private fun List<Int>.extListSizeLoop(): Int {
    var acc = 0
    for (i in 0..size - 1) acc += this[i]
    return acc
}

private fun String.extStringLengthLoop(): Int {
    var acc = 0
    for (i in 0..length - 1) acc += this[i].code
    return acc
}

@OptIn(kotlin.ExperimentalUnsignedTypes::class)
private fun nonOptimizedForms(
    objArray: Array<String>,
    coll: Collection<Int>,
    mutColl: MutableCollection<Int>,
    arrayList: ArrayList<Int>,
    hashMap: HashMap<Int, Int>,
    sb: StringBuilder,
    customList: CustomList,
    customSize: CustomSize,
    uIntArray: UIntArray,
    a: IntArray,
): Int {
    var acc = 0
    for (i in 0..objArray.size - 1) acc += objArray[i].length
    for (i in 0..coll.size - 1) acc += i + 1
    for (i in 0..mutColl.size - 1) acc += i + 1
    for (i in 0..arrayList.size - 1) acc += arrayList[i]
    for (i in 0..hashMap.size - 1) acc += hashMap[i] ?: 0
    for (i in 0..sb.length - 1) acc += sb[i].code
    for (i in 0..customList.size - 1) acc += customList[i].length
    for (i in 0..customSize.size - 1) acc += i + 1
    for (i in 0..uIntArray.size - 1) acc += uIntArray[i].toInt()
    for (i in 0..a.size.minus(1)) acc += a[i]
    for (i in 0..a.size + (-1)) acc += a[i]
    for (i in 0..a.size - 1.toByte()) acc += a[i]
    for (i in 0..a.size - 1.toShort()) acc += a[i]
    for (i in 0..a.size - 2) acc += a[i]
    val localOne = 1
    for (i in 0..a.size - localOne) acc += a[i]
    for (i in 0..a.size - 1 step 1) acc += a[i]
    for (i in 0..a.size - 1 step 2) acc += a[i]
    for (i in (0..a.size - 1).reversed()) acc += a[i]
    val storedRange = 0..a.size - 1
    for (i in storedRange) acc += a[i]
    return acc
}

@OptIn(kotlin.ExperimentalUnsignedTypes::class)
fun box(): String {
    val intArr = intArrayOf(1, 2, 3)
    if (sumBooleanArray(booleanArrayOf(true, false, true)) != 4) return "fail bool"
    if (sumByteArray(byteArrayOf(1, 2, 3)) != 6) return "fail byte"
    if (sumShortArray(shortArrayOf(1, 2, 3)) != 6) return "fail short"
    if (sumCharArray(charArrayOf('a', 'b')) != 195) return "fail char"
    if (sumIntArray(intArr) != 6) return "fail int"
    if (sumLongArray(longArrayOf(1L, 2L, 3L)) != 6L) return "fail long"
    if (sumFloatArray(floatArrayOf(1f, 2f, 3f)) != 6) return "fail float"
    if (sumDoubleArray(doubleArrayOf(1.0, 2.0, 3.0)) != 6) return "fail double"

    val collSum = sumCollections(
        listOf(1, 2),
        mutableListOf(3, 4),
        setOf(1, 2),
        mutableSetOf(3, 4),
        mapOf(0 to 5, 1 to 6),
        mutableMapOf(0 to 7, 1 to 8),
        "ab",
        "cd",
    )
    if (collSum != 1 + 2 + 3 + 4 + 1 + 2 + 1 + 2 + 5 + 6 + 7 + 8 + 97 + 98 + 99 + 100) {
        return "fail coll: $collSum"
    }

    val formsSum = sumFormsAndReceivers(intArr, 1, 0L)
    if (formsSum != 3L + 5L + 6L * 5 + 6L + 3L + 21L) {
        return "fail forms: $formsSum"
    }
    if (sumNullableList(listOf(10, 20)) != 30) return "fail nullableList"
    if (sumNullableList(null) != 0) return "fail nullList"
    if (sumGenericList(listOf(4, 5)) != 9) return "fail generic"
    if (sumSubList(SubListImpl(arrayOf("a", "bc"))) != 3) return "fail subList"
    if (sumGenericArrayList(arrayListOf(5, 6)) != 11) return "fail genericArrayList"
    if (intArr.extSizeLoop() != 6) return "fail ext"
    if (listOf(4, 5).extListSizeLoop() != 9) return "fail extList"
    if ("ab".extStringLengthLoop() != 195) return "fail extStr"

    val nonOptSum = nonOptimizedForms(
        arrayOf("a", "bc"),
        listOf(1, 2),
        mutableListOf(3, 4),
        arrayListOf(5, 6),
        hashMapOf(0 to 7, 1 to 8),
        StringBuilder("xy"),
        CustomList(arrayOf("p", "qq")),
        CustomSize(3),
        uintArrayOf(11u, 12u),
        intArr,
    )
    val expectedNonOpt =
        3 + 3 + 3 + 11 + 15 + (120 + 121) + 3 + 6 + 23 + (6 * 8 + 3 + 4)
    if (nonOptSum != expectedNonOpt) return "fail nonOpt: $nonOptSum"

    return "OK"
}
