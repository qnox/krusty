// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the superclass is a Java class implementing a generic interface raw, whose
// erased method implements the interface's own.
// FILE: Reader.java
public interface Reader<T> {
    void read(T value);

    default T echo(T value) {
        return value;
    }
}

// FILE: RawReader.java
@SuppressWarnings("rawtypes")
public class RawReader implements Reader {
    public Object seen = "fail";

    public void read(Object value) {
        seen = value;
    }
}

// FILE: middle.kt
open class Middle : RawReader()

// FILE: box.kt
class Leaf : Middle() {
    override fun read(value: Any?) {
        super.read(value)
    }
}

fun box(): String {
    val leaf = Leaf()
    leaf.read(leaf.echo("OK"))
    return leaf.seen as String
}
