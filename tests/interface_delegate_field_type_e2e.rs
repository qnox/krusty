//! The field an interface delegation stores its delegate in has the type of the delegate
//! expression, which for `if`, `when`, `try`, `?:` and `!!` is the delegated interface.
//!
//! PLATFORM-SPECIFIC: compares the JVM field declarations with kotlinc's.

use super::common;

const SOURCE: &str = "\
interface I { fun f(): String }\n\
open class Named(private val name: String) : I { override fun f() = name }\n\
class Special : Named(\"s\")\n\
var flag = true\n\
val present: Named? = Named(\"e\")\n\
class Branch : I by if (flag) Named(\"i\") else Special()\n\
class Chosen : I by when { flag -> Named(\"w\") else -> Named(\"x\") }\n\
class Defaulted : I by present ?: Named(\"x\")\n\
class Guarded : I by try { Named(\"t\") } catch (e: Exception) { Special() }\n\
class Asserted : I by present!!\n\
fun box(): String {\n\
    val answer = Branch().f() + Chosen().f() + Defaulted().f() + Guarded().f() + Asserted().f()\n\
    return if (answer == \"iwete\") \"OK\" else answer\n\
}\n";

const DELEGATING: [&str; 5] = ["Branch", "Chosen", "Defaulted", "Guarded", "Asserted"];

/// The `$$delegate_N` declarations of `class` under `directory`.
fn delegate_fields(directory: &std::path::Path, class: &str) -> Vec<String> {
    let path = directory.join(format!("{class}.class"));
    common::javap(&["-p", path.to_str().expect("UTF-8 path")])
        .expect("javap")
        .lines()
        .filter(|line| line.contains("$$delegate_"))
        .map(|line| line.trim().to_owned())
        .collect()
}

#[test]
fn a_delegate_field_has_the_type_kotlinc_gives_it() {
    let jdk = common::jdk_modules();
    let classpath = [common::stdlib_jar()];
    assert_eq!(
        common::compile_and_run_box(SOURCE, "Main", &classpath, Some(jdk.as_path())).as_deref(),
        Some("OK")
    );
    let reference = common::compile_lib_ref("interface_delegate_field_type", SOURCE)
        .expect("reference compiler unavailable");
    let ours = common::scratch_dir().expect("scratch directory");
    common::compile_to_dir(SOURCE, "Main", &classpath, Some(jdk.as_path()), &ours)
        .expect("krusty compiles the delegations");
    for class in DELEGATING {
        let expected = delegate_fields(&reference, class);
        assert_eq!(expected.len(), 1, "{class}");
        assert_eq!(delegate_fields(&ours, class), expected, "{class}");
    }
}
