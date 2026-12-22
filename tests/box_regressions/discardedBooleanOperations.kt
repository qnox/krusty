// WITH_STDLIB

enum class Color { Red, Blue }

class Probe(val id: Int) : Comparable<Probe> {
    override fun compareTo(other: Probe): Int {
        log.append("c:$id,${other.id};")
        return id.compareTo(other.id)
    }
}

val log = StringBuilder()

fun record(name: String, v: Int): Int {
    log.append("$name;")
    return v
}

fun recordBool(name: String, v: Boolean): Boolean {
    log.append("$name;")
    return v
}

fun recordLong(name: String, v: Long): Long {
    log.append("$name;")
    return v
}

fun recordDouble(name: String, v: Double): Double {
    log.append("$name;")
    return v
}

fun recordStr(name: String, v: String?): String? {
    log.append("$name;")
    return v
}

fun recordAny(name: String, v: Any?): Any? {
    log.append("$name;")
    return v
}

fun recordIntBox(name: String, v: Int?): Int? {
    log.append("$name;")
    return v
}

fun recordColor(name: String, c: Color): Color {
    log.append("$name;")
    return c
}

fun recordProbe(i: Int): Probe {
    log.append("p:$i;")
    return Probe(i)
}

inline fun runUnit(body: () -> Unit) {
    body()
}

inline fun <reified T> checkNotInstance(x: Any) {
    x !is T
}

inline fun <reified T> checkNotNullableInstance(x: Any?) {
    x !is T?
}

fun exercise(list: List<Int>, fnVal: () -> Boolean, x: Any, xn: Any?) {
    !recordBool("neg", true)
    !!recordBool("dneg", false)
    record("eq1", 1) == record("eq2", 2)
    record("eq0", 1) == 0
    0 == record("z0", 2)
    0 < record("zlt", 3)
    record("lt1", 1) < record("lt2", 2)
    recordLong("l1", 1L) == recordLong("l2", 2L)
    recordDouble("d1", 1.0) == recordDouble("d2", 2.0)
    recordDouble("d3", 1.0) != recordDouble("d4", 2.0)
    recordDouble("d5", 1.0) < recordDouble("d6", 2.0)
    recordStr("s1", "a") === recordStr("s2", "b")
    recordStr("s3", "a") !== recordStr("s4", "b")
    recordStr("n1", "a") == null
    null != recordStr("n2", null)
    recordAny("a1", "x") == recordAny("a2", "y")
    recordAny("a3", "x") != recordAny("a4", "y")
    record("po1", 1) == recordIntBox("po2", 2)
    recordIntBox("po3", 1) != record("po4", 2)
    record("pa1", 1) == recordAny("pa2", 2)
    recordAny("pa3", 1) != record("pa4", 2)
    recordColor("c1", Color.Red) == recordColor("c2", Color.Blue)
    x !is String
    xn !is String?
    checkNotInstance<String>(x)
    checkNotNullableInstance<String>(xn)
    recordBool("and1", false) && recordBool("and2", true)
    !(recordBool("nand1", true) && recordBool("nand2", false))
    !(recordBool("nor1", false) || recordBool("nor2", true))
    !fnVal()
    runUnit { record("in1", 1) in list }
    runUnit { record("nin1", 2) !in list }
    runUnit { recordProbe(2) in recordProbe(1)..recordProbe(3) }
    runUnit { recordProbe(4) !in recordProbe(1)..recordProbe(3) }
}

fun box(): String {
    exercise(listOf(1), {
        log.append("fn;")
        true
    }, "hello", null)
    val expected = "neg;dneg;eq1;eq2;eq0;z0;zlt;lt1;lt2;l1;l2;d1;d2;d3;d4;d5;d6;s1;s2;s3;s4;n1;n2;a1;a2;a3;a4;po1;po2;po3;po4;pa1;pa2;pa3;pa4;c1;c2;and1;nand1;nand2;nor1;nor2;fn;in1;nin1;p:1;p:3;p:2;c:2,1;c:2,3;p:1;p:3;p:4;c:4,1;c:4,3;"
    return if (log.toString() == expected) "OK" else "fail: $log"
}
