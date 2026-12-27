//! Library bodies whose calls the producer types through `out` projections, on Native: a lambda of
//! `(KClass<*>) -> Ser<out Any>?` passed where the call binds `T` to `Any`, and an extension called
//! on a null-proven `Ser<out Any>?` whose result is typed `Ser<in Nothing?>`.

use super::run_native_against_official_producer;

const SOURCE: &str =
    include_str!("box_regressions/multimodule/DependencyBodyCachesProjectedSerializers.kt");
const STEM: &str = "DependencyBodyCachesProjectedSerializers";

#[test]
fn native_library_initializers_cache_projected_serializers() {
    run_native_against_official_producer(SOURCE, STEM);
}
