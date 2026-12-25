use super::common;

fn run(src: &str) -> Option<String> {
    common::compile_and_run_with_stdlib(src, "Main")
}

#[test]
fn typed_backing_field_initialized_in_init() {
    const SRC: &str = "// LANGUAGE: +ExplicitBackingFields\n\
class Holder {\n\
    val numbers: List<Int> field: MutableList<Int>\n\
    init {\n\
        numbers = mutableListOf(1, 2, 3)\n\
    }\n\
}\n\
fun box(): String = when {\n\
    Holder().numbers == listOf(1, 2, 3) -> \"OK\"\n\
    else -> \"Fail\"\n\
}\n";
    assert_eq!(run(SRC).expect("typed field in init"), "OK");
}

#[test]
fn inferred_backing_field_is_visible_inside_owner() {
    const SRC: &str = "// LANGUAGE: +ExplicitBackingFields\n\
class Inventory {\n\
    val items: List<String>\n\
        field = mutableListOf<String>()\n\
    fun add(item: String) {\n\
        items.add(item)\n\
    }\n\
}\n\
fun box(): String {\n\
    val inventory = Inventory()\n\
    inventory.add(\"OK\")\n\
    return if (inventory.items == listOf(\"OK\")) \"OK\" else \"Fail\"\n\
}\n";
    assert_eq!(common::expect_box_run_with_stdlib(SRC, "Main"), "OK");
}

#[test]
fn typed_backing_field_is_visible_inside_owner() {
    const SRC: &str = "// LANGUAGE: +ExplicitBackingFields\n\
class Holder {\n\
    val value: Any\n\
        field: String = \"OK\"\n\
    fun read(): String = requireString(value)\n\
}\n\
fun requireString(value: String): String = value\n\
fun box(): String = Holder().read()\n";
    assert_eq!(run(SRC).expect("narrowed inside read"), "OK");
}

#[test]
fn inferred_top_level_backing_field_is_a_same_file_read_refinement() {
    const SRC: &str = "// LANGUAGE: +ExplicitBackingFields\n\
val field: String = \"OK\"\n\
val answer: Any\n\
    field = field\n\
fun box(): String = answer\n";

    common::expect_front_end_ok_files_with_stdlib(
        &[SRC],
        "top-level explicit backing-field read refinement",
    );
}

/// Inside its owner a property with an explicit backing field reads the field itself, typed as the
/// field: a value-class field is read as its carrier, with no box to cast and unbox again.
const VALUE_FIELD_SRC: &str = "// LANGUAGE: +ExplicitBackingFields\n\
interface Call { fun call(): Int }\n\
@JvmInline value class Stamp(val x: Int) : Call { override fun call(): Int = x }\n\
@JvmInline value class Rank(val x: Int) : Comparable<Int> {\n\
\x20   override fun compareTo(other: Int): Int = x - other\n\
}\n\
class Holder {\n\
\x20   val stamp: Any\n\
\x20       field = Stamp(1)\n\
\x20   val rank: Comparable<Int>\n\
\x20       field = Rank(2)\n\
\x20   fun read(): Int = stamp.x\n\
\x20   fun twice(): Int = stamp.call() + stamp.x\n\
\x20   fun ranked(): Int = rank.x\n\
}\n\
fun order(c: Comparable<Int>): Int = c.compareTo(2)\n\
fun box(): String {\n\
\x20   val holder = Holder()\n\
\x20   if (holder.read() != 1 || holder.twice() != 2 || holder.ranked() != 2) return \"fail\"\n\
\x20   if (order(holder.rank) != 0 || holder.stamp !is Stamp) return \"fail\"\n\
\x20   return \"OK\"\n\
}\n";

fn assert_same_instructions(class: &str, member: &str) {
    let built = common::compare_with_kotlinc_plugin(
        "ValueBackingField",
        VALUE_FIELD_SRC,
        class,
        &[common::stdlib_jar()],
        "25",
        &["-XXLanguage:+ExplicitBackingFields".to_string()],
    )
    .expect("reference kotlinc is provisioned");
    let reference = common::method_instructions(&built.reference, member);
    assert!(!reference.is_empty(), "kotlinc writes {class}.{member}");
    assert_eq!(
        common::method_instructions(&built.krusty, member),
        reference,
        "{class}.{member}"
    );
}

#[test]
fn owner_reads_a_value_class_backing_field_as_its_carrier() {
    assert_same_instructions("Holder", "int read()");
    assert_same_instructions("Holder", "int twice()");
    assert_same_instructions("Holder", "int ranked()");
}

