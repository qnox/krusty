//! `java.util.Hashtable.size()` realizes `Map.size` and also overrides `java.util.Dictionary.size()`.
//!
//! PLATFORM-SPECIFIC: every declaration involved is a JDK class.

use super::common;

const SUBCLASSES: &str = "\
class Settings : java.util.Properties(), Map<Any, Any>\n\
class Table : java.util.Hashtable<String, Int>(), MutableMap<String, Int>\n\
class Fixed : java.util.Properties() {\n\
    override val size: Int get() = 5\n\
}\n\
fun box(): String {\n\
    val settings = Settings()\n\
    settings.setProperty(\"a\", \"b\")\n\
    val table = Table()\n\
    table[\"a\"] = 1\n\
    table[\"b\"] = 2\n\
    val dictionary = Fixed() as Any as java.util.Dictionary<Any, Any>\n\
    if (settings.size != 1) return \"settings ${settings.size}\"\n\
    if (table.size != 2) return \"table ${table.size}\"\n\
    if (dictionary.size() != 5) return \"fixed ${dictionary.size()}\"\n\
    return \"OK\"\n\
}\n";

#[test]
fn a_hashtable_subclass_implements_dictionary_size_through_its_size_property() {
    assert_eq!(
        common::kotlinc_box_files_result(&[("Main.kt", SUBCLASSES)], "MainKt"),
        "OK"
    );
    let jdk = common::jdk_modules();
    let classpath = [common::stdlib_jar()];
    let result = common::compile_and_run_box(SUBCLASSES, "Main", &classpath, Some(jdk.as_path()));
    assert_eq!(
        result.as_deref(),
        Some("OK"),
        "{:#?}",
        common::compile_in_process_diagnostics(SUBCLASSES, "Main", &classpath, Some(jdk.as_path()))
    );
}

#[test]
fn a_hashtable_has_no_size_function() {
    let source = "\
fun sizes(table: java.util.Hashtable<String, Int>, properties: java.util.Properties) =\n\
    table.size() + properties.size()\n";
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[common::stdlib_jar()]);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));
    result.assert_identical_stderr("Hashtable.size()");
}
