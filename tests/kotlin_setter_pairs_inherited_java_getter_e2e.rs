use super::common;

/// A Kotlin subclass that declares `fun setLoader(...)` beside the Java getter `getLoader()` it
/// inherits makes `loader` a `var` on that class, as kotlinc's synthetic-property scope pairs the
/// getter with the setter of the receiver's whole scope.
#[test]
fn a_kotlin_setter_pairs_with_an_inherited_java_getter() {
    let loader = "public interface Loader { ClassLoader getLoader(); }";
    let use_src = r#"
abstract class Base : Loader {
    private var current: ClassLoader? = null
    override fun getLoader(): ClassLoader? = current
    fun setLoader(value: ClassLoader?) { current = value }
}
class Impl : Base()

fun configure(target: Impl, value: ClassLoader) {
    target.loader = value
}

fun box(): String {
    val impl = Impl()
    configure(impl, Impl::class.java.classLoader)
    return if (impl.loader === Impl::class.java.classLoader) "OK" else "fail"
}
"#;
    let out = common::java_interop_box(
        "kotlin_setter_pairs_java_getter",
        &[("Loader.java", loader)],
        use_src,
    );
    assert_eq!(out, "OK");
}
