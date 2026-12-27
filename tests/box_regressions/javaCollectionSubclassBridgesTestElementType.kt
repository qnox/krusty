// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: the bridges test Java collection classes' erased `Object` parameters.
// FILE: Pure.java
import java.util.AbstractList;

@kotlin.jvm.PurelyImplements("kotlin.collections.MutableList")
public abstract class Pure<E> extends AbstractList<E> {
    public boolean add(E value) { return true; }
}

// FILE: main.kt
class Both : Pure<String>() {
    override fun get(index: Int): String = "g"
    override val size: Int get() = 1
}

class Plain : java.util.AbstractList<String>() {
    override fun get(index: Int): String = "g"
    override val size: Int get() = 1
}

class Hash : HashSet<String>()

class Tree : java.util.LinkedList<String>()

fun box(): String {
    val rigid: MutableList<String> = Both()
    val loose: MutableList<String> = Plain()
    if (rigid.contains("g") != true) return "rigid contains"
    if (rigid.indexOf("g") != 0) return "rigid indexOf"
    if (loose.contains("g") != true) return "loose contains"
    val nulls = Plain() as java.util.AbstractList<*>
    if (nulls.contains(null)) return "null contained"
    val raw = Both() as MutableCollection<Any?>
    if (raw.contains(1)) return "foreign contained"
    val set = Hash()
    set.add("a")
    if (!set.contains("a") || (set as MutableCollection<Any?>).contains(1)) return "set"
    val list = Tree()
    list.add("x")
    if (list.indexOf("x") != 0 || (list as MutableList<Any?>).indexOf(null) != -1) return "linked"
    return "OK"
}
