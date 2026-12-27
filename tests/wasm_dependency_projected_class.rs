//! PLATFORM-SPECIFIC: official Wasm KLIB production and the Wasm artifact runner. The complete
//! portable Kotlin input remains in the shared multi-module corpus.

use super::*;

#[test]
fn wasm_library_passes_a_star_projected_class_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyPassesStarProjectedClass.kt");
    let stem = "DependencyBodyPassesStarProjectedClass";
    super::super::super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the star-projected class module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library body passing a star-projected class on {}",
            target.name()
        );
    }
}
