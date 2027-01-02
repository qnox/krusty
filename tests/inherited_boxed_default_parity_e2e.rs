//! Bytecode parity against kotlinc for what a class, a value class, a sub-interface and a lambda
//! object write for an inherited default whose scalar result overrides a generic one: the default
//! returns the box, whether its interface is in the same file, in another one or in a library.
//!
//! PLATFORM-SPECIFIC: the forwarders, holders and access bridges compared here are JVM class
//! members, and the library is a class directory.

use super::common;

const DECLARATIONS: &str = "
interface Named<T> {
    fun first(): T
    val last: T
    fun plain(): Int = 1
    fun same(x: T): T = x
}

interface IntNamed : Named<Int> {
    override fun first(): Int = 7
    override val last: Int get() = 8
}

fun <T> read(named: Named<T>, x: T): String =
    \"${named.first()} ${named.last} ${named.plain()} ${named.same(x)}\"
";

const INHERITORS: &str = "
class Plain : IntNamed

interface Mid : IntNamed

open class ThroughMid : Mid

class Derived : ThroughMid() {
    override fun first(): Int = super.first() + 1
    override val last: Int get() = super.last + 1
}

enum class Entry : IntNamed { ONE }

object Single : Mid

@JvmInline
value class Wrapped(val text: String) : IntNamed

fun interface Step : Mid {
    fun go(): Int
}

fun returned(wrapped: Wrapped): Int = wrapped.first()

fun shown(wrapped: Wrapped): String = \"${wrapped.last}\"

fun box(): String {
    val wrapped = Wrapped(\"w\")
    for (named in listOf(Plain(), ThroughMid(), Entry.ONE, Single, wrapped, Step { 1 })) {
        if (read(named, 3) != \"7 8 1 3\") return \"read: \" + read(named, 3)
        if (named.first() + named.last + named.same(1) != 16) return \"direct\"
    }
    if (read(Derived(), 3) != \"8 9 1 3\") return \"derived: \" + read(Derived(), 3)
    if (returned(wrapped) + wrapped.last + wrapped.same(1) != 16) return \"wrapped\"
    if (shown(wrapped) != \"8\") return \"shown: \" + shown(wrapped)
    return \"OK\"
}
";

fn assert_identical(classes: common::ClassSets) {
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn inheritors_in_the_declaring_file_match_kotlinc_bytes() {
    let source = format!("{DECLARATIONS}{INHERITORS}");
    assert_identical(common::classes_against_kotlinc_module(&[(
        "InheritedDefaults.kt",
        &source,
    )]));
}

#[test]
fn inheritors_in_another_file_match_kotlinc_bytes() {
    let files = [
        ("Declarations.kt", DECLARATIONS),
        ("Inheritors.kt", INHERITORS),
    ];
    assert_identical(common::classes_against_kotlinc_module(&files));
    common::expect_box_ok_files_with_stdlib(&files, "InheritedDefaultsAcrossFiles");
}

/// Nothing in the inheriting file names the inherited members: the class's own bridges are what
/// needs their declared results.
#[test]
fn an_inheritor_that_reads_no_member_matches_kotlinc_bytes() {
    let files = [
        ("Declarations.kt", DECLARATIONS),
        (
            "Inheritor.kt",
            "class Unread : IntNamed\n\nfun box(): String {\n    val answers = read(Unread(), 3)\n    \
             return if (answers == \"7 8 1 3\") \"OK\" else answers\n}\n",
        ),
    ];
    assert_identical(common::classes_against_kotlinc_module(&files));
    common::expect_box_ok_files_with_stdlib(&files, "InheritedDefaultsUnread");
}

#[test]
fn inheritors_of_a_library_interface_match_kotlinc_bytes() {
    let classes = common::classes_against_kotlinc_lib(
        "Inheritors",
        &[("Declarations.kt", DECLARATIONS)],
        INHERITORS,
    )
    .expect("the reference compiler is provisioned");
    assert_identical(classes);
    assert_eq!(
        common::expect_box_run_against_ref("inherited-boxed-default", DECLARATIONS, INHERITORS)
            .as_deref(),
        Some("OK")
    );
}
