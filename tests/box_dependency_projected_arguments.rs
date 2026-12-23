//! Library bodies whose calls the producer types through `out` projections, on each backend that
//! lowers library bodies from KLIB: a lambda of `(KClass<*>) -> Ser<out Any>?` passed where the
//! call binds `T` to `Any`, and an extension called on a null-proven `Ser<out Any>?` whose result
//! is typed `Ser<in Nothing?>`.

use super::box_lane::{Lane, Outcome};
use super::kotlin_box_native_conformance::run_native_against_official_producer;
use super::kotlin_box_wasm_conformance::{focused_wasm_lane_available, WasmLane};
use krusty_wasm::WasmTarget;

const SOURCE: &str =
    include_str!("box_regressions/multimodule/DependencyBodyCachesProjectedSerializers.kt");
const STEM: &str = "DependencyBodyCachesProjectedSerializers";

#[test]
fn native_library_initializers_cache_projected_serializers() {
    run_native_against_official_producer(SOURCE, STEM);
}

#[test]
fn wasm_library_initializers_cache_projected_serializers() {
    super::box_reference_classes::checked_box(SOURCE, STEM)
        .expect("pinned kotlinc must run the exact module graph");
    let modules = krusty::conformance::split_modules(SOURCE).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, STEM));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), STEM, &units, SOURCE),
            Outcome::Pass,
            "library initializers over projected serializers on {}",
            target.name()
        );
    }
}
