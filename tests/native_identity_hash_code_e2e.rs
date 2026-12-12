//! `kotlin.native.identityHashCode` runs on Native.
//!
//! PLATFORM-SPECIFIC: the function exists only in the Kotlin/Native standard library
//! (`@GCUnsafeCall("Kotlin_Any_hashCode")`), so the program cannot join the shared box inventory,
//! which also runs on the JVM and Wasm.

use super::common::expect_native_box;

const PROGRAM: &str = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)
import kotlin.native.identityHashCode

class Node {
    override fun toString(): String = "Node@" + identityHashCode().toString(16)
}

class Overrider {
    override fun hashCode(): Int = 7
}

fun box(): String {
    val node = Node()
    if (node.identityHashCode() != node.identityHashCode()) return "fail: unstable"
    if (!node.toString().startsWith("Node@")) return "fail: $node"
    val overrider = Overrider()
    if (overrider.identityHashCode() == 7) return "fail: virtual hashCode used"
    if (overrider.identityHashCode() != overrider.identityHashCode()) return "fail: unstable override"
    return "OK"
}
"#;

#[test]
fn identity_hash_code_is_stable_and_ignores_an_overridden_hash_code_on_native() {
    expect_native_box(PROGRAM, "IdentityHashCode", "OK");
}
