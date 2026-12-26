use super::common;

/// A Kotlin override of a Java generic method spells the type variable argument with either
/// nullability: `Key<T?>` overrides `<T> T getUserData(Key<T>)`, whose parameter is `Key<T!>`.
#[test]
fn an_override_may_spell_a_java_type_variable_argument_nullable() {
    let key = "public class Key<T> { }";
    let holder = "public interface Holder { <T> T getUserData(Key<T> key); <T> void putUserData(Key<T> key, T value); <T> T getService(Class<T> type); }";
    let use_src = r#"
class H : Holder {
    var stored: Any? = null
    override fun <T> getUserData(key: Key<T?>): T? = null
    override fun <T> putUserData(key: Key<T?>, value: T?) { stored = value }
    override fun <T : Any?> getService(type: Class<T?>): T? = null
}

fun box(): String {
    val impl = H()
    val holder: Holder = impl
    holder.putUserData(Key<String>(), "x")
    return if (impl.stored == "x" && holder.getUserData(Key<String>()) == null) "OK" else "fail"
}
"#;
    let out = common::java_interop_box(
        "override_java_type_variable_argument",
        &[("Key.java", key), ("Holder.java", holder)],
        use_src,
    );
    assert_eq!(out, "OK");
}
