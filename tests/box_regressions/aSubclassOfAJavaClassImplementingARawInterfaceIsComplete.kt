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

// FILE: Listing.java
public interface Listing<T> {
    default java.util.List<T> all() {
        return null;
    }
}

// FILE: RawListing.java
@SuppressWarnings("rawtypes")
public class RawListing implements Listing {}

// FILE: middle.kt
open class Middle : RawReader()

// FILE: box.kt
class Leaf : Middle() {
    override fun read(value: Any?) {
        super.read(value)
    }
}

// The erased `List` an override has to refine accepts any list.
class Words : RawListing() {
    override fun all(): List<String> = listOf("OK")
}

fun box(): String {
    val leaf = Leaf()
    leaf.read(leaf.echo("OK"))
    return if (Words().all()[0] == "OK") leaf.seen as String else "fail"
}
