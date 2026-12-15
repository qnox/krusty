//! PLATFORM-SPECIFIC: the JVM target controls whether type tests use SwitchBootstraps.
use super::common;

const SOURCE: &str = r#"
fun classify(value: Any?): String = when (value) {
    is String -> "text"
    is Int -> "number"
    is Long -> "wide"
    null -> "absent"
    else -> "other"
}

fun overlapping(value: Any?): String = when (value) {
    is Int, is String -> "first"
    is Number -> "second"
    is CharSequence -> "third"
    else -> "other"
}

fun nullable(value: Any?): String = when (value) {
    is CharSequence? -> "text or null"
    is Int -> "number"
    null -> "duplicate"
    else -> "other"
}

fun threshold(value: Any?): String = when (value) {
    is String -> "text"
    else -> "other"
}

fun mixed(value: Any?): String = when (value) {
    is String -> "text"
    is Number -> "number"
    true -> "literal"
    else -> "other"
}

fun otherSubject(first: Any?, second: Any?): String = when {
    first is String -> "text"
    second is Int -> "number"
    else -> "other"
}

fun intrinsic(value: Any?): String = when (value) {
    is MutableList<*> -> "list"
    is Number -> "number"
    else -> "other"
}

inline fun <reified T> reified(value: Any?): String = when (value) {
    is T -> "parameter"
    is Number -> "number"
    else -> "other"
}

fun box(): String {
    if (classify(null) != "absent" || classify(7L) != "wide") return "classify"
    if (overlapping(7) != "first" || overlapping(7L) != "second") return "overlap"
    if (overlapping(StringBuilder()) != "third") return "interface"
    if (nullable(null) != "text or null" || nullable(7) != "number") return "nullable"
    return "OK"
}
"#;

#[test]
fn positive_type_tests_and_null_use_the_target_default_dispatch() {
    for target in ["17", "21", "25"] {
        common::byte_diff_against_kotlinc_cp_target(
            "JvmTypeSwitch",
            SOURCE,
            "JvmTypeSwitchKt",
            &[common::stdlib_jar()],
            Some(target),
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("JVM target {target}: {diff}"));
    }
}

#[test]
fn explicit_modes_match_kotlinc_and_preserve_first_match() {
    let dir = common::scratch_dir().expect("allocate type-switch fixture");
    let source = dir.join("JvmTypeSwitch.kt");
    std::fs::write(&source, SOURCE).expect("write fixture");
    for mode in ["inline", "indy"] {
        let reference = dir.join(format!("reference-{mode}"));
        let actual = dir.join(format!("krusty-{mode}"));
        let args = [
            "-jvm-target".to_owned(),
            "21".to_owned(),
            format!("-Xwhen-expressions={mode}"),
            source.to_string_lossy().into_owned(),
        ];
        let reference_args = ["-d".to_owned(), reference.to_string_lossy().into_owned()]
            .into_iter()
            .chain(args.iter().cloned())
            .collect::<Vec<_>>();
        let (code, stderr) =
            common::kotlinc_compile(&reference_args).expect("reference compiler is provisioned");
        assert_eq!(code, 0, "{mode}: {stderr}");
        let result = std::process::Command::new(common::krusty_binary())
            .arg("-d")
            .arg(&actual)
            .args(&args)
            .output()
            .expect("run krusty");
        assert!(
            result.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let class = "JvmTypeSwitchKt";
        let reference_bytes =
            std::fs::read(reference.join(format!("{class}.class"))).expect("read reference class");
        let actual_bytes =
            std::fs::read(actual.join(format!("{class}.class"))).expect("read krusty class");
        assert!(
            reference_bytes == actual_bytes,
            "{mode}: class differs from kotlinc"
        );
        let result = common::run_box(
            &[(class.into(), actual_bytes)],
            class,
            &[common::stdlib_jar()],
        );
        assert_eq!(result.as_deref(), Some("OK"), "{mode}");
    }
    std::fs::remove_dir_all(dir).expect("remove fixture files");
}

const WARNING_SOURCE: &str = r#"
fun describe(value: Any?): String = when (value) {
    is String -> "text"
    is Int -> "number"
    else -> "other"
}
"#;

#[test]
fn indy_mode_below_the_type_switch_target_warns_like_kotlinc() {
    let dir = common::scratch_dir().expect("allocate warning fixture");
    let source = dir.join("JvmTypeSwitchWarning.kt");
    std::fs::write(&source, WARNING_SOURCE).expect("write fixture");
    for target in ["17", "1.8"] {
        let args = [
            "-jvm-target".to_owned(),
            target.to_owned(),
            "-Xwhen-expressions=indy".to_owned(),
            source.to_string_lossy().into_owned(),
        ];
        let reference = dir.join(format!("reference-{target}"));
        let reference_args = ["-d".to_owned(), reference.to_string_lossy().into_owned()]
            .into_iter()
            .chain(args.iter().cloned())
            .collect::<Vec<_>>();
        let (code, reference_stderr) =
            common::kotlinc_compile(&reference_args).expect("reference compiler is provisioned");
        assert_eq!(code, 0, "{target}: {reference_stderr}");
        let actual = dir.join(format!("krusty-{target}"));
        let result = std::process::Command::new(common::krusty_binary())
            .arg("-d")
            .arg(&actual)
            .args(&args)
            .output()
            .expect("run krusty");
        assert!(result.status.success(), "{target}");
        // The JVM's own `Picked up` notice is not part of either compiler's output.
        let diagnostics = |text: &str| {
            text.lines()
                .filter(|line| !krusty_test_support::jvm_launcher_banner::is_launcher_banner(line))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let expected = diagnostics(&reference_stderr);
        assert_eq!(
            expected,
            format!("warning: `-Xwhen-expressions=indy` does nothing with JVM target `{target}`."),
            "{target}: reference warning"
        );
        assert_eq!(
            diagnostics(&String::from_utf8_lossy(&result.stderr)),
            expected,
            "{target}"
        );
    }
    std::fs::remove_dir_all(dir).expect("remove fixture files");
}
