// Empty lists may share their storage on Native, and a list of numbers may keep them unboxed there.
// Whatever kind of element the first write brings, and whichever write it is, every list that is
// still empty stays empty and still takes any other kind.
@Suppress("UNCHECKED_CAST")
fun box(): String {
    val ints = ArrayList<Int>()
    val longs = ArrayList<Long>()
    val strings = ArrayList<String>()
    val mixed = ArrayList<Any?>()
    val untouched = ArrayList<Any?>()

    ints.add(7)
    if (longs.size + strings.size + mixed.size + untouched.size != 0) return "an Int reached another list"
    longs.add(1L shl 40)
    strings.add("s")
    mixed.add(null)
    if (untouched.isNotEmpty() || untouched != emptyList<Any?>()) return "untouched is $untouched"
    if (ints != listOf(7) || longs != listOf(1L shl 40)) return "numbers $ints $longs"
    if (strings != listOf("s") || mixed != listOf<Any?>(null)) return "references $strings $mixed"

    // The first element arrives by an insertion, by addAll, and through a view.
    val inserted = ArrayList<Int>()
    inserted.add(0, 5)
    val filled = ArrayList<Long>()
    filled.addAll(listOf(3L, 4L, 5L, 6L, 7L))
    val viewed = ArrayList<Int>()
    viewed.subList(0, 0).add(9)
    if (inserted != listOf(5) || filled.sum() != 25L || viewed != listOf(9)) return "$inserted $filled $viewed"
    if (untouched.isNotEmpty() || ArrayList<String>().isNotEmpty()) return "an empty list has elements"

    // Numbers first and another kind after them, then empty again and a different kind first.
    val changing = ArrayList<Any?>()
    changing.add(1)
    changing.add("two")
    changing.add(3L)
    changing.add(null)
    if (changing != listOf(1, "two", 3L, null)) return "changing $changing"
    changing.clear()
    changing.add(4L)
    changing.add(5)
    if (changing != listOf<Any?>(4L, 5)) return "changed $changing"
    (ints as MutableList<Any?>).add("eight")
    if ((ints as List<Any?>) != listOf<Any?>(7, "eight")) return "widened"

    // Lists made empty, filled with alternating kinds and kept across collections.
    val many = ArrayList<MutableList<Any?>>()
    for (i in 0 until 6000) many.add(ArrayList())
    var garbage = 0L
    for (i in many.indices) {
        when (i % 4) {
            0 -> many[i].add(i)
            1 -> many[i].add(i.toLong())
            2 -> many[i].add("$i")
        }
        garbage += IntArray(256).size
    }
    if (garbage != 1536000L) return "garbage $garbage"
    for (i in many.indices) {
        val expected: List<Any?> = when (i % 4) {
            0 -> listOf(i)
            1 -> listOf(i.toLong())
            2 -> listOf("$i")
            else -> emptyList()
        }
        if (many[i] != expected) return "list $i is ${many[i]}"
    }
    untouched.add("last")
    return if (untouched == listOf<Any?>("last")) "OK" else "untouched ends as $untouched"
}
