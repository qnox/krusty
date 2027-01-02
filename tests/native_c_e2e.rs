//! Native's C ABI surface: Kotlin exports and provider-authenticated cinterop imports.

use super::common;

#[path = "native_c_e2e/abi.rs"]
mod abi;
#[path = "native_c_e2e/bitcode.rs"]
mod bitcode;
#[path = "native_c_e2e/cinterop_stubs.rs"]
mod cinterop_stubs;
#[path = "native_c_e2e/dependency_bodies.rs"]
mod dependency_bodies;
#[path = "native_c_e2e/dynamic_c_library.rs"]
mod dynamic_c_library;
#[path = "native_c_e2e/interop.rs"]
mod interop;
#[path = "native_c_e2e/target_c_library.rs"]
mod target_c_library;

#[path = "native_c_e2e/integer_conversion.rs"]
mod integer_conversion;
#[path = "native_c_e2e/monotonic_clock.rs"]
mod monotonic_clock;
#[path = "native_c_e2e/platform_posix.rs"]
mod platform_posix;
#[path = "native_c_e2e/wall_clock.rs"]
mod wall_clock;