/// The erased `Comparable.compareTo(Object)` bridge of a value class calls the box's
/// `compareTo(int)` entry, never the static `compareTo-impl`.
#[test]
fn a_generic_bridge_of_a_value_class_calls_its_interface_entry() {
    assert_same_instructions("Rank", "int compareTo(java.lang.Object)");
}

/// Field reads are class-scoped. Inside `Holder`, every value whose static type is exactly
/// `Holder` reads `stamp` with `getfield`, including another instance and a local function or
/// lambda. A `HolderChild` value, a nested or inner class, a subclass reading `inherited`, and a
/// top-level function call the getter.
const OWNER_INSTANCE_SRC: &str = "// LANGUAGE: +ExplicitBackingFields\n\
@JvmInline value class V(val x: Int)\n\
open class Base {\n\
    val inherited: Any\n\
        field = V(7)\n\
    fun onBase(other: Base): Any = other.inherited\n\
    fun onSub(sub: Sub): Any = sub.inherited\n\
}\n\
class Sub : Base() {\n\
    fun read(): Any = inherited\n\
}\n\
open class Holder {\n\
    val stamp: Any\n\
        field = V(3)\n\
    fun bare(): Int = stamp.x\n\
    fun explicit(): Int = this.stamp.x\n\
    fun other(holder: Holder): Any = holder.stamp\n\
    fun child(subclass: HolderChild): Any = subclass.stamp\n\
    fun localFun(): Int {\n\
        fun inner(): Int = this@Holder.stamp.x\n\
        return inner()\n\
    }\n\
    fun lambda(): Int {\n\
        val read: () -> Int = { stamp.x }\n\
        return read()\n\
    }\n\
    fun nested(): Int {\n\
        class Inner {\n\
            fun read(): Int = this@Holder.stamp.x\n\
        }\n\
        return Inner().read()\n\
    }\n\
    inner class Member {\n\
        fun read(): Any = this@Holder.stamp\n\
    }\n\
    fun member(): Any = Member().read()\n\
}\n\
class HolderChild : Holder()\n\
fun outside(holder: Holder): Any = holder.stamp\n\
fun box(): String {\n\
    val holder = Holder()\n\
    if (holder.bare() != 3 || holder.explicit() != 3 || holder.localFun() != 3) return \"owner\"\n\
    if (holder.lambda() != 3 || holder.nested() != 3) return \"closure\"\n\
    if (holder.other(holder) != V(3) || holder.child(HolderChild()) != V(3)) return \"other\"\n\
    if (holder.member() != V(3) || outside(holder) != V(3)) return \"outer\"\n\
    if (Sub().read() != V(7) || Base().onBase(Base()) != V(7) || Base().onSub(Sub()) != V(7)) {\n\
        return \"inherited\"\n\
    }\n\
    return \"OK\"\n\
}\n";

fn assert_owner_instance(class: &str, member: &str) {
    let built = common::compare_with_kotlinc_plugin(
        "OwnerInstanceBackingField",
        OWNER_INSTANCE_SRC,
        class,
        &[common::stdlib_jar()],
        "25",
        &["-XXLanguage:+ExplicitBackingFields".to_string()],
    )
    .expect("reference kotlinc is provisioned");
    let reference = owner_read_instructions(&built.reference, member);
    assert!(!reference.is_empty(), "kotlinc writes {class}.{member}");
    assert_eq!(
        owner_read_instructions(&built.krusty, member),
        reference,
        "{class}.{member}"
    );
}

/// The outer-instance capture of a local or inner class is a separate spelling (`$this$0` versus
/// `this$0`). The backing-field decision is the rest of the method.
fn owner_read_instructions(disassembly: &str, member: &str) -> Vec<String> {
    common::method_instructions(disassembly, member)
        .into_iter()
        .map(|line| line.replace("$this$0", "OUTER").replace("this$0", "OUTER"))
        .collect()
}

#[test]
fn same_class_instances_read_the_backing_field() {
    assert_owner_instance("Holder", "int bare()");
    assert_owner_instance("Holder", "int explicit()");
    assert_owner_instance("Holder", "java.lang.Object other(Holder)");
    assert_owner_instance("Holder", "int localFun$inner(Holder)");
    assert_owner_instance("Holder", "int lambda$lambda$0(Holder)");
    assert_owner_instance("Base", "java.lang.Object onBase(Base)");
}

