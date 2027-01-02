//! Wasm program-entry and start-time initialization conformance tests.

use krusty::backend::Entry;
use krusty_wasm::WasmTarget;

use super::box_lane::{Lane, Outcome};
use super::kotlin_box_wasm_conformance::{focused_wasm_lane_available, WasmLane};

#[path = "wasm_suspend_main.rs"]
mod suspend_main;

// PLATFORM-SPECIFIC: `@EagerInitialization` initializes its file when the program starts on
// Wasm and Native, while the JVM ignores it and initializes the file on first use, so the JVM
// result is no oracle for this program. The same file runs on Native in
// `kotlin_box_native_conformance`; the shared `fileInitialization*` regressions cover the lazy
// side on every lane.
#[test]
fn an_eager_initialization_property_initializes_its_file_at_start() {
    let stem = "wasmFileInitializationEagerProperty";
    let src = include_str!("platform_regressions/fileInitializationEagerProperty.kt");
    let (units, _) = krusty::conformance::split_files(src)
        .expect("the eager initialization fixture must have valid file directives");
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        assert_eq!(
            lane.compile_and_run(&std::env::temp_dir(), stem, &units, src),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}
