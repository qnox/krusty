//! Inherited collection bridges take their parameter names from a Kotlin collection interface
//! listed before a Java collection superclass, rather than falling back to generated `p0` names.

use super::common;

const SAME_MODULE_SOURCE: &str = "\
interface A : Set<String>
interface SubA : A
class B1 : A, HashSet<String>()
class B2 : HashSet<String>(), A
class FromSubA : SubA, HashSet<String>()
class DirectSet : Set<String>, HashSet<String>()

interface IList : List<String>
class L1 : IList, ArrayList<String>()

interface ICol : Collection<String>
class Col1 : ICol, ArrayList<String>()

interface IMap : Map<String, String>
class D1 : IMap, HashMap<String, String>()
class D2 : HashMap<String, String>(), IMap
";

const SAME_MODULE_CLASSES: &[&str] = &[
    "A",
    "SubA",
    "B1",
    "B2",
    "FromSubA",
    "DirectSet",
    "IList",
    "L1",
    "ICol",
    "Col1",
    "IMap",
    "D1",
    "D2",
];

#[test]
fn preceding_kotlin_collection_interfaces_name_inherited_bridge_parameters() {
    for class in SAME_MODULE_CLASSES {
        common::byte_diff_against_kotlinc_cp(
            "InheritedCollectionBridgeParamNames",
            SAME_MODULE_SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

const DEPENDENCY_LIB: &str = "\
package lib

interface KDep : Set<String>
";

const DEPENDENCY_MAIN: &str = "\
import lib.KDep

class FromKDep : KDep, HashSet<String>()
";

#[test]
fn preceding_dependency_kotlin_collection_interface_names_inherited_bridge_parameters() {
    let classes = common::classes_against_kotlinc_lib(
        "DependencyInheritedCollectionBridgeParamNames",
        &[("Lib.kt", DEPENDENCY_LIB)],
        DEPENDENCY_MAIN,
    )
    .expect("reference kotlinc is provisioned");
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
