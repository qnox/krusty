//! A Java method's parameter names are declared, not callable.
//!
//! A `MethodParameters` entry names a Java parameter, and krusty now publishes those names as the
//! declaration's parameter identities, which a Kotlin override's bridge names its locals by. Kotlin
//! still passes no argument to a Java method by name, so the names must never reach argument
//! mapping: the reference compiler rejects `target.add(amount = 1L)` for a Java
//! `add(long amount)`, and so must krusty.

use super::common;

#[test]
fn a_java_methods_declared_parameter_name_is_not_a_named_argument() {
    let dir = common::scratch_dir().expect("scratch dir");
    let java = dir.join("Target.java");
    std::fs::write(
        &java,
        "public class Target {\n    public long add(long amount) {\n        return amount;\n    }\n}\n",
    )
    .expect("write Java source");
    let kotlin = dir.join("Use.kt");
    std::fs::write(
        &kotlin,
        "fun use(target: Target): Long = target.add(amount = 1L)\n",
    )
    .expect("write Kotlin source");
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
    // Both reject the one argument at the same place. kotlinc reports
    // NAMED_ARGUMENTS_NOT_ALLOWED for a non-Kotlin callee; krusty does not implement that diagnostic
    // yet and reports the name as unmatched, so its complete text is pinned here: the wording gap
    // is recorded, not hidden, and closing it changes this line.
    assert_eq!(
        common::ledger(&reference),
        ["Use.kt:1:44: named arguments are prohibited for non-Kotlin functions."],
    );
    assert_eq!(
        common::ledger(&krusty),
        ["Use.kt:1:44: no parameter with name 'amount' found."],
    );
}

#[test]
fn an_uncalled_inherited_java_bridge_keeps_its_declared_parameter_name() {
    let dir = common::scratch_dir().expect("Java fixture directory");
    let java = dir.join("JavaBridgeParent.java");
    std::fs::write(
        &java,
        r#"public class JavaBridgeParent implements CharSequence {
    public int length() { return 1; }
    public char charAt(int position) { return 'c'; }
    public char get(int position) { return 'g'; }
    public CharSequence subSequence(int start, int end) { return ""; }
}"#,
    )
    .expect("write Java superclass");
    let javac = common::jdk_modules()
        .ancestors()
        .nth(2)
        .expect("JDK home")
        .join("bin/javac");
    let compiled = std::process::Command::new(javac)
        .args(["--release", "8", "-parameters", "-d"])
        .arg(&dir)
        .arg(&java)
        .output()
        .expect("run javac");
    assert!(
        compiled.status.success(),
        "javac rejected the superclass:\n{}",
        String::from_utf8_lossy(&compiled.stderr),
    );

    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "ColdJavaBridge",
        "class KotlinChild : JavaBridgeParent()\n",
        "KotlinChild",
        &[dir],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Kotlin subclass");
    let bridge =
        krusty::jvm::classreader::read_method_code(&compared.reference_bytes, "get", "(I)C")
            .expect("kotlinc emits the inherited get bridge");
    assert_eq!(
        bridge
            .locals
            .iter()
            .map(|local| local.name.as_str())
            .collect::<Vec<_>>(),
        ["this", "position"],
    );
    assert!(
        compared.reference_bytes == compared.krusty_bytes,
        "{}",
        common::exact_class_difference(
            "KotlinChild",
            &compared.reference_bytes,
            &compared.krusty_bytes,
        ),
    );
}
