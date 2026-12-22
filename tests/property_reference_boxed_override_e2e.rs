use super::common;

#[test]
fn property_reference_boxed_override_getters_match_kotlinc() {
    let source = r#"
import kotlin.reflect.KProperty

interface R<T : Comparable<T>> {
    var del: T
    var plain: T
    val custom: T
}

class Holder(var value: Int) {
    operator fun getValue(thisRef: Any?, prop: KProperty<*>): Int = value
    operator fun setValue(thisRef: Any?, prop: KProperty<*>, newValue: Int) {
        value = newValue
    }
}

open class A(start: Int) : R<Int> {
    override var del: Int by Holder(start)
    override var plain: Int = start
    override val custom: Int
        get() = plain + 1

    val aliasPlain: Int by this::plain
    val aliasDel: Int by this::del
}

class Sub(start: Int) : A(start)

fun box(): String {
    val a = A(10)
    val dUnbound = A::del
    val pUnbound = A::plain
    val cUnbound = A::custom
    val sUnbound = Sub::plain
    val dBound = a::del
    val pBound = a::plain
    val cBound = a::custom

    val initial = "${dUnbound.get(a)}:${pUnbound.get(a)}:${cUnbound.get(a)}:${sUnbound.get(Sub(5))}:${a.aliasPlain}:${a.aliasDel}"
    dUnbound.set(a, 20)
    pBound.set(30)
    val updated = "${dBound.get()}:${pBound.get()}:${cBound.get()}:${dUnbound.name}:${pBound.name}:${cUnbound.name}"
    dBound.set(40)
    if (a.del != 40 || a.plain != 30 || a.custom != 31) return "fail:$initial:$updated"
    if (initial != "10:10:11:5:10:10") return "fail:$initial"
    if (updated != "20:30:31:del:plain:custom") return "fail:$updated"
    return "OK"
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("PropertyReferenceBoxedOverride.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "PropertyReferenceBoxedOverride");
}
