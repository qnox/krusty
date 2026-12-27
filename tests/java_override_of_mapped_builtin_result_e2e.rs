//! A Java method that overrides a mapped Kotlin collection declaration takes that declaration's
//! whole signature, its result included: `java.util.HashMap.get(Object)` overrides `Map<K, V>.get`,
//! so `HashMap<Int, Int>[k]` is `Int?`, not the platform type `Int!` of the Java declaration.
use super::common;

const MISMATCH: &str = "return type mismatch: expected 'Int', actual 'Int?'.";

fn diagnostics(body: &str) -> Vec<String> {
    let jdk = common::jdk_modules();
    common::front_end_diagnostics(body, &[common::stdlib_jar()], Some(jdk.as_path()))
}

#[test]
fn a_hash_map_read_is_nullable() {
    let found = diagnostics("fun a(c: HashMap<Int, Int>, k: Int): Int = c[k]\n");
    assert_eq!(found, [MISMATCH]);
}

#[test]
fn a_linked_hash_map_read_is_nullable() {
    let found = diagnostics("fun a(c: LinkedHashMap<Int, Int>, k: Int): Int = c[k]\n");
    assert_eq!(found, [MISMATCH]);
}

#[test]
fn a_java_util_hash_map_read_is_nullable() {
    let found = diagnostics("fun a(c: java.util.HashMap<Int, Int>, k: Int): Int = c.get(k)\n");
    assert_eq!(found, [MISMATCH]);
}

#[test]
fn a_mutable_map_read_stays_nullable() {
    let found = diagnostics("fun a(c: MutableMap<Int, Int>, k: Int): Int = c[k]\n");
    assert_eq!(found, [MISMATCH]);
}

#[test]
fn a_nullable_read_is_accepted_where_null_is() {
    let found = diagnostics("fun a(c: HashMap<Int, Int>, k: Int): Int? = c[k]\n");
    assert_eq!(found, Vec::<String>::new());
}
