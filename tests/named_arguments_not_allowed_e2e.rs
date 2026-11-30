//! A callee whose parameter names are not stable takes no named argument. kotlinc reports
//! NAMED_ARGUMENTS_NOT_ALLOWED at each named argument and maps nothing further, so no unfilled
//! parameter is named beside it.

use super::common;

const JAVA: &str = "\
public class Target {
    public Target(int size) {}
    public long add(long amount) { return amount; }
    public long mix(long first, long second) { return first + second; }
    public static long of(long value) { return value; }
}
";

fn compare_with_kotlinc(kotlin_source: &str) {
    let dir = common::scratch_dir().expect("scratch dir");
    let java = dir.join("Target.java");
    std::fs::write(&java, JAVA).expect("write Java source");
    let kotlin = dir.join("Use.kt");
    std::fs::write(&kotlin, kotlin_source).expect("write Kotlin source");
    let stdlib = common::stdlib_jar().to_string_lossy().into_owned();

    let reference_out = dir.join("reference");
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (status, reference) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        stdlib.clone(),
        java.to_string_lossy().into_owned(),
        kotlin.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc available");
    assert_ne!(status, 0, "the reference compiler rejects it:\n{reference}");

    let out = std::process::Command::new(common::krusty_binary())
        .args(["-no-stdlib", "-cp", &stdlib, "-d"])
        .arg(dir.join("krusty"))
        .args([&java, &kotlin])
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(!out.status.success(), "krusty rejects it:\n{krusty}");
    let expected = common::ledger(&reference);
    assert!(
        !expected.is_empty(),
        "kotlinc reported no error:\n{reference}"
    );
    assert_eq!(
        common::ledger(&krusty),
        expected,
        "krusty:\n{krusty}\nkotlinc:\n{reference}"
    );
}

#[test]
fn a_named_argument_to_a_java_method_is_not_allowed() {
    compare_with_kotlinc("fun use(target: Target): Long = target.add(amount = 1L)\n");
}

#[test]
fn every_named_argument_of_a_java_call_is_reported() {
    compare_with_kotlinc("fun use(target: Target): Long = target.mix(first = 1L, second = 2L)\n");
}

#[test]
fn a_named_argument_after_a_positional_one_is_not_allowed() {
    compare_with_kotlinc("fun use(target: Target): Long = target.mix(1L, second = 2L)\n");
}

#[test]
fn a_named_argument_to_a_java_constructor_is_not_allowed() {
    compare_with_kotlinc("fun use(): Target = Target(size = 1)\n");
}

#[test]
fn a_named_argument_to_a_java_static_method_is_not_allowed() {
    compare_with_kotlinc("fun use(): Long = Target.of(value = 1L)\n");
}
