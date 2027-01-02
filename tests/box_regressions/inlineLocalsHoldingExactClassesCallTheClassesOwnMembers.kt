import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

// A local of an expanded inline body holds a value of a class nothing extends: every comparison
// the body makes is the one that class's own `compareTo` answers, whatever the local is stored as
// and however the member is called.
class Pool(val boot: Duration, val release: KotlinVersion, val name: String, val grade: Grade)

// A class of the program, compared by its own member.
class Grade(val points: Int) : Comparable<Grade> {
    override fun compareTo(other: Grade): Int = other.points.compareTo(points)
    override fun toString(): String = "g$points"
}

inline fun <R : Comparable<R>> span(first: () -> R, last: () -> R): String {
    val a = first()
    var b = last()
    if (a > b) b = a
    return "$a..$b:${a.compareTo(b)}:${a == b}:${a.hashCode() == b.hashCode()}"
}

fun pools(): List<Pool> = listOf(
    Pool(3.seconds, KotlinVersion(1, 9, 20), "delta", Grade(4)),
    Pool(250.milliseconds, KotlinVersion(2, 0), "alpha", Grade(9)),
    Pool(Duration.INFINITE, KotlinVersion(1, 9, 3), "omega", Grade(1)),
    Pool(-Duration.INFINITE, KotlinVersion(2, 0, 0), "beta", Grade(9)),
    Pool(Duration.ZERO, KotlinVersion(0, 1), "", Grade(5)),
)

fun durations(): String {
    val p = pools()
    return listOf(
        p.maxOfOrNull { it.boot }, p.minOfOrNull { it.boot }, p.maxOf { it.boot }, p.minOf { it.boot },
        p.drop(1).take(1).minOfOrNull { it.boot }, p.take(2).maxOfOrNull { it.boot + it.boot },
        emptyList<Pool>().minOfOrNull { it.boot },
        p.minOfOrNull { it.boot.absoluteValue }, p.sumOf { it.boot.inWholeMilliseconds.coerceIn(-9, 9) },
    ).joinToString(",")
}

fun classes(): String {
    val p = pools()
    return listOf(
        p.maxOfOrNull { it.release }, p.minOfOrNull { it.release },
        p.maxOfOrNull { it.name }, p.minOfOrNull { it.name },
        p.maxOfOrNull { it.grade }, p.minOfOrNull { it.grade },
        p.maxOf { it.name.length }, p.minOf { it.name },
    ).joinToString(",")
}

fun spans(): String = listOf(
    span({ 2.seconds }, { 1500.milliseconds }),
    span({ 1.seconds }, { 1000.milliseconds }),
    span({ KotlinVersion(1, 2, 3) }, { KotlinVersion(1, 10) }),
    span({ "b" }, { "a" }),
    span({ Grade(1) }, { Grade(2) }),
).joinToString(" ")

// The member is also called through the supertype where nothing was expanded.
fun through(a: Comparable<Duration>, b: Duration): Int = a.compareTo(b)

fun direct(): String {
    val d = 5.seconds
    val c: Comparable<Duration> = d
    return "${through(d, 4.seconds)}${c.compareTo(6.seconds)}${through(d, d)}"
}

// A value an unchecked cast let through as another type is rejected where it is read, as before.
@Suppress("UNCHECKED_CAST")
fun <T> unchecked(x: Any): T = x as T

fun attempt(block: () -> Any?): String =
    try { block().toString() } catch (e: ClassCastException) { "rejected" }

fun wronglyTyped(): String {
    val xs = listOf(1, 2, 3)
    return listOf(
        attempt { xs.maxOfOrNull { if (it == 2) unchecked<Duration>("text") else it.seconds } },
        attempt { xs.maxOfOrNull { if (it == 2) unchecked<Long>("text") else it.toLong() } },
        attempt { xs.minOfOrNull { unchecked<Duration>(7) } },
    ).joinToString(",")
}

fun box(): String {
    val got = listOf(durations(), classes(), spans(), direct(), wronglyTyped()).joinToString(" | ")
    return if (got == "Infinity,-Infinity,Infinity,-Infinity,250ms,6s,null,0s,18 | 2.0.0,0.1.0,omega,,g1,g9,5, | 2s..2s:0:true:true 1s..1s:0:true:true 1.2.3..1.10.0:-2045:false:false b..b:0:true:true g1..g1:0:true:true | 1-10 | rejected,rejected,rejected") "OK" else got
}
