//! `ReportSubclassCantCallCompanionProtectedNonStaticWithGenerics`: kotlinc 2.5 warns about a
//! protected non-static member of a generic superclass's companion, and `-progressive` makes it an
//! error. The complete output is compared with kotlinc's, by default (the warning with its
//! migration link) and under `-progressive`. Earlier releases do not have the feature.

use super::common;
use krusty::kotlin_version::{environment_release, KotlinVersion};

fn applies() -> bool {
    environment_release() >= KotlinVersion::V2_5_0
}

/// Compare located diagnostics in emission order, retaining the file, position, severity and text.
fn diagnostics(source: &str, args: &[&str]) -> Vec<String> {
    let args = args
        .iter()
        .map(|arg| (*arg).to_string())
        .collect::<Vec<_>>();
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Main.kt", source)],
        &[common::stdlib_jar()],
        &args,
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let render = |output: &str| {
        output
            .lines()
            .filter(|line| line.contains(": error: ") || line.contains(": warning: "))
            .map(|line| {
                let start = line
                    .find("Main.kt:")
                    .expect("the diagnostic names the source file");
                line[start..].trim_end().to_owned()
            })
            .collect::<Vec<_>>()
    };
    let kotlinc = render(&result.reference_stderr);
    assert_eq!(render(&krusty_output), kotlinc, "krusty\n{krusty_output}");
    assert_eq!(result.krusty_code, result.reference_code, "{krusty_output}");
    kotlinc
}

const COMPANION_PROTECTED: &str = "class LoggerDummy { fun log(message: String): String = message }
abstract class Parent<T> {
    companion object { protected val logger = LoggerDummy() }
}
class Child : Parent<String>() {
    fun doStuff(): String = logger.log(\"Hello\")
}
";

#[test]
fn a_protected_companion_member_of_a_generic_superclass_warns_until_progressive() {
    if !applies() {
        assert!(diagnostics(COMPANION_PROTECTED, &[]).is_empty());
        assert!(diagnostics(COMPANION_PROTECTED, &["-progressive"]).is_empty());
        return;
    }
    let message = "using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.";
    assert_eq!(
        diagnostics(COMPANION_PROTECTED, &[]),
        [
            format!("Main.kt:6:29: warning: {message} This will become an error in language version 2.6. See: https://youtrack.jetbrains.com/issue/KTLC-412"),
        ]
    );
    assert_eq!(
        diagnostics(COMPANION_PROTECTED, &["-progressive"]),
        [format!("Main.kt:6:29: error: {message}")]
    );
}

#[test]
fn suppressing_the_warning_keeps_the_companion_member_callable() {
    let source = COMPANION_PROTECTED.replace(
        "    fun doStuff()",
        "    @Suppress(\"SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC_WARNING\")\n    fun doStuff()",
    );
    assert!(diagnostics(&source, &[]).is_empty());
}
