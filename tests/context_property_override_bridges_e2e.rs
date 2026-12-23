//! Context-parameterized property overrides derive JVM bridges matching `kotlinc` for plain and
//! member-extension properties, both within one module and across a compiled dependency.

use super::common;

const SAME_MODULE_SRC: &str = "// LANGUAGE: +ContextParameters\n\
    abstract class Base<T, R, V> {\n\
    \x20   context(_: T)\n\
    \x20   abstract val plainVal: Int?\n\
    \n\
    \x20   context(c: T)\n\
    \x20   abstract var plainVar: V\n\
    \n\
    \x20   context(_: T)\n\
    \x20   abstract val R.extVal: Int?\n\
    \n\
    \x20   context(ctx: T)\n\
    \x20   abstract var R.extVar: V\n\
    \n\
    \x20   context(_: T)\n\
    \x20   abstract var String.sameExtVar: Int\n\
    }\n\
    \n\
    class Child : Base<String, CharSequence, Int>() {\n\
    \x20   private var plainBacking: Int = 2\n\
    \x20   private var extBacking: Int = 4\n\
    \x20   private var sameBacking: Int = 5\n\
    \n\
    \x20   context(_: String)\n\
    \x20   override val plainVal: Int?\n\
    \x20       get() = 1\n\
    \n\
    \x20   context(c: String)\n\
    \x20   override var plainVar: Int\n\
    \x20       get() = plainBacking\n\
    \x20       set(v) {\n\
    \x20           plainBacking = v\n\
    \x20       }\n\
    \n\
    \x20   context(_: String)\n\
    \x20   override val CharSequence.extVal: Int?\n\
    \x20       get() = 3\n\
    \n\
    \x20   context(ctx: String)\n\
    \x20   override var CharSequence.extVar: Int\n\
    \x20       get() = extBacking\n\
    \x20       set(v) {\n\
    \x20           extBacking = v\n\
    \x20       }\n\
    \n\
    \x20   context(_: String)\n\
    \x20   override var String.sameExtVar: Int\n\
    \x20       get() = sameBacking\n\
    \x20       set(v) {\n\
    \x20           sameBacking = v\n\
    \x20       }\n\
    }\n\
    \n\
    context(_: String)\n\
    fun Base<String, CharSequence, Int>.readExt(s: String): Int? = s.extVal\n\
    \n\
    context(_: String)\n\
    fun Base<String, CharSequence, Int>.writeAndReadExt(s: String, next: Int): Int {\n\
    \x20   s.extVar = next\n\
    \x20   return s.extVar\n\
    }\n\
    \n\
    context(_: String)\n\
    fun Base<String, CharSequence, Int>.writeAndReadSameExt(s: String, next: Int): Int {\n\
    \x20   val initial = s.sameExtVar\n\
    \x20   s.sameExtVar = next\n\
    \x20   return if (initial == 5) s.sameExtVar else -1\n\
    }\n\
    \n\
    context(_: String)\n\
    fun runChecks(base: Base<String, CharSequence, Int>): String {\n\
    \x20   if (base.plainVal != 1) return \"plainVal\"\n\
    \x20   if (base.plainVar != 2) return \"plainVarGet\"\n\
    \x20   base.plainVar = 12\n\
    \x20   if (base.plainVar != 12) return \"plainVarSet\"\n\
    \x20   if (base.readExt(\"x\") != 3) return \"extVal\"\n\
    \x20   if (base.writeAndReadExt(\"x\", 14) != 14) return \"extVar\"\n\
    \x20   if (base.writeAndReadSameExt(\"x\", 15) != 15) return \"sameExtVar\"\n\
    \x20   return \"OK\"\n\
    }\n\
    \n\
    fun box(): String = context(\"c\") { runChecks(Child()) }\n";

const CROSS_MODULE_LIB: &str = "// LANGUAGE: +ContextParameters\n\
    abstract class Base<T, R, V> {\n\
    \x20   context(_: T)\n\
    \x20   abstract val String.foo: Int?\n\
    \n\
    \x20   context(_: T)\n\
    \x20   abstract fun foo(): Int?\n\
    \n\
    \x20   context(_: T, _: V)\n\
    \x20   abstract fun two(): Int?\n\
    \n\
    \x20   context(c: T)\n\
    \x20   abstract var R.extVar: V\n\
    }\n";

