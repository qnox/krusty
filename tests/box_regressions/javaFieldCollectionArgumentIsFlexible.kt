// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the fields are declared by a Java class.

// FILE: Holder.java
import java.util.List;
import java.util.Map;

public class Holder {
    public Map<String, Integer> counts = new java.util.HashMap<>();
    public List<Integer> values = new java.util.ArrayList<>();
    public static Map<String, Integer> shared = new java.util.HashMap<>();
}

// FILE: box.kt
operator fun <K, V> MutableMap<K, V>.set(key: K, value: V) {
    put(key, value)
}

fun box(): String {
    val holder = Holder()
    holder.counts["a"] = 1
    holder.counts["b"] = null
    holder.values.add(null)
    holder.values[0] = 2
    Holder.shared["c"] = null
    val sum = holder.counts["a"]!! + holder.values[0]!!
    return if (sum == 3 && holder.counts.containsKey("b") && Holder.shared.containsKey("c")) "OK" else "fail"
}
