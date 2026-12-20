//! A Kotlin class extending a Java class from another package whose package-private method has the
//! same signature as a Kotlin interface default.
//!
//! The package-private method is not a member of the subclass for any caller outside its package,
//! so `C().describe()` selects the interface default (kotlinc emits an `ACC_BRIDGE` forwarder in
//! `C` that invokes it with `invokespecial`).

use super::common;

const BASE: &str = "package a;\n\
    public class Base {\n\
        String describe() { return \"package-private\"; }\n\
    }";

const USE: &str = r#"
package b

interface I { fun describe(): String = "default" }

class C : a.Base(), I

fun box(): String = if (C().describe() == "default") "OK" else "FAIL"
"#;

#[test]
fn interface_default_wins_over_inaccessible_package_private_java_method() {
    let jdk = common::jdk_modules();
    let stdlib = common::stdlib_jar();
    let sources = vec![("a/Base.java".to_string(), BASE.to_string())];
    let (cp, _) = common::javac_compile(&sources, &[]).expect("javac failed on the Java fixture");
    let kr = common::scratch_dir().expect("scratch filesystem unavailable");
    let classpath = [cp.clone(), stdlib.clone()];
    common::compile_to_dir(USE, "Use", &classpath, Some(jdk.as_path()), &kr).unwrap_or_else(|| {
        panic!(
            "krusty failed: {:?}",
            common::front_end_diagnostics(USE, &classpath, Some(jdk.as_path()))
        )
    });
    let main = "public class M { public static void main(String[] a) { System.out.println(b.UseKt.box()); } }";
    let m_path = kr.join("M.java");
    std::fs::write(&m_path, main).unwrap();
    let kcp = format!("{}:{}:{}", kr.display(), cp.display(), stdlib.display());
    let out = common::javac_run(&m_path.to_string_lossy(), &kcp, &kr.to_string_lossy(), "M")
        .expect("JavaRunner unavailable");
    assert_eq!(out.trim(), "OK");

    // kotlinc's forwarder in `C`: a synthetic bridge that reaches the default with `invokespecial`.
    let class_file = kr.join("b").join("C.class");
    let text = common::javap(&["-p", "-c", "-v", &class_file.to_string_lossy()])
        .expect("javap unavailable");
    assert!(
        text.contains("public java.lang.String describe();"),
        "{text}"
    );
    assert!(text.contains("ACC_PUBLIC, ACC_BRIDGE"), "{text}");
    assert!(
        text.contains("invokespecial #") && text.contains("b/I.describe"),
        "{text}"
    );
}

/// kotlinc is the oracle: `C`'s members (including the `ACC_BRIDGE` forwarder) and the
/// forwarder's instructions match what kotlinc emits for the same source.
#[test]
fn forwarder_in_the_subclass_matches_kotlinc() {
    let sources = vec![("a/Base.java".to_string(), BASE.to_string())];
    let (cp, _) = common::javac_compile(&sources, &[]).expect("javac failed on the Java fixture");
    let comparison = common::compare_with_kotlinc_plugin_jdk_cp(
        "Use",
        USE,
        "b/C",
        std::slice::from_ref(&cp),
        "1.8",
        &[],
    )
    .expect("reference kotlinc and javap are provisioned");
    assert_eq!(
        common::member_table(&comparison.krusty_bytes),
        common::member_table(&comparison.reference_bytes),
        "b/C: members"
    );
    let disassemble = |bytes: &[u8]| {
        let dir = common::scratch_dir().expect("scratch filesystem unavailable");
        let file = dir.join("C.class");
        std::fs::write(&file, bytes).expect("write class");
        let text = common::javap(&["-p", "-c", "-v", &file.to_string_lossy()]).expect("javap");
        common::method_block(&text, "public java.lang.String describe();")
    };
    assert_eq!(
        disassemble(&comparison.krusty_bytes),
        disassemble(&comparison.reference_bytes),
        "b/C: describe() instructions"
    );
}

/// An abstract package-private method of a Java base in another package stays an obligation of the
/// concrete subclass, though nothing outside its package can implement it.
#[test]
fn invisible_abstract_java_member_is_still_rejected() {
    let jdk = common::jdk_modules();
    let sources = vec![(
        "base/Base.java".to_string(),
        "package base;\n\
         public abstract class Base {\n\
             abstract void packagePrivateFoo();\n\
         }"
        .to_string(),
    )];
    let (cp, _) = common::javac_compile(&sources, &[]).expect("javac failed on the Java fixture");
    let src = "package impl\nimport base.*\n\nclass Impl : Base()\n";
    let classpath = [cp, common::stdlib_jar()];
    let diagnostics = common::front_end_diagnostics(src, &classpath, Some(jdk.as_path()));
    assert_eq!(
        diagnostics,
        vec!["class 'Impl' is not abstract and does not implement abstract base class member:\nfun packagePrivateFoo(): Unit".to_string()]
    );
}
