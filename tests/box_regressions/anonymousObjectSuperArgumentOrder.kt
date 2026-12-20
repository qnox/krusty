var log = "fail"

open class Base(val o: String, val k: String)

open class TypedBase(val count: Int, val label: String)

open class MixedBase(val a: String, val b: Int, val c: String)

fun make(x: String, y: Int, tag: String): String {
    val first = object : Base(k = { log = "O"; x }(), o = { log += "K"; y.toString() }()) {}
    val second = object : TypedBase(label = x + log, count = y + 1) {}
    val third = object : MixedBase(c = tag + "!", a = "A", b = y + 2) {}
    return first.o + first.k + ":" + second.count + second.label + ":" + third.a + third.b + third.c
}

fun box(): String {
    val result = make("K", 1, "T")
    if (log != "OK") return "fail log=$log"
    return if (result == "1K:2KOK:A3T!") "OK" else "fail result=$result"
}