#[test]
fn subclass_values_and_nested_classes_call_the_getter() {
    assert_owner_instance("Holder", "java.lang.Object child(HolderChild)");
    assert_owner_instance("Holder$nested$Inner", "int read()");
    assert_owner_instance("Holder$Member", "java.lang.Object read()");
    assert_owner_instance("Sub", "java.lang.Object read()");
    assert_owner_instance("Base", "java.lang.Object onSub(Sub)");
    assert_owner_instance(
        "OwnerInstanceBackingFieldKt",
        "java.lang.Object outside(Holder)",
    );
}

#[test]
fn owner_instance_backing_fields_run() {
    assert_eq!(
        run(OWNER_INSTANCE_SRC).expect("owner-instance backing fields"),
        "OK"
    );
}

#[test]
fn value_class_backing_fields_run() {
    assert_eq!(
        run(VALUE_FIELD_SRC).expect("value-class backing fields"),
        "OK"
    );
}

/// An untyped field initializer is resolved against the property type, so an otherwise unbound
/// `mutableListOf()` or `emptyList()` infers its element from the property's `List<Failure>`; the
/// field keeps the initializer's own type, `MutableList<Failure>` or `List<Failure>`.
const PROPERTY_TYPED_INITIALIZER: &str =
    include_str!("box_regressions/untypedFieldInitializerInferredFromThePropertyTypeRuns.kt");

