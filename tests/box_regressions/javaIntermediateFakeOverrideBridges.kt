// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: Java intermediate subclasses (`C.java`, `CG.java`) sit between sibling-file
// Kotlin base classes (`B.kt`) and Kotlin leaf subclasses (`main.kt`), exercising JVM superclass
// bridge deduplication across mixed Java/Kotlin inheritance hierarchies.
// WITH_STDLIB

// FILE: A.java
public interface A {
    String getFoo();
}

// FILE: IG.java
public interface IG<T> {
    T id(T value);
}

// FILE: B.kt
abstract class B : A {
    private val foo: Int = 1

    override fun getFoo(): String = "O"
}

open class BG : IG<String> {
    override fun id(value: String): String = value
}

// FILE: C.java
public abstract class C extends B implements A {}

// FILE: CG.java
public class CG extends BG {}

// FILE: main.kt
class D : C()

class DG : CG()

fun box(): String {
    val d = D()
    val s = DG().id("K")
    return d.foo + s
}
