//! Delegated property conventions (`getValue`, `setValue`, `provideDelegate`) dispatch through the
//! receiver's concrete static classifier rather than widening inherited calls to the declaring
//! superclass or interface.

use super::common;

const SOURCE: &str = r#"import kotlin.properties.ReadOnlyProperty
import kotlin.reflect.KProperty

interface PropertyDelegate {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): Boolean = true
    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: Boolean) {}
}

open class BaseDelegate {
    private var state: String = "init"
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = state
    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: String) {
        state = value
    }
}

class ImplDelegate : PropertyDelegate
class SubDelegate : BaseDelegate()
class StdlibDelegate : ReadOnlyProperty<Any?, String> {
    override fun getValue(thisRef: Any?, property: KProperty<*>): String = "stdlib"
}

open class BaseHost {
    operator fun StringBuilder.getValue(thisRef: Any?, property: KProperty<*>): String =
        this.toString()
}

class SubHost : BaseHost() {
    val extVal: String by StringBuilder("host")
}

class Container {
    val anon: Boolean by object : PropertyDelegate {}
    var impl: Boolean by ImplDelegate()
    var sub: String by SubDelegate()
    val stdlib: String by StdlibDelegate()
}

fun local(): Boolean {
    var localProp: Boolean by object : PropertyDelegate {}
    localProp = false
    return localProp
}

fun box(): String {
    val c = Container()
    c.impl = false
    c.sub = "updated"
    if (!c.anon || !local() || c.sub != "updated" || c.stdlib != "stdlib") return "fail"
    if (SubHost().extVal != "host") return "fail ext"
    return "OK"
}
"#;

#[test]
fn delegate_convention_dispatch_matches_kotlinc() {
    for class in ["Container", "SubHost", "DelegateCallDispatchClassKt"] {
        common::assert_class_matches_kotlinc("DelegateCallDispatchClass", SOURCE, class);
    }
    common::expect_box_same_as_kotlinc(SOURCE, "DelegateCallDispatchClassRun");
}
