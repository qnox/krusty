//! A concrete class must implement every abstract member its supertypes leave open, whether Kotlin
//! or Java declares them. The complete reports are compared with kotlinc.

use super::common;

const JAVA_CHAR_SEQUENCE: &str = "public class Text implements CharSequence {\n\
    \x20   public int length() { return 0; }\n\
    \x20   public char charAt(int index) { return 'a'; }\n\
    \x20   public CharSequence subSequence(int start, int end) { return this; }\n\
    }\n";

const JAVA_READER: &str = "public interface Reader<T> { void read(T value); }\n";

const JAVA_RAW_READER: &str = "@SuppressWarnings(\"rawtypes\")\n\
    public abstract class RawReader implements Reader {\n\
    \x20   public void read(Object value) {}\n\
    }\n";

#[test]
fn a_class_leaves_java_members_open() {
    common::assert_errors_match_kotlinc(
        &[
            ("Reader.java", JAVA_READER),
            (
                "main.kt",
                "class A : Reader<String>\n\
                 object O : Runnable\n",
            ),
        ],
        &[],
    );
}

#[test]
fn java_implementations_leave_nothing_open() {
    common::assert_errors_match_kotlinc(
        &[
            ("Text.java", JAVA_CHAR_SEQUENCE),
            ("Reader.java", JAVA_READER),
            ("RawReader.java", JAVA_RAW_READER),
            (
                "main.kt",
                "class Both : Text()\n\
                 class Inherits : RawReader()\n\
                 class Overrides : RawReader() { override fun read(value: Any?) {} }\n\
                 val rejected: Int = \"\"\n",
            ),
        ],
        &[],
    );
}

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_class_leaves_interface_members_open() {
    assert_matches_kotlinc(
        "interface I { fun f(); val p: Int }\n\
         class A : I\n\
         object O : I\n\
         class H { companion object : I }\n",
    );
}

#[test]
fn a_class_leaves_base_class_members_open() {
    assert_matches_kotlinc(
        "abstract class B { abstract fun g() }\n\
         class C : B()\n\
         abstract class D : B()\n\
         class E : D()\n",
    );
}

#[test]
fn a_class_with_some_members_implemented_reports_the_rest() {
    assert_matches_kotlinc(
        "interface I { fun f(); fun g(): Int; var v: String }\n\
         class A : I { override fun g() = 1 }\n",
    );
}

#[test]
fn delegation_implements_members_through_any_subclass() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/sourceDelegationImplementsAbstractMembers.kt"),
        "source_abstract_member_delegation",
    );
}

#[test]
fn abstract_classes_and_interfaces_owe_nothing() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/abstractClassesAndInterfacesOweNothing.kt"),
        "source_abstract_member_owes_nothing",
    );
}
