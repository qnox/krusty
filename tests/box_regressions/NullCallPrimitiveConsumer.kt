// TARGET_BACKEND: JVM
// WITH_STDLIB
// PLATFORM-SPECIFIC: a Java getter's `Integer` is a platform type, and a Kotlin `Int?` is that
// same wrapper. Either value stays null for a reference consumer. Passing it to an `Int`
// parameter unboxes it, and a null throws there.

// FILE: J.java
public class J {
    public static Integer getN() {
        return null;
    }
}

// FILE: box.kt
fun nullable(): Int? = null

fun primitive(n: Int): Int = n

fun box(): String {
    val fromJava: Any? = J.getN()
    if (fromJava != null) return "FAIL java reference"
    val fromKotlin: Any? = nullable()
    if (fromKotlin != null) return "FAIL kotlin reference"
    try {
        primitive(J.getN())
        return "FAIL java primitive"
    } catch (e: NullPointerException) {
    }
    return try {
        primitive(nullable() as Int).toString()
    } catch (e: NullPointerException) {
        "OK"
    }
}
