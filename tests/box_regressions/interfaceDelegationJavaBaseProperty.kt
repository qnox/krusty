// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: Java base class implements a Kotlin interface property with flexible platform
// return type beside a Kotlin subinterface redeclaration, exercising `effective_property` and
// concrete-class dispatch tie-breaking.
// MODULE: lib
// FILE: Iface.kt
interface BaseProp {
    val name: String
    fun label(): String
}

interface Prop : BaseProp {
    var value: String
    override val name: String
    override fun label(): String
}

// MODULE: main(lib)
// FILE: BaseImpl.java
public class BaseImpl implements BaseProp {
    @Override public String getName() { return "base-name"; }
    @Override public String label() { return "base-label"; }
}

// FILE: PropImpl.java
public class PropImpl extends BaseImpl implements Prop {
    private String v = "init";
    @Override public String getValue() { return v; }
    @Override public void setValue(String v) { this.v = v; }
}

// FILE: box.kt
class Delegated : Prop by PropImpl()

fun box(): String {
    val d = Delegated()
    if (d.name != "base-name") return "fail name: ${d.name}"
    if (d.label() != "base-label") return "fail label: ${d.label()}"
    if (d.value != "init") return "fail init: ${d.value}"
    d.value = "updated"
    if (d.value != "updated") return "fail updated: ${d.value}"
    return "OK"
}
