//! A class delegating an interface forwards every abstract member the interface declares, a
//! HIDDEN-deprecated one included: kotlinc emits the forwarder and accepts the class.
use super::common;

const LIB: &str = "package lib\n\
    interface Source {\n\
    \x20   @Deprecated(\"use the Any form\", level = DeprecationLevel.HIDDEN)\n\
    \x20   fun cancel(cause: Throwable?): Boolean\n\
    \x20   fun cancel(cause: Any?): Boolean\n\
    \x20   fun name(): String\n\
    }\n\
    class Plain : Source {\n\
    \x20   override fun cancel(cause: Throwable?): Boolean = true\n\
    \x20   override fun cancel(cause: Any?): Boolean = false\n\
    \x20   override fun name(): String = \"plain\"\n\
    }\n";

#[test]
fn a_delegating_class_forwards_a_hidden_deprecated_member() {
    let main = "import lib.*\n\
        class Wrapper(private val delegate: Source = Plain()) : Source by delegate {\n\
        \x20   override fun name(): String = \"wrapped-\" + delegate.name()\n\
        }\n\
        fun box(): String {\n\
        \x20   val wrapper = Wrapper()\n\
        \x20   val hidden = Wrapper::class.java.getMethod(\"cancel\", Throwable::class.java)\n\
        \x20   if (!hidden.isSynthetic) return \"FAIL: forwarder is not synthetic\"\n\
        \x20   if (hidden.invoke(wrapper, null) != true) return \"FAIL: hidden member not forwarded\"\n\
        \x20   if (wrapper.cancel(null as Any?)) return \"FAIL: visible member\"\n\
        \x20   return if (wrapper.name() == \"wrapped-plain\") \"OK\" else \"FAIL: \" + wrapper.name()\n\
        }\n";
    assert_eq!(
        common::expect_box_run_against_kotlinc(LIB, main).as_deref(),
        Some("OK")
    );
}
