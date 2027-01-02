// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a Java map takes `keySet()` from a generic superclass that is no collection,
// and that method is the map's `keys` property, over the arguments the subclass supplies.
// FILE: Base.java
import java.util.*;
public class Base<T> {
    private final T t;
    public Base(T t) { this.t = t; }
    public Set<T> keySet() { return new HashSet<>(Collections.singletonList(t)); }
    public int size() { return 1; }
}

// FILE: Mid.java
import java.util.*;
public class Mid<U> extends Base<U> {
    public Mid(U u) { super(u); }
}

// FILE: Gen.java
import java.util.*;
@SuppressWarnings("unchecked")
public class Gen<V> extends Mid<V> implements Map<V, Integer> {
    public Gen(V v) { super(v); }
    public boolean isEmpty() { return false; }
    public boolean containsKey(Object k) { return true; }
    public boolean containsValue(Object v) { return false; }
    public Integer get(Object k) { return 1; }
    public Integer put(V k, Integer v) { return null; }
    public Integer remove(Object k) { return null; }
    public void putAll(Map<? extends V, ? extends Integer> m) {}
    public void clear() {}
    public Collection<Integer> values() { return Collections.emptyList(); }
    public Set<Map.Entry<V, Integer>> entrySet() { return Collections.emptySet(); }
}

// FILE: Deep.java
import java.util.*;
@SuppressWarnings("unchecked")
public class Deep extends Mid<String> implements Map<String, Integer> {
    public Deep() { super("key"); }
    public boolean isEmpty() { return false; }
    public boolean containsKey(Object k) { return true; }
    public boolean containsValue(Object v) { return false; }
    public Integer get(Object k) { return 1; }
    public Integer put(String k, Integer v) { return null; }
    public Integer remove(Object k) { return null; }
    public void putAll(Map<? extends String, ? extends Integer> m) {}
    public void clear() {}
    public Collection<Integer> values() { return Collections.emptyList(); }
    public Set<Map.Entry<String, Integer>> entrySet() { return Collections.emptySet(); }
}

// FILE: Raw.java
import java.util.*;
@SuppressWarnings("unchecked")
public class Raw extends Base implements Map<Object, Integer> {
    public Raw() { super("key"); }
    public boolean isEmpty() { return false; }
    public boolean containsKey(Object k) { return true; }
    public boolean containsValue(Object v) { return false; }
    public Integer get(Object k) { return 1; }
    public Integer put(Object k, Integer v) { return null; }
    public Integer remove(Object k) { return null; }
    public void putAll(Map<? extends Object, ? extends Integer> m) {}
    public void clear() {}
    public Collection<Integer> values() { return Collections.emptyList(); }
    public Set<Map.Entry<Object, Integer>> entrySet() { return Collections.emptySet(); }
}

// FILE: box.kt
fun box(): String {
    val gen: Set<String> = Gen("ab").keys
    val deep: Set<String> = Deep().keys
    val raw: Set<Any?> = Raw().keys
    val lengths = gen.first().length + deep.first().length + raw.size + Deep().size
    return if (lengths == 7) "OK" else "fail: $lengths"
}
