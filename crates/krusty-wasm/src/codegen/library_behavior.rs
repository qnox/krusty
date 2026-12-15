//! The kotlinc-wasm library behaviour a module's runtime reproduces, decided from the reference
//! profile its files reproduce.

use krusty::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile};

use crate::runtime::LibraryBehavior;

/// The library behaviour of a module whose files reproduce `profile`.
pub(crate) fn of(profile: ReferenceProfile) -> LibraryBehavior {
    LibraryBehavior {
        wasi_throwable_uses_simple_name: profile.has(Quirk::WasmWasiThrowableUsesSimpleName),
        string_compare_answers_only_the_sign: profile.has(Quirk::StringCompareToAnswersOnlyTheSign),
        builder_reversed_range_is_illegal_argument: profile
            .has(Quirk::StringBuilderReversedRangeIsIllegalArgument),
        bound_reference_hash_includes_bound_values: profile
            .has(Quirk::KlibBoundReferenceHashIncludesBoundValues),
        fused_conversion_ignores_reference_contexts: profile
            .has(Quirk::WasmFusedFunInterfaceReferenceIgnoresContexts),
        reuses_small_integer_boxes: profile.at_least(KotlinVersion::V2_5_0),
        safe_call_also_reboxes_primitive: profile.has(Quirk::WasmSafeCallAlsoReboxesPrimitive),
    }
}
