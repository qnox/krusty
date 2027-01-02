//! Expanding an inline call in place clears no type-argument mapping for JVM `InnerClasses`:
//! a `suspend inline` call expanded directly carries its checked type arguments on the frame
//! marker so `Holder$Item` receives its `InnerClasses` row in the caller just like `kotlinc`.

use super::common;

const SRC: &str = r#"
suspend inline fun <T> keepSuspend(block: suspend () -> T): T = block()

class Caller {
    suspend fun f(): Int = keepSuspend { Holder.load() }.size
}

private object Holder {
    suspend fun load(): List<Item> = emptyList()
    class Item
}
"#;

#[test]
fn suspend_inline_expansion_maps_type_argument_inner_classes() {
    common::assert_classes_identical_to_kotlinc(
        "SuspendInlineExpansionTypeArgumentInnerClasses",
        SRC,
        &["Caller"],
    );
}
