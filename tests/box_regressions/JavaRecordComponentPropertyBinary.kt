// MODULE: m1
// FILE: Wrapper.java
public final class Wrapper {
    public record Pair(String a, String b) {}
}

// MODULE: m2(m1)
// FILE: test.kt
import Wrapper.Pair

fun box(): String {
    val pair = Pair("O", "K")
    return pair.a + pair.b
}
