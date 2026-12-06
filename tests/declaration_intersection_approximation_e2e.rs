//! An inferred declaration publishes its type with every intersection approximated to the
//! components' common supertype, as kotlinc's public-declaration approximation does, whatever the
//! declaration's visibility. A local variable keeps the intersection.

use super::common;

const INTERSECTIONS: &str = include_str!("fixtures/diagnostics/intersectionTypes.kt");

fn mismatch(line: u32, columns: [u32; 2], actual: &str) -> String {
    common::expected_initializer_type_mismatch("test.kt", line, columns, "String", actual)
}

#[test]
fn an_inferred_declaration_publishes_its_intersections_common_supertype() {
    let source = "\
interface Base
interface Mid : Base
interface Zed : Base
class X : Mid, Zed
class Y : Mid, Zed
fun <T> choose(first: T, second: T): T = first
val top = choose(X(), Y())
private val hidden = choose(X(), Y())
val list = listOf(X(), Y())
fun function() = choose(X(), Y())
class Holder { private val member = choose(X(), Y()); fun read() { val s: String = member } }
fun use() {
    val local = choose(X(), Y())
    val s1: String = top
    val s2: String = hidden
    val s3: String = list
    val s4: String = function()
    val s5: String = local
}
";
    let sources = [("test.kt", source)];
    common::assert_error_blocks_match_kotlinc(&sources, &[]);
    assert_eq!(
        common::reference_error_blocks(&sources, &[]),
        [
            mismatch(11, [82, 84], "Base"),
            mismatch(14, [20, 22], "Base"),
            mismatch(15, [20, 22], "Base"),
            mismatch(16, [20, 22], "List<Base>"),
            mismatch(17, [20, 22], "Base"),
            mismatch(18, [20, 22], "Mid & Zed"),
        ]
    );
}

/// The same declarations over a generic hierarchy. The published common supertype keeps its
/// applied type arguments: `Mid<String> & Zed<String>` publishes `Root<String>`.
#[test]
fn an_inferred_declaration_publishes_its_intersections_applied_common_supertype() {
    let source = "\
interface Root<T>
interface Mid<T> : Root<T>
interface Zed<T> : Root<T>
class X : Mid<String>, Zed<String>
class Y : Mid<String>, Zed<String>
fun <T> choose(first: T, second: T): T = first
val top = choose(X(), Y())
private val hidden = choose(X(), Y())
val list = listOf(X(), Y())
fun function() = choose(X(), Y())
class Holder { private val member = choose(X(), Y()); fun read() { val s: String = member } }
fun use() {
    val local = choose(X(), Y())
    val s1: String = top
    val s2: String = hidden
    val s3: String = list
    val s4: String = function()
    val s5: String = local
}
";
    let sources = [("test.kt", source)];
    common::assert_error_blocks_match_kotlinc(&sources, &[]);
    assert_eq!(
        common::reference_error_blocks(&sources, &[]),
        [
            mismatch(11, [82, 84], "Root<String>"),
            mismatch(14, [20, 22], "Root<String>"),
            mismatch(15, [20, 22], "Root<String>"),
            mismatch(16, [20, 22], "List<Root<String>>"),
            mismatch(17, [20, 22], "Root<String>"),
            mismatch(18, [20, 22], "Mid<String> & Zed<String>"),
        ]
    );
}

/// Components whose most specific shared supertypes are still several publish `Any`.
#[test]
fn an_inferred_declaration_of_several_shared_supertypes_publishes_any() {
    let source = "\
interface First
interface Second
interface Mid : First, Second
interface Zed : First, Second
class X : Mid, Zed
class Y : Mid, Zed
fun <T> choose(first: T, second: T): T = first
val top = choose(X(), Y())
fun use() { val s: String = top }
";
    let sources = [("test.kt", source)];
    common::assert_error_blocks_match_kotlinc(&sources, &[]);
    assert_eq!(
        common::reference_error_blocks(&sources, &[]),
        [mismatch(9, [27, 29], "Any")]
    );
}

#[test]
fn a_bodyless_generic_function_is_rejected_in_the_complete_intersection_program() {
    let sources = [("intersectionTypes.kt", INTERSECTIONS)];
    common::assert_error_blocks_match_kotlinc(&sources, &[]);
    assert_eq!(
        common::reference_error_blocks(&sources, &[]),
        ["intersectionTypes.kt:9:1: function 'select' must have a body."]
    );
}
