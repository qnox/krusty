// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a Java set takes `size()` from a superclass that is no collection, and that
// method is the set's `size` property.
// FILE: A.java
public class A {
    public int size() { return 2; }
}

// FILE: JavaSet.java
import java.util.*;
public class JavaSet<T> extends A implements Set<T> {
    public Iterator<T> iterator() { return null; }
    public boolean isEmpty() { return false; }
    public boolean contains(Object o) { return false; }
    public Object[] toArray() { return new Object[1]; }
    public <E> E[] toArray(E[] a) { throw new RuntimeException(); }
    public boolean add(T e) { return false; }
    public boolean remove(Object o) { return false; }
    public boolean containsAll(Collection<?> c) { return false; }
    public boolean addAll(Collection<? extends T> c) { return false; }
    public boolean retainAll(Collection<?> c) { return false; }
    public boolean removeAll(Collection<?> c) { return false; }
    public void clear() {}
}

// FILE: box.kt
open class KotlinSet : JavaSet<String>()

fun box(): String {
    val set = KotlinSet()
    val direct = JavaSet<String>()
    return if (set.size == 2 && direct.size == 2) "OK" else "fail: ${set.size}"
}
