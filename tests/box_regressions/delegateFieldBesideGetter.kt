// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the delegate is a Java class declaring a field beside its getter.

// FILE: Counter.java
public class Counter implements HasSize {
    public int size = 7;

    @Override
    public int getSize() {
        return 42;
    }
}

// FILE: box.kt
interface HasSize {
    val size: Int
}

class Delegating(counter: Counter) : HasSize by counter

fun box(): String {
    val size = Delegating(Counter()).size
    return if (size == 42) "OK" else "size: $size"
}
