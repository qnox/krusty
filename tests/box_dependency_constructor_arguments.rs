//! A dependency body that constructs a class with a star-projected argument, on each backend that
//! lowers library bodies from KLIB: `Holder(type)` with `type: KClass<*>` against
//! `class Holder<T : Any>(val type: KClass<T>)` is one call that binds the class parameter to the
//! capture of the star, as a function call does.

use super::box_lane::{Lane, Outcome};
use super::kotlin_box_native_conformance::run_native_against_official_producer;
use super::kotlin_box_wasm_conformance::{focused_wasm_lane_available, WasmLane};
use krusty_wasm::WasmTarget;

const SOURCE: &str =
    include_str!("box_regressions/multimodule/DependencyBodyConstructsWithStarArgument.kt");
const STEM: &str = "DependencyBodyConstructsWithStarArgument";

#[test]
fn native_library_body_passes_a_star_projected_argument_to_a_constructor() {
    run_native_against_official_producer(SOURCE, STEM);
}

#[test]
fn wasm_library_body_passes_a_star_projected_argument_to_a_constructor() {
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
            "a library body constructing with a star-projected argument on {}",
            target.name()
        );
    }
}
