//! A dependency body that constructs a class with a star-projected argument, on each Wasm target:
//! `Holder(type)` with `type: KClass<*>` against `class Holder<T : Any>(val type: KClass<T>)` is
//! one call that binds the class parameter to the capture of the star, as a function call does.

use super::{focused_wasm_lane_available, WasmLane};
use crate::box_lane::{Lane, Outcome};
use krusty_wasm::WasmTarget;

const SOURCE: &str =
    include_str!("box_regressions/multimodule/DependencyBodyConstructsWithStarArgument.kt");
const STEM: &str = "DependencyBodyConstructsWithStarArgument";

#[test]
fn wasm_library_body_passes_a_star_projected_argument_to_a_constructor() {
    crate::box_reference_classes::checked_box(SOURCE, STEM)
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
