// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: Java member parameters and java.util collection classes are JVM declarations.
// FILE: Source.java
public class Source {
    public static String missing() { return null; }
    public static String present() { return "p"; }
}

// FILE: Receiver.java
public class Receiver implements Takes {
    public String seen = "unset";
    public void take(String value) { seen = String.valueOf(value); }
}

// FILE: Pure.java
import java.util.AbstractList;

@kotlin.jvm.PurelyImplements("kotlin.collections.MutableList")
public class Pure<E> extends AbstractList<E> {
    public Object seen = "unset";
    public boolean add(E value) { seen = value; return true; }
    public E get(int index) { throw new IndexOutOfBoundsException(); }
    public int size() { return 0; }
}

// FILE: main.kt
interface Takes { fun take(value: String) }

fun javaOverridesKotlin(): String {
    val r = Receiver()
    r.take(Source.missing())
    if (r.seen != "null") return "fail 1: ${r.seen}"
    return "OK"
}

fun pureSupertype(): String {
    val p = Pure<String>()
    p.add(Source.missing())
    if (p.seen != null) return "fail 2: ${p.seen}"
    return "OK"
}

fun jdkCollections(sb: StringBuilder): String {
    val list = ArrayList<String>()
    list.add(sb.toString())
    list.add(0, sb.toString())
    val set = HashSet<String>()
    set.add(sb.toString())
    val map = HashMap<String, String>()
    map.put("a", sb.toString())
    val linked = LinkedHashMap<String, String>()
    linked.put("a", sb.toString())
    val linkedSet = LinkedHashSet<String>()
    linkedSet.add(sb.toString())
    val queue = java.util.ArrayDeque<String>()
    queue.add(sb.toString())
    val concurrent = java.util.concurrent.CopyOnWriteArrayList<String>()
    concurrent.add(sb.toString())
    return "OK"
}

fun kotlinInterfaces(sb: StringBuilder, list: MutableList<String>, set: MutableSet<String>, map: MutableMap<String, String>): String {
    list.add(sb.toString())
    set.add(sb.toString())
    map.put("a", sb.toString())
    return "OK"
}

fun box(): String {
    val first = javaOverridesKotlin()
    if (first != "OK") return first
    val second = pureSupertype()
    if (second != "OK") return second
    val sb = StringBuilder("x")
    val third = jdkCollections(sb)
    if (third != "OK") return third
    val list = ArrayList<String>()
    val set = HashSet<String>()
    val map = HashMap<String, String>()
    return kotlinInterfaces(sb, list, set, map)
}
