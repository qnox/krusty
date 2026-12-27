//! A platform type `T!` is usable as `T` for member calls through an implicit receiver.
//!
//! `Collections.synchronizedList(…).apply { add("a") }` gives the `apply` lambda the receiver
//! `(Mutable)List<String!>!`. A bare `add` resolves to the member exactly as `this.add` does; the
//! implicit-receiver rung must not skip the member family because the receiver is flexible, or a
//! same-named declaration of an enclosing class takes the call.

use super::common;

const SOURCE: &str = r#"
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.util.Collections

fun keys(): KeyPair = KeyPairGenerator.getInstance("RSA").apply { initialize(1024) }.generateKeyPair()

fun size(): Int = Collections.synchronizedList(ArrayList<String>()).apply { add("a"); add(0, "b") }.size

fun box(): String {
    if (size() != 2) return "size ${size()}"
    if (keys().public.algorithm != "RSA") return "keys"
    return "OK"
}
"#;

#[test]
fn a_platform_implicit_receiver_selects_its_members() {
    common::assert_classes_identical_to_kotlinc(
        "PlatformImplicitReceiver",
        SOURCE,
        &["PlatformImplicitReceiverKt"],
    );
    common::expect_box_same_as_kotlinc(SOURCE, "PlatformImplicitReceiver");
}

const SHADOWING_JAVA: &str = "\
package jf;
import java.util.ArrayList;
import java.util.List;
public class Gen {
    public static Gen get() { return new Gen(); }
    public static String str() { return \"s\"; }
    public static List<String> list() { return new ArrayList<>(); }
    public String make() { return \"O\"; }
    public String getName() { return \"K\"; }
}
";

const SHADOWED_MEMBERS: &str = "\
import jf.Gen

class Outer {
    private fun make(): String = \"outer\"
    private val name = \"outer\"
    private val size = 100
    private fun add(value: String) = false

    fun run1() = Gen.get().run { make() }
    fun with1() = with(Gen.get()) { name }
    fun list() = Gen.list().run {
        add(\"a\")
        size
    }
}

fun box(): String {
    val o = Outer()
    val result = o.run1() + o.with1() + o.list()
    return if (result == \"OK1\") \"OK\" else result
}
";

const SHADOWED_EXTENSION: &str = "\
import jf.Gen

class Outer {
    private fun trim() = \"outer\"

    fun string() = Gen.str().run { trim() }
}

fun box(): String = if (Outer().string() == \"s\") \"OK\" else Outer().string()
";

#[test]
fn a_platform_receiver_member_wins_over_an_enclosing_class_declaration() {
    let (library, _) =
        common::javac_compile(&[("Gen.java".to_string(), SHADOWING_JAVA.to_string())], &[])
            .expect("javac compiles the Java class");
    let classes =
        common::classes_against_kotlinc_module_cp(&[("Use.kt", SHADOWED_MEMBERS)], &[library]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn a_platform_receiver_member_call_runs() {
    let java = [("Gen.java", SHADOWING_JAVA)];
    assert_eq!(
        common::java_interop_box("platform_receiver_member", &java, SHADOWED_MEMBERS),
        "OK"
    );
}

/// A platform receiver with no such member still offers its extensions on its own rung.
#[test]
fn a_platform_receiver_extension_wins_over_an_enclosing_class_declaration() {
    let java = [("Gen.java", SHADOWING_JAVA)];
    assert_eq!(
        common::java_interop_box("platform_receiver_extension", &java, SHADOWED_EXTENSION),
        "OK"
    );
}
