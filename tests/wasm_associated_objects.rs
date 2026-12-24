//! `kotlin.reflect.findAssociatedObject` answers on both Kotlin/Wasm hosts from the associations
//! the module's classes declare.
//!
//! PLATFORM-SPECIFIC: `@AssociatedObjectKey` does not exist on the JVM, so this program cannot
//! join the shared `tests/box_regressions` inventory; the Wasm lanes run it here.

use super::{focused_wasm_lane_available, WasmLane, DECLINE_PREFIX};
use crate::box_lane::{self, Lane, Outcome};
use krusty::kotlin_version::KotlinVersion;
use krusty_wasm::WasmTarget;

const RELEASE: KotlinVersion = KotlinVersion::V2_5_0;

const PROGRAM: &str = r#"
// WITH_STDLIB
import kotlin.reflect.*

@OptIn(ExperimentalAssociatedObjects::class)
@AssociatedObjectKey
@Retention(AnnotationRetention.BINARY)
annotation class Describes(val kClass: KClass<*>)

@OptIn(ExperimentalAssociatedObjects::class)
@AssociatedObjectKey
@Retention(AnnotationRetention.BINARY)
annotation class Names(val kClass: KClass<*>)

object FirstObject
object SecondObject

@Describes(FirstObject::class)
class First

@Describes(SecondObject::class)
@Names(FirstObject::class)
class Second

interface Contract

@Names(SecondObject::class)
interface Annotated

class Plain

@OptIn(ExperimentalAssociatedObjects::class)
fun box(): String {
    if (First::class.findAssociatedObject<Describes>() !== FirstObject) return "FAIL first"
    if (Second::class.findAssociatedObject<Describes>() !== SecondObject) return "FAIL second"
    if (Second::class.findAssociatedObject<Names>() !== FirstObject) return "FAIL second names"
    if (Annotated::class.findAssociatedObject<Names>() !== SecondObject) return "FAIL interface"
    if (First::class.findAssociatedObject<Names>() != null) return "FAIL absent key"
    if (Plain::class.findAssociatedObject<Describes>() != null) return "FAIL no associations"
    if (Contract::class.findAssociatedObject<Describes>() != null) return "FAIL unannotated interface"
    return "OK"
}
"#;

#[test]
fn a_class_answers_the_object_associated_under_each_key_on_both_wasm_hosts() {
    let stem = "wasmAssociatedObjects";
    let mut features = krusty::features::LangFeatures::for_release(
        RELEASE,
        krusty::language_version::LanguageVersion::default_for(RELEASE),
        krusty::language_version::LanguageVersion::default_for(RELEASE),
    );
    features.apply_source_directives(PROGRAM);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend(PROGRAM).expect("the Wasm backend options");
        let program = box_lane::compile_with_features(
            &[(stem.to_string(), PROGRAM.to_string())],
            PROGRAM,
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
            lane.run_artifacts(&std::env::temp_dir(), stem, "single", PROGRAM, program),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}
