// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the factory is a Java method whose type variable is a reference. An explicit
// primitive argument is that variable's boxed platform type, so `Box.of<Int>(1)` is `Box<Int!>!`.

// FILE: Box.java
public class Box<T> {
    public final T value;

    public Box(T value) {
        this.value = value;
    }

    public static <T> Box<T> of(T value) {
        return new Box<T>(value);
    }
}

// FILE: main.kt
fun box(): String {
    val created: Box<Int?> = Box.of<Int>(1)
    val value: Int? = created.value
    if (value != 1) return "fail"
    return "OK"
}
