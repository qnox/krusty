// WITH_STDLIB

class Evens(private val below: Long) : AbstractSet<Long>() {
    var asked = ""
    override val size: Int get() = (below / 2).toInt()
    override fun contains(element: Long): Boolean {
        asked += "c$element"
        return element in 0 until below && element % 2 == 0L
    }
    override fun iterator(): Iterator<Long> = (0 until below step 2).iterator()
}

class Squares(private val below: Long) : AbstractMap<Long, String>() {
    var asked = ""
    override val entries: Set<Map.Entry<Long, String>>
        get() = (0 until below).associateWith { "s${it * it}" }.entries
    override fun containsKey(key: Long): Boolean {
        asked += "k$key"
        return key in 0 until below
    }
    override fun get(key: Long): String? {
        asked += "g$key"
        return if (key in 0 until below) "s${key * key}" else null
    }
}

val longs = listOf(0L, 1L, -1L, 7L, 4294967296L, 4294967297L, -4294967296L, Long.MAX_VALUE, Long.MIN_VALUE, 1735689600000L)

fun probes(): List<Long> = longs + longs.map { it + 2 } + listOf(4294967303L, 30064771072L)

fun setsOfLongs(): String {
    val out = StringBuilder()
    val linked = LinkedHashSet<Long>()
    val hashed = HashSet<Long>()
    val built = buildSet { for (value in longs) add(value) }
    val fixed = setOf(0L, 1L, -1L, 7L)
    val one = setOf(7L)
    val none = emptySet<Long>()
    for (value in longs) {
        linked += value
        hashed += value
    }
    for (probe in probes()) {
        out.append(if (probe in linked) 'L' else 'l')
        out.append(if (probe in hashed) 'H' else 'h')
        out.append(if (probe in built) 'B' else 'b')
        out.append(if (probe in fixed) 'F' else 'f')
        out.append(if (probe in one) 'O' else 'o')
        out.append(if (probe in none) 'N' else 'n')
        out.append(if (linked.contains(probe)) 'C' else 'c')
    }
    return out.toString()
}

fun mapsOfLongs(): String {
    val out = StringBuilder()
    val linked = LinkedHashMap<Long, String>()
    val hashed = HashMap<Long, String?>()
    val fixed = mapOf(0L to "zero", 7L to "seven")
    val none = emptyMap<Long, String>()
    for (value in longs) {
        linked[value] = "v$value"
        hashed[value] = if (value % 2 == 0L) null else "w$value"
    }
    for (probe in probes()) {
        out.append(linked[probe]).append(',')
        out.append(hashed[probe]).append(',')
        out.append(fixed[probe]).append(',')
        out.append(none[probe]).append(',')
        out.append(if (linked.containsKey(probe)) 'K' else 'k')
        out.append(if (probe in hashed) 'H' else 'h')
        out.append(if (probe in fixed) 'F' else 'f')
        out.append(if (probe in none) 'N' else 'n')
        out.append(if (probe in linked.keys) 'V' else 'v')
        out.append(linked.getValue(longs[0]))
        out.append(';')
    }
    return out.toString()
}

fun ints(): String {
    val out = StringBuilder()
    val keys = listOf(0, 1, -1, 16, 17, 1024, Int.MAX_VALUE, Int.MIN_VALUE)
    val set = keys.toSet()
    val map = keys.associateWith { "i$it" }
    val counts = mutableMapOf<Int, Int>()
    for (probe in keys + keys.map { it + 3 }) {
        out.append(if (probe in set) 'S' else 's')
        out.append(if (map.containsKey(probe)) 'K' else 'k')
        out.append(map[probe]).append(' ')
        counts[probe % 5] = (counts[probe % 5] ?: 0) + 1
    }
    for (key in -4..4) out.append(key).append('=').append(counts[key]).append(' ')
    return out.toString()
}

fun afterChanges(): String {
    val out = StringBuilder()
    val set = HashSet<Long>()
    val map = HashMap<Long, Int>()
    for (round in 0 until 3) {
        for (value in 0L until 200L) {
            set += value * 4294967297L
            map[value * 4294967297L] = round * 1000 + value.toInt()
        }
        for (value in 0L until 200L step 3) {
            set -= value * 4294967297L
            map.remove(value * 4294967297L)
        }
        var held = 0
        var total = 0
        for (value in 0L until 210L) {
            if (value * 4294967297L in set) held++
            if (map.containsKey(value * 4294967297L)) total += map[value * 4294967297L]!!
            if (value in set) held += 1000
        }
        out.append(held).append('/').append(total).append('/').append(set.size).append(' ')
    }
    return out.toString()
}