const CROSS_MODULE_MAIN: &str = "// LANGUAGE: +ContextParameters\n\
    class Child : Base<String, CharSequence, Int>() {\n\
    \x20   private var held: Int = 10\n\
    \n\
    \x20   context(_: String)\n\
    \x20   override val String.foo: Int?\n\
    \x20       get() = 1\n\
    \n\
    \x20   context(_: String)\n\
    \x20   override fun foo(): Int? = 2\n\
    \n\
    \x20   context(_: String, _: Int)\n\
    \x20   override fun two(): Int? = 3\n\
    \n\
    \x20   context(c: String)\n\
    \x20   override var CharSequence.extVar: Int\n\
    \x20       get() = held\n\
    \x20       set(v) {\n\
    \x20           held = v\n\
    \x20       }\n\
    }\n\
    \n\
    context(_: String)\n\
    fun Base<String, CharSequence, Int>.readFoo(s: String): Int? = s.foo\n\
    \n\
    context(_: String)\n\
    fun Base<String, CharSequence, Int>.writeAndReadExtVar(s: String, next: Int): Int {\n\
    \x20   val initial = s.extVar\n\
    \x20   s.extVar = next\n\
    \x20   return if (initial == 10) s.extVar else -1\n\
    }\n\
    \n\
    context(_: String)\n\
    fun runSingleContext(base: Base<String, CharSequence, Int>): String {\n\
    \x20   if (base.readFoo(\"s\") != 1) return \"extVal\"\n\
    \x20   if (base.foo() != 2) return \"fun\"\n\
    \x20   if (base.writeAndReadExtVar(\"s\", 20) != 20) return \"extVar\"\n\
    \x20   return \"OK\"\n\
    }\n\
    \n\
    fun box(): String {\n\
    \x20   val base: Base<String, CharSequence, Int> = Child()\n\
    \x20   if (context(\"a\", 1) { base.two() } != 3) return \"two\"\n\
    \x20   return context(\"c\") { runSingleContext(base) }\n\
    }\n";

const CROSS_MODULE_VALUE_CLASS_LIB: &str = "// LANGUAGE: +ContextParameters\n\
    @JvmInline\n\
    value class Id(val raw: Int)\n\
    \n\
    abstract class Slots {\n\
    \x20   context(unit: Int)\n\
    \x20   abstract var slot: Id\n\
    }\n";

const CROSS_MODULE_VALUE_CLASS_MAIN: &str = "// LANGUAGE: +ContextParameters\n\
    class IdSlots : Slots() {\n\
    \x20   private var stored: Id = Id(1)\n\
    \n\
    \x20   context(unit: Int)\n\
    \x20   override var slot: Id\n\
    \x20       get() = Id(stored.raw + unit)\n\
    \x20       set(value) {\n\
    \x20           stored = Id(value.raw + unit)\n\
    \x20       }\n\
    }\n\
    \n\
    context(unit: Int)\n\
    fun Slots.writeAndRead(next: Id): Id {\n\
    \x20   val first = slot\n\
    \x20   slot = next\n\
    \x20   return Id(first.raw + slot.raw)\n\
    }\n\
    \n\
    fun box(): String {\n\
    \x20   val slots: Slots = IdSlots()\n\
    \x20   val sum = context(4) { slots.writeAndRead(Id(10)) }\n\
    \x20   return if (sum.raw == 23) \"OK\" else \"fail:${sum.raw}\"\n\
    }\n";

fn assert_identical_classes(
    stem: &str,
    src: &str,
    classes: &[&str],
    cp_jars: &[std::path::PathBuf],
) {
    let args = common::language_directives::kotlinc_args(src);
    for class in classes {
        let comparison =
            common::compare_with_kotlinc_plugin(stem, src, class, cp_jars, "25", &args)
                .expect("reference kotlinc is provisioned");
        assert_eq!(
            comparison.krusty_bytes, comparison.reference_bytes,
            "{stem}/{class} bytecode differs from kotlinc:\n--- krusty ---\n{}\n--- kotlinc ---\n{}",
            comparison.krusty, comparison.reference
        );
    }
}

#[test]
fn same_module_context_property_override_bridges_match_kotlinc() {
    assert_identical_classes(
        "ContextPropertyOverrideSame",
        SAME_MODULE_SRC,
        &["Base", "Child", "ContextPropertyOverrideSameKt"],
        &[common::stdlib_jar()],
    );
    common::expect_box_same_as_kotlinc(SAME_MODULE_SRC, "ContextPropertyOverrideSame");
}

#[test]
fn cross_module_context_property_override_bridges_match_kotlinc() {
    let library =
        common::kotlinc_library(CROSS_MODULE_LIB).expect("reference kotlinc is provisioned");
    assert_identical_classes(
        "ContextPropertyOverrideCross",
        CROSS_MODULE_MAIN,
        &["Child"],
        &[common::stdlib_jar(), library],
    );
    assert_eq!(
        common::expect_box_run_against_kotlinc(CROSS_MODULE_LIB, CROSS_MODULE_MAIN),
        Some("OK".to_string())
    );
}

#[test]
fn cross_module_value_class_context_property_override_matches_kotlinc() {
    let library = common::kotlinc_library(CROSS_MODULE_VALUE_CLASS_LIB)
        .expect("reference kotlinc is provisioned");
    assert_identical_classes(
        "ContextPropertyOverrideValueClass",
        CROSS_MODULE_VALUE_CLASS_MAIN,
        &["IdSlots"],
        &[common::stdlib_jar(), library],
    );
    assert_eq!(
        common::expect_box_run_against_kotlinc(
            CROSS_MODULE_VALUE_CLASS_LIB,
            CROSS_MODULE_VALUE_CLASS_MAIN,
        ),
        Some("OK".to_string())
    );
}
