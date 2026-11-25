// FILE: MyRec.java
public record MyRec(String name) {}

// FILE: R.java
public record R<T>(T value) {}

// FILE: main.kt
fun box(): String {
    val rec = MyRec("OK")
    if (rec.name() != "OK") return "fail 1"
    val generic = R("OK")
    if (generic.value != "OK") return "fail 2"
    if (run(generic::value) != "OK") return "fail 3"
    if (generic.let(R<String>::value) != "OK") return "fail 4"
    return rec.name
}
