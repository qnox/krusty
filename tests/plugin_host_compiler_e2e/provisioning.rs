//! Provisions, once and in order, every jar the other tests of this binary load, so that CI fetches
//! them through its package cache before the parallel tests start and then runs those tests with
//! `KRUSTY_OFFLINE=1`: a jar missing from the cache fails a test with the host's own list of what
//! is missing instead of each test downloading it from Maven Central side by side (which answered
//! 429 to the whole suite at once). Each call below is the one the tests make, so the cache ends up
//! holding exactly what they look for. Ignored by default because it downloads.

use super::{ksp, power_assert_support, support};

#[test]
#[ignore = "downloads the pinned plugin host runtimes"]
fn every_runtime_the_suite_loads_is_provisioned() {
    let (_, env) = support::runtime();
    ksp::runtime();
    power_assert_support::power_assert(&env);
}
