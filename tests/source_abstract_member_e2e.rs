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

/// A Java method declares a Kotlin extension's receiver and context parameters as its leading
/// parameters, so each implements the other; a concrete Java class also implements `get` under its
/// platform name `charAt`, and a flexible generic bound admits either Kotlin spelling.
#[test]
fn java_overrides_of_kotlin_members_leave_nothing_open() {
    common::assert_errors_match_kotlinc(
        &[
            (
                "Accessors.java",
                "public interface Accessors<T> extends Base<T> {\n\
                 \x20   String getProp(T t);\n\
                 \x20   void act(T t);\n\
                 }\n",
            ),
            (
                "Named.java",
                "public class Named implements Generic {\n\
                 \x20   @Override public <T> String getName(T t) { return \"\"; }\n\
                 }\n",
            ),
            (
                "Plain.java",
                "public class Plain implements Bounded {\n\
                 \x20   @Override public <V> void touch() {}\n\
                 }\n",
            ),
            (
                "Chars.java",
                "public abstract class Chars {\n\
                 \x20   public char charAt(int index) { return 'a'; }\n\
                 \x20   public final int length() { return 1; }\n\
                 }\n",
            ),
            (
                "Text.java",
                "public class Text extends Chars implements CharSequence {\n\
                 \x20   public CharSequence subSequence(int start, int end) { return this; }\n\
                 }\n",
            ),
            (
                "Compression.java",
                "public enum Compression {\n\
                 \x20   ZIP;\n\
                 \x20   public final double name = 1.0;\n\
                 }\n",
            ),
            (
                "main.kt",
                "interface Base<B> {\n\
                 \x20   val B.prop: String\n\
                 \x20   fun B.act()\n\
                 }\n\
                 class Implements<E> : Accessors<E> {\n\
                 \x20   override val E.prop: String get() = \"\"\n\
                 \x20   override fun E.act() {}\n\
                 }\n\
                 class Admits<E> : Accessors<E> {\n\
                 \x20   override val E?.prop: String get() = \"\"\n\
                 \x20   override fun (E & Any).act() {}\n\
                 }\n\
                 interface Generic { val <T> T.name: String }\n\
                 class Accessed : Named()\n\
                 interface Bounded { fun <V : Any> touch() }\n\
                 class Widened : Plain() { override fun <V : Any?> touch() {} }\n\
                 class Sequence : Text()\n\
                 class Table : java.util.Hashtable<String, Int>() {\n\
                 \x20   override fun get(key: String) = 1\n\
                 }\n\
                 val field: Double = Compression.ZIP.name\n\
                 val rejected: Int = \"\"\n",
            ),
        ],
        &[],
    );
}

/// A Java method overrides a Kotlin property's accessor only when its class inherits that property.
/// An unrelated Java interface's method and a Kotlin property that happens to be spelled like it
/// implement neither each other.
#[test]
fn an_unrelated_java_method_and_kotlin_accessor_implement_neither_other() {
    common::assert_errors_match_kotlinc(
        &[
            (
                "Unrelated.java",
                "public interface Unrelated {\n\
                 \x20   String getProp(String receiver);\n\
                 }\n",
            ),
            (
                "Holder.java",
                "public class Holder {\n\
                 \x20   public String getProp(String receiver) { return receiver; }\n\
                 }\n",
            ),
            (
                "main.kt",
                "open class Base { val String.prop: String get() = this }\n\
                 class FromKotlin : Base(), Unrelated\n\
                 interface Declares { val String.prop: String }\n\
                 class FromJava : Holder(), Declares\n",
            ),
        ],
        &[],
    );
}
