//! Interface delegation ignores private/package-private properties and raw JVM fields (such as
//! `ArrayList.size` / `HashMap.size`) when selecting the delegate property accessor or inherited
//! superclass override, matching `kotlinc`'s property-forwarding rules.

use super::common;

const JVM_COLLECTION_SOURCE: &str = r#"
class DelegatedCollection(items: ArrayList<String>) : Collection<String> by items

class DelegatedList(items: ArrayList<String>) : List<String> by items

class DelegatedMap(entries: HashMap<String, String>) : Map<String, String> by entries

fun box(): String {
    val list = ArrayList<String>()
    list.add("a")
    list.add("b")
    val c = DelegatedCollection(list)
    if (c.size != 2) return "fail-collection-size:${c.size}"
    val l = DelegatedList(list)
    if (l.size != 2) return "fail-list-size:${l.size}"

    val map = HashMap<String, String>()
    map["k"] = "v"
    val m = DelegatedMap(map)
    if (m.size != 1) return "fail-map-size:${m.size}"
    return "OK"
}
"#;

#[test]
fn delegated_property_skips_private_matches_kotlinc() {
    let source = include_str!("box_regressions/delegatedPropertySkipsPrivate.kt");
    let classes =
        common::classes_against_kotlinc_module(&[("DelegatedPropertySkipsPrivate.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "DelegatedPropertySkipsPrivate");
}

#[test]
fn delegated_collection_and_map_skip_java_size_fields_match_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "DelegatedCollectionAndMapSize.kt",
        JVM_COLLECTION_SOURCE,
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(JVM_COLLECTION_SOURCE, "DelegatedCollectionAndMapSize");
}
