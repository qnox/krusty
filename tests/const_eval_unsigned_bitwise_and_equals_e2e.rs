//! Differential bytecode and diagnostic checks for `const val` and body constant evaluation of
//! unsigned arithmetic/comparisons/shifts, sub-word `kotlin.experimental` & `UByte`/`UShort`
//! bitwise builtins, and `@IntrinsicConstEvaluation` `Any.equals`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/constEvalUnsignedBitwiseAndEquals.kt");

#[test]
fn unsigned_subword_bitwise_and_equals_match_kotlinc_bytecode() {
    let release = krusty::kotlin_version::environment_release();
    let settings = krusty::language_settings::LanguageSettings::for_release(
        release,
        krusty::language_version::LanguageVersion::default_for(release),
        None,
        &[krusty::features::FeatureSetting {
            feature: "IntrinsicConstEvaluation".to_owned(),
            enabled: true,
        }],
    )
    .expect("IntrinsicConstEvaluation settings");
    let report = common::classes_against_kotlinc_module_with_settings(
        &[("ConstEvalUnsignedBitwiseAndEquals.kt", SOURCE)],
        &settings,
    );
    assert_eq!(report.differences(), Vec::<String>::new());
    assert_eq!(
        common::compile_and_run_with_stdlib(SOURCE, "ConstEvalUnsignedBitwiseAndEquals").as_deref(),
        Some("OK"),
    );
}

#[test]
fn disabled_intrinsic_const_and_equals_null_match_kotlinc_diagnostics() {
    let disabled_src = r#"
import kotlin.experimental.and
import kotlin.experimental.inv

const val uPlus = 1u + 2u
const val uCmp = 1u.compareTo(2u)
const val uBit = 1u.toUByte() and 2u.toUByte()
const val expAnd = 1.toByte() and 2.toByte()
const val expInv = 1.toShort().inv()
const val eqInt = 1.equals(2)
"#;
    let disabled = common::compiler_diagnostics_with_shared_args(
        &[("DisabledConstEval.kt", disabled_src)],
        &[common::stdlib_jar()],
        &[
            "-Xrender-internal-diagnostic-names".to_owned(),
            "-XXLanguage:-IntrinsicConstEvaluation".to_owned(),
        ],
    );
    let reference = common::compiler_errors(&disabled.reference_stderr);
    let actual = format!("{}{}", disabled.krusty_stderr, disabled.krusty_stdout);
    assert_eq!(reference.len(), 6, "{}", disabled.reference_stderr);
    assert_eq!(common::compiler_errors(&actual), reference);

    let eq_null_src = "const val eqNull = 1.equals(null)\n";
    let eq_null = common::compiler_diagnostics_with_shared_args(
        &[("EqualsNullConst.kt", eq_null_src)],
        &[common::stdlib_jar()],
        &[
            "-Xrender-internal-diagnostic-names".to_owned(),
            "-XXLanguage:+IntrinsicConstEvaluation".to_owned(),
        ],
    );
    let eq_reference = common::compiler_errors(&eq_null.reference_stderr);
    let eq_actual = format!("{}{}", eq_null.krusty_stderr, eq_null.krusty_stdout);
    assert_eq!(eq_reference.len(), 1, "{}", eq_null.reference_stderr);
    assert_eq!(common::compiler_errors(&eq_actual), eq_reference);
}
