// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the property is a Java bean. `getValues()` returns `List<String>` and
// `setValues` takes `List<? extends String>`, as `com.sun.jdi.ArrayReference.values` does.
// `List`'s element is covariant, so the two accessors are one `var`.

// FILE: ArrayHolder.java
import java.util.ArrayList;
import java.util.List;

public class ArrayHolder {
    private final ArrayList<String> values = new ArrayList<String>();

    public List<String> getValues() {
        return values;
    }

    public void setValues(List<? extends String> values) {
        this.values.clear();
        this.values.addAll(values);
    }
}

// FILE: box.kt
fun box(): String {
    val arr = ArrayHolder()
    val values = listOf("a", "b")
    arr.values = values.toList()
    val read = arr.values
    if (read.size != 2 || read[0] != "a" || read[1] != "b") return "$read"
    return "OK"
}
