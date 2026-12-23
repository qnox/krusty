//! A dependency body that constructs a class with a star-projected argument, on Native:
//! `Holder(type)` with `type: KClass<*>` against `class Holder<T : Any>(val type: KClass<T>)` is
//! one call that binds the class parameter to the capture of the star, as a function call does.

use super::run_native_against_official_producer;

const SOURCE: &str =
    include_str!("box_regressions/multimodule/DependencyBodyConstructsWithStarArgument.kt");
const STEM: &str = "DependencyBodyConstructsWithStarArgument";

#[test]
fn native_library_body_passes_a_star_projected_argument_to_a_constructor() {
    run_native_against_official_producer(SOURCE, STEM);
}
