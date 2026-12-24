//! `kotlin.reflect.findAssociatedObject` answers on both Kotlin/Wasm hosts from the associations
//! the module's classes declare.
//!
//! PLATFORM-SPECIFIC: `@AssociatedObjectKey` does not exist on the JVM, so this program cannot
//! join the shared `tests/box_regressions` inventory; the Wasm lanes run it here.

use super::super::{focused_wasm_lane_available, WasmLane};
use crate::box_lane::{Lane, Outcome};
use krusty_wasm::WasmTarget;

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
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        assert_eq!(
            lane.compile_and_run(
                &std::env::temp_dir(),
                stem,
                &[(format!("{stem}.kt"), PROGRAM.to_owned())],
                PROGRAM,
            ),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}