#[test]
fn untyped_field_initializer_infers_from_the_property_type_as_kotlinc_does() {
    let classes =
        common::classes_against_kotlinc_module(&[("Checks.kt", PROPERTY_TYPED_INITIALIZER)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

/// `override` without `final` is open, and a member of a final class cannot be overridden.
/// The shared box regression uses the selected release's default backing-field feature.
/// Compare its complete diagnostic list with kotlinc and run `box()`, which reads the property
/// through the open supertype.
#[test]
fn a_non_final_override_val_may_declare_an_explicit_backing_field() {
    const SOURCE: &str = include_str!("box_regressions/OverrideValExplicitBackingField.kt");
    let result =
        common::compiler_diagnostics(&[("OverrideValExplicitBackingField.kt", SOURCE)], &[]);
    let mut krusty = located_diagnostics(&result.krusty_stderr);
    krusty.extend(located_diagnostics(&result.krusty_stdout));
    let kotlinc = located_diagnostics(&result.reference_stderr);
    assert_eq!((krusty.len(), krusty), (kotlinc.len(), kotlinc));
    assert_eq!(
        result.krusty_code, result.reference_code,
        "stdout={}\nstderr={}",
        result.krusty_stdout, result.krusty_stderr
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert!(
        result.krusty_stdout.starts_with("ok: emitted "),
        "{}",
        result.krusty_stdout
    );
    common::expect_box_ok_with_stdlib(SOURCE, "OverrideValExplicitBackingField");
}

fn located_diagnostics(output: &str) -> Vec<common::CompilerError> {
    let mut diagnostics = common::compiler_errors(output);
    diagnostics.extend(common::compiler_warnings(output));
    diagnostics
}

/// A member inner class is compiled outside the declaring class, so it calls the getter.
/// kotlinc 2.4.21 still types that read as the explicit backing field: `offset.value =`
/// selects `MutableFlow`'s `var value`, and a use that only needs the public type does not
/// insert a cast. `offset` is an open `override`, so the declaring class calls that getter
/// and casts the result too; a final property in the same position would load the field.
/// The same source also reads an explicit backing field from a function-local class, an
/// anonymous object, and a class inside a local function.
const INNER_BACKING_FIELD_SRC: &str =
    include_str!("box_regressions/InnerClassExplicitBackingField.kt");

fn assert_inner_backing_instructions(class: &str, member: &str) {
    let built = common::compare_with_kotlinc_plugin(
        "InnerBackingField",
        INNER_BACKING_FIELD_SRC,
        class,
        &[common::stdlib_jar()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    let reference = common::method_instructions(&built.reference, member);
    assert!(!reference.is_empty(), "kotlinc writes {class}.{member}");
    assert_eq!(
        common::method_instructions(&built.krusty, member),
        reference,
        "{class}.{member}"
    );
}

#[test]
fn inner_class_uses_an_explicit_backing_field_as_kotlinc_does() {
    let result = common::compiler_diagnostics(
        &[("InnerBackingField.kt", INNER_BACKING_FIELD_SRC)],
        &[common::stdlib_jar()],
    );
    let mut krusty = located_diagnostics(&result.krusty_stderr);
    krusty.extend(located_diagnostics(&result.krusty_stdout));
    let kotlinc = located_diagnostics(&result.reference_stderr);
    assert_eq!(
        (krusty.len(), krusty, result.krusty_code),
        (kotlinc.len(), kotlinc, result.reference_code),
        "stdout={}\nstderr={}\nreference={}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_inner_backing_instructions("Outer$Listener", "void moved(java.lang.Integer)");
    assert_inner_backing_instructions("Outer$Listener", "Flow<java.lang.Integer> published()");
    assert_inner_backing_instructions("Outer", "void clear()");
    common::expect_box_ok_with_stdlib(INNER_BACKING_FIELD_SRC, "inner explicit backing field");
}

/// `implicit_receiver_types` also holds an extension receiver and a `with` receiver. Neither is a
/// lexically enclosing classifier, so `offset.value =` stays on `Flow`'s `val` and kotlinc 2.4.21
/// rejects both writes. The same write inside `Outer` and its inner class stays on the field.
#[test]
fn an_extension_or_outside_with_does_not_see_an_explicit_backing_field() {
    const SOURCE: &str = "\
interface Flow<T> { val value: T }\n\
class MutableFlow<T>(override var value: T) : Flow<T>\n\
class Outer {\n\
    val offset: Flow<Int>\n\
        field = MutableFlow(0)\n\
    fun inside() { offset.value = 1 }\n\
    private inner class Inner {\n\
        fun moved() { offset.value = 1 }\n\
    }\n\
}\n\
fun Outer.f() { offset.value = 1 }\n\
fun withOutside(outer: Outer) {\n\
    with(outer) { offset.value = 1 }\n\
}\n";
    let result = common::compiler_diagnostics(
        &[("OutsideBackingField.kt", SOURCE)],
        &[common::stdlib_jar()],
    );
    let mut krusty = located_diagnostics(&result.krusty_stderr);
    krusty.extend(located_diagnostics(&result.krusty_stdout));
    let kotlinc = located_diagnostics(&result.reference_stderr);
    let rejected = |line, column| common::CompilerError {
        file: "OutsideBackingField.kt".to_string(),
        line,
        column,
        message: "'val' cannot be reassigned.".to_string(),
    };
    assert_eq!(
        kotlinc,
        vec![rejected(11, 24), rejected(13, 22)],
        "reference=\n{}",
        result.reference_stderr
    );
    assert_eq!(
        (krusty, result.krusty_code),
        (
            vec![rejected(11, 24), rejected(13, 22)],
            result.reference_code
        ),
        "stdout={}\nstderr={}\nreference={}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_ne!(result.reference_code, 0);
}

/// The accessors of an explicit backing field return the property's type, not the field's narrower
/// one: `getX()` returns `Object` and is `@Nullable`, has a line table, and its metadata signature
/// names that descriptor.
#[test]
fn an_explicit_backing_field_getter_is_typed_by_its_property() {
    let built = common::compare_with_kotlinc_plugin(
        "ExplicitBackingFieldGetter",
        "class Backed {\n    val x: Any?\n        field: String = \"x\"\n    val y: List<String>\n        field: MutableList<String> = mutableListOf()\n}\n",
        "Backed",
        &[common::stdlib_jar()],
        "25",
        &["-XXLanguage:+ExplicitBackingFields".to_string()],
    )
    .expect("reference kotlinc is provisioned");
    assert!(
        built.krusty_bytes == built.reference_bytes,
        "Backed differs from kotlinc\n--- kotlinc ---\n{}\n--- krusty ---\n{}",
        built.reference,
        built.krusty
    );
}

#[test]
fn explicit_backing_field_with_defaults_and_inline_matches_kotlinc() {
    const SRC: &str = include_str!("box_regressions/explicitBackingFieldWithDefaultsAndInline.kt");
    let (_, rest) = SRC
        .split_once("// FILE: Holder.kt\n")
        .expect("fixture defines Holder.kt");
    let (holder, main) = rest
        .split_once("// FILE: Main.kt\n")
        .expect("fixture defines Main.kt");
    let sources = [("Holder.kt", holder), ("Main.kt", main)];
    common::expect_box_ok_files_with_stdlib(
        &sources,
        "explicit_backing_field_with_defaults_and_inline",
    );

    let classes = common::classes_against_kotlinc_module(&sources);
    let (ref_holder, krusty_holder) = classes.class_listing("Holder");
    for member in [
        "int getCountInline()",
        "int addViaPrivate(java.lang.String)",
        "void privateAdd(java.lang.String)",
        "int record(java.lang.String, java.util.List<java.lang.String>)",
    ] {
        let reference = common::method_instructions(&ref_holder, member);
        assert!(!reference.is_empty(), "kotlinc writes Holder.{member}");
        assert_eq!(
            common::method_instructions(&krusty_holder, member),
            reference,
            "Holder.{member}"
        );
    }
    let holder_internal_inline_headers = ref_holder
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            ((trimmed.starts_with("public ") || trimmed.starts_with("private "))
                && trimmed.ends_with(';')
                && trimmed.contains('(')
                && (trimmed.contains("mutateInline")
                    || trimmed.contains("getMutableItems")
                    || trimmed.contains("readBacked")))
            .then(|| trimmed.trim_end_matches(';').to_string())
        })
        .collect::<Vec<_>>();
    assert_eq!(holder_internal_inline_headers.len(), 4, "{ref_holder}");
    for member in &holder_internal_inline_headers {
        let reference = common::method_instructions(&ref_holder, member);
        assert!(!reference.is_empty(), "kotlinc writes Holder.{member}");
        assert_eq!(
            common::method_instructions(&krusty_holder, member),
            reference,
            "Holder.{member}"
        );
    }

    let (ref_internal, krusty_internal) = classes.class_listing("InternalHolder");
    let reference = common::method_instructions(
        &ref_internal,
        "java.util.List<java.lang.String> addAndRead(java.lang.String)",
    );
    assert!(
        !reference.is_empty(),
        "kotlinc writes InternalHolder.addAndRead"
    );
    assert_eq!(
        common::method_instructions(
            &krusty_internal,
            "java.util.List<java.lang.String> addAndRead(java.lang.String)"
        ),
        reference,
        "InternalHolder.addAndRead"
    );

    let (ref_anon, krusty_anon) = classes.class_listing("HolderKt$viaAnon$o$1");
    for member in ["public HolderKt$viaAnon$o$1()", "int size()"] {
        let reference = owner_read_instructions(&ref_anon, member);
        assert!(
            !reference.is_empty(),
            "kotlinc writes HolderKt$viaAnon$o$1.{member}"
        );
        assert_eq!(
            owner_read_instructions(&krusty_anon, member),
            reference,
            "HolderKt$viaAnon$o$1.{member}"
        );
    }

    let (_, krusty_main) = classes.class_listing("MainKt");
    let box_insns = common::method_instructions(&krusty_main, "java.lang.String box()");
    assert!(!box_insns.is_empty(), "krusty writes MainKt.box");
    assert!(
        box_insns
            .iter()
            .any(|line| line.contains("Method Holder.getItems")),
        "MainKt.box inlines Holder inline bodies through getter:\n{}",
        box_insns.join("\n")
    );
    assert!(
        box_insns
            .iter()
            .any(|line| line.contains("Method Holder.getBacked")),
        "MainKt.box inlines Holder backed reads through getter:\n{}",
        box_insns.join("\n")
    );
    assert!(
        !box_insns.iter().any(|line| line.contains("getfield")),
        "MainKt.box must not emit getfield for inlined explicit backing fields:\n{}",
        box_insns.join("\n")
    );
}

#[test]
fn internal_inline_capturing_anonymous_object_backing_field_matches_kotlinc() {
    const SRC: &str = r#"
class Outer {
    val backed: Any
        field: String = "ok"

    internal inline fun viaAnon(): Int {
        val o = object {
            val innerProp: Any
                field: String = "abc"
            val len: Int = innerProp.length
            fun size(): Int = innerProp.length + backed.length
        }
        return o.len + o.size()
    }
}

fun box(): String = if (Outer().viaAnon() == 8) "OK" else "fail"
"#;
    common::expect_box_ok_files_with_stdlib(
        &[("Outer.kt", SRC)],
        "internal_inline_capturing_anonymous_object_backing_field",
    );

    let classes = common::classes_against_kotlinc_module(&[("Outer.kt", SRC)]);
    let (ref_anon, krusty_anon) = classes.class_listing("Outer$viaAnon$o$1");
    for member in ["public Outer$viaAnon$o$1(Outer)", "int size()"] {
        let reference = owner_read_instructions(&ref_anon, member);
        assert!(
            !reference.is_empty(),
            "kotlinc writes Outer$viaAnon$o$1.{member}"
        );
        assert_eq!(
            owner_read_instructions(&krusty_anon, member),
            reference,
            "Outer$viaAnon$o$1.{member}"
        );
    }
}
