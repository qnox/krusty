//! A class's static state initializes in program order on Kotlin/Wasm from Kotlin 2.5: the statics
//! written after the `companion object` run after it, through the recorded
//! `OwnStaticsAfterCompanion` step.

use super::{focused_wasm_lane_available, WasmLane, DECLINE_PREFIX};
use crate::box_lane::{self, Lane, Outcome};
use krusty::kotlin_version::KotlinVersion;
use krusty_wasm::WasmTarget;

/// The release 2.5 behaviour is modeled for: not yet a supported reference release, so the box
/// lanes cannot select it and this program compiles under it explicitly.
const RELEASE: KotlinVersion = KotlinVersion::V2_5_0;

#[test]
fn class_statics_initialize_in_program_order_on_both_wasm_hosts_from_2_5() {
    expect_wasm_program(
        include_str!("box_regressions/companionBlockInitializationOrderFrom2_5.kt"),
        "companionBlockInitializationOrderFrom2_5",
    );
}

#[test]
fn reentrant_static_access_leaves_later_initializers_for_the_outer_activation() {
    expect_wasm_program(
        include_str!("box_regressions/interfaceBlockStorageCallsPrivateFunctions.kt"),
        "interfaceBlockStorageCallsPrivateFunctions",
    );
}

fn expect_wasm_program(source: &str, stem: &str) {
    let mut features = krusty::features::LangFeatures::for_release(
        RELEASE,
        krusty::language_version::LanguageVersion::default_for(RELEASE),
        krusty::language_version::LanguageVersion::default_for(RELEASE),
    );
    features.apply_source_directives(source);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend(source).expect("the Wasm backend options");
        let program = box_lane::compile_with_features(
            &[(stem.to_string(), source.to_string())],
            source,
            lane.test_target(),
            &backend,
            "box",
            DECLINE_PREFIX,
            &features,
        )
        .unwrap_or_else(|outcome| {
            panic!("{stem} on {}: {outcome:?}", target.name());
        });
        assert_eq!(
            lane.run_artifacts(&std::env::temp_dir(), stem, "single", source, program),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}