fun classesOfTheProgram(): String {
    val evens = Evens(10)
    val squares = Squares(6)
    val asSet: Set<Long> = evens
    val asMap: Map<Long, String> = squares
    val out = StringBuilder()
    for (probe in listOf(4L, 5L, 12L)) {
        out.append(probe in evens).append(probe in asSet)
        out.append(squares[probe]).append(asMap[probe])
        out.append(probe in squares).append(asMap.containsKey(probe))
    }
    return "$out ${evens.asked} ${squares.asked}"
}

@Suppress("UNCHECKED_CAST")
fun otherKeys(): String {
    val mixed: Set<Any?> = setOf(7, 7L, "7", null, 7.0, 'x')
    val texts: Set<Any?> = setOf("0", "7")
    val byAny: Map<Any?, String> = mapOf(7 to "int", 7L to "long", "7" to "string", null to "null")
    val out = StringBuilder()
    out.append(mixed.contains(null)).append(byAny[null]).append(' ')
    val longsOnly = mixed as Set<Long>
    val strings = texts as Set<Long>
    val byLong = byAny as Map<Long, String>
    for (probe in listOf(7L, 8L, 0L)) {
        out.append(probe in longsOnly).append(probe in strings)
        out.append(byLong[probe]).append(probe in byLong).append(' ')
    }
    return out.toString()
}

fun box(): String {
    setsOfLongs().let {
        val expected =
            "LHBFonCLHBFonCLHBFonCLHBFOnCLHBfonCLHBfonCLHBfonCLHBfonCLHBfonCLHBfonClhbfonclhbfoncLHBFonClhbfonclh" +
            "bfonclhbfonclhbfonclhbfonclhbfonclhbfonclhbfonclhbfonc"
        if (it != expected) return "setsOfLongs: $it"
    }
    mapsOfLongs().let {
        val expected =
            "v0,null,zero,null,KHFnVv0;v1,w1,null,null,KHfnVv0;v-1,w-1,null,null,KHfnVv0;v7,w7,seven,null,KHFnVv0" +
            ";v4294967296,null,null,null,KHfnVv0;v4294967297,w4294967297,null,null,KHfnVv0;v-4294967296,null,null" +
            ",null,KHfnVv0;v9223372036854775807,w9223372036854775807,null,null,KHfnVv0;v-9223372036854775808,null" +
            ",null,null,KHfnVv0;v1735689600000,null,null,null,KHfnVv0;null,null,null,null,khfnvv0;null,null,null," +
            "null,khfnvv0;v1,w1,null,null,KHfnVv0;null,null,null,null,khfnvv0;null,null,null,null,khfnvv0;null,nu" +
            "ll,null,null,khfnvv0;null,null,null,null,khfnvv0;null,null,null,null,khfnvv0;null,null,null,null,khf" +
            "nvv0;null,null,null,null,khfnvv0;null,null,null,null,khfnvv0;null,null,null,null,khfnvv0;"
        if (it != expected) return "mapsOfLongs: $it"
    }
    ints().let {
        val expected =
            "SKi0 SKi1 SKi-1 SKi16 SKi17 SKi1024 SKi2147483647 SKi-2147483648 sknull sknull sknull sknull sknull " +
            "sknull sknull sknull -4=null -3=1 -2=null -1=2 0=3 1=2 2=4 3=1 4=3 "
        if (it != expected) return "ints: $it"
    }
    afterChanges().let {
        val expected =
            "133/13267/133 133/146267/133 133/279267/133 "
        if (it != expected) return "afterChanges: $it"
    }
    classesOfTheProgram().let {
        val expected =
            "truetrues16s16truetruefalsefalses25s25truetruefalsefalsenullnullfalsefalse c4c4c5c5c12c12 g4g4k4k4g5" +
            "g5k5k5g12g12k12k12"
        if (it != expected) return "classesOfTheProgram: $it"
    }
    otherKeys().let {
        val expected =
            "truenull truefalselongtrue falsefalsenullfalse falsefalsenullfalse "
        if (it != expected) return "otherKeys: $it"
    }
    return "OK"
}
