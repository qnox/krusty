// A local of an expanded inline body holds a builtin number: every comparison, sum and result the
// body computes is the one the number's own members answer, whatever the local is stored as.
class Pool(val size: Long, val weight: Double, val rank: Int, val tag: Char, val load: UInt, val on: Boolean)

inline fun <R : Comparable<R>> firstAndLast(first: () -> R, last: () -> R): String {
    val a = first()
    var b = last()
    if (a > b) b = a
    return "$a<=$b:${a.compareTo(b)}:${a == b}:${a.hashCode() == b.hashCode()}"
}

inline fun <T> twice(make: () -> T): List<T> {
    val made = make()
    return listOf(made, made)
}

fun pools(): List<Pool> = listOf(
    Pool(3L, 2.5, 7, 'c', 4u, true),
    Pool(-9L, Double.NaN, -2, 'a', 4000000000u, false),
    Pool(Long.MAX_VALUE, -0.0, 7, 'z', 0u, true),
    Pool(Long.MIN_VALUE, 0.0, Int.MIN_VALUE, 'b', 17u, false),
)

fun numbers(): String {
    val p = pools()
    return listOf(
        p.maxOfOrNull { it.size }, p.minOfOrNull { it.size }, p.maxOf { it.size }, p.minOf { it.size },
        p.maxOfOrNull { it.rank }, p.minOfOrNull { it.rank },
        p.maxOfOrNull { it.tag }, p.minOfOrNull { it.tag },
        p.maxOfOrNull { it.load }, p.minOfOrNull { it.load },
        p.maxOfOrNull { it.on }, p.minOfOrNull { it.on },
        emptyList<Pool>().maxOfOrNull { it.size },
    ).joinToString(",")
}

fun floats(): String {
    val p = pools()
    return listOf(
        p.maxOfOrNull { it.weight }, p.minOfOrNull { it.weight },
        p.drop(2).maxOfOrNull { it.weight }, p.drop(2).minOfOrNull { it.weight },
        p.drop(2).reversed().maxOfOrNull { it.weight }, p.drop(2).reversed().minOfOrNull { it.weight },
        p.maxOfOrNull { it.weight.toFloat() },
    ).joinToString(",")
}

fun compared(): String = listOf(
    firstAndLast({ 5L }, { 3L }),
    firstAndLast({ 3 }, { 5 }),
    firstAndLast({ 'x' }, { 'x' }),
    firstAndLast({ 3000000000u }, { 5u }),
    firstAndLast({ 0.0 }, { -0.0 }),
    firstAndLast({ Double.NaN }, { 1.0 }),
    firstAndLast({ "b" }, { "a" }),
).joinToString(" ")

fun kept(): String {
    val longs = twice { 70000L }
    val strings = twice { "s" + longs.size }
    val any: List<Any> = twice<Any> { 12 }
    return "${longs[0] + longs[1]} ${strings[0]}${strings[1]} ${any[0] == any[1]}"
}

// A local that is only handed on, and one already declared a number that is given a narrower one.
inline fun <T> handOn(make: () -> T, take: (T) -> Unit): T {
    val made = make()
    take(made)
    take(made)
    return made
}

inline fun widened(count: () -> Int): Long {
    val wide: Long = count().toLong()
    var most: Long = wide
    if (most < Int.MAX_VALUE) most = wide + Int.MAX_VALUE
    return most * 4
}

fun handedOn(): String {
    val seen = ArrayList<Any>()
    val long = handOn({ 5000000000L }) { seen.add(it) }
    val int = handOn({ 70000 }) { seen.add(it) }
    val sum = listOf(1, 2).sumOf { n -> n.let { it + long } }
    return "$long $int $seen $sum ${widened { Int.MAX_VALUE - 1 }} ${widened { -3 }}"
}

fun box(): String {
    val got = listOf(numbers(), floats(), compared(), kept(), handedOn()).joinToString(" | ")
    val want = "9223372036854775807,-9223372036854775808,9223372036854775807,-9223372036854775808,7,-2147483648,z,a,4000000000,0,true,false,null" +
        " | NaN,NaN,0.0,-0.0,0.0,-0.0,NaN" +
        " | 5<=5:0:true:true 3<=5:-1:false:false x<=x:0:true:true 3000000000<=3000000000:0:true:true 0.0<=0.0:0:true:true NaN<=NaN:0:true:true b<=b:0:true:true" +
        " | 140000 s2s2 true" +
        " | 5000000000 70000 [5000000000, 5000000000, 70000, 70000] 10000000003 17179869172 8589934576"
    return if (got == want) "OK" else got
}
