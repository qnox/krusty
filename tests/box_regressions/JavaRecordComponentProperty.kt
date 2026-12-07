// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java record is a JVM class; its component accessor is a Java declaration.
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
    return rec.name
}
