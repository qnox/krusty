//! `buildList`'s result answers the same on both Kotlin/Wasm targets as on the JVM and Native.
//!
//! `tests/box_regressions/buildList.kt` claims its behaviour is kotlinc's "on every platform": the
//! built list is a `MutableList` to a type test and a cast, and a write through the cast is refused.
//! The shared regression runs under krusty on each target; this test pins what the exact
//! Kotlin/Wasm reference compiler answers for the same whole program, so the claim rests on
//! kotlinc-wasm and not on the JVM alone.

use super::{focused_wasm_lane_available, WasmLane};
use crate::box_lane::Lane;
use krusty_wasm::WasmTarget;

#[test]
fn kotlinc_wasm_answers_ok_for_the_built_list_regression() {
    let file = std::path::Path::new(krusty::toolchain::checkout_root())
        .join("tests/box_regressions/buildList.kt");
    let source = include_str!("box_regressions/buildList.kt");
    let stem = "wasmBuiltListReference";
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        assert_eq!(
            crate::box_klib_bytes::reference_answer(lane.test_target(), &file, source),
            Ok(crate::box_klib_bytes::ReferenceAnswer::Returned(
                "OK".to_string()
            )),
            "kotlinc-wasm {} no longer answers OK for buildList.kt",
            target.name()
        );
    }
}
