//! A library body that reaches the `external` members of classes private to its library.
//!
//! PLATFORM-SPECIFIC: `kotlin.native.runtime.GC` exists only on Native, so there is no JVM oracle.
//! `GC.lastGCInfo` is read by the standard library's own bodies, which call members of classes
//! private to the library, some of them `external` and bound to the runtime by their symbol: a call
//! edge to one has no provider to resolve to, so it is no callee of the lowered body.

use super::common::expect_native_box;

#[test]
fn reading_the_last_collection_reaches_external_members_of_private_library_classes() {
    let source = "@file:OptIn(kotlin.native.runtime.NativeRuntimeApi::class, kotlin.ExperimentalStdlibApi::class)\n\
         import kotlin.native.runtime.GC\n\
         fun box(): String {\n\
         \x20   GC.collect()\n\
         \x20   val info = GC.lastGCInfo ?: return \"FAIL: no collection recorded\"\n\
         \x20   val after = info.memoryUsageAfter.values.sumOf { it.totalObjectsSizeBytes }\n\
         \x20   return if (after >= 0) \"OK\" else \"after=\" + after\n\
         }\n";
    expect_native_box(source, "NativeGcLastInfo", "OK");
}
