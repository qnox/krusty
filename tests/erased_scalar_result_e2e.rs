//! A generic result substituted with a primitive (`Holder<Int>.get()`) arrives in an erased
//! `Object` slot already boxed. kotlinc coerces that slot straight to a reference consumer (`Any`, a
//! type parameter, `Int?`, a return of `Any`), so the value is never unboxed and boxed again; only
//! a primitive consumer unboxes it.
//!
//! The rule does not depend on who declares the consumer. A dependency function, a dependency
//! constructor, or a member reached through a selected descriptor (`listOf(T)`, `Pair(A, B)`,
//! `KProperty0<Int>.get()` passed to `listOf`) takes the erased result unchanged too.
//!
//! When a later argument (a `try`) makes the earlier ones spill to temporaries, each is still
//! evaluated against its parameter slot: the erased result is stored and reloaded as the `Object`
//! the callee returned, matching kotlinc's stack-spill layout byte-for-byte with no unboxing or
//! reboxing of the `Object` slot.
use super::common;

const SOURCE: &str = "package store\n\
                      \n\
                      class Holder<T>(val value: T) {\n\
                      \x20   fun get(): T = value\n\
                      }\n\
                      \n\
                      fun <T> share(a: T, b: T) {}\n\
                      \n\
                      fun take(a: Any) {}\n\
                      \n\
                      fun takeNullable(a: Int?) {}\n\
                      \n\
                      fun takeInt(a: Int) {}\n\
                      \n\
                      fun shared(h: Holder<Int>) { share(42, h.get()) }\n\
                      \n\
                      fun taken(h: Holder<Int>) { take(h.get()) }\n\
                      \n\
                      fun nullable(h: Holder<Int>) { takeNullable(h.get()) }\n\
                      \n\
                      fun primitive(h: Holder<Int>) { takeInt(h.get()) }\n\
                      \n\
                      fun returned(h: Holder<Long>): Any = h.get()\n\
                      \n\
                      fun property(h: Holder<Boolean>) { share(true, h.value) }\n";

#[test]
fn erased_scalar_results_are_byte_identical_to_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "ErasedScalarResult",
        SOURCE,
        "store/ErasedScalarResultKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("store/ErasedScalarResultKt differs from kotlinc: {diff}"));
}

const DEPENDENCY_SOURCE: &str = "package store\n\
                                 \n\
                                 val answer = 42\n\
                                 \n\
                                 class Box<T>(val value: T)\n\
                                 \n\
                                 fun <T> keep(value: T): T = value\n\
                                 \n\
                                 fun propertyValue(): List<Int> {\n\
                                 \x20   val p = ::answer\n\
                                 \x20   return listOf(p.get())\n\
                                 }\n\
                                 \n\
                                 fun element(l: List<Int>): List<Int> = listOf(l[0])\n\
                                 \n\
                                 fun kept(l: List<Char>): Any = keep(l[0])\n\
                                 \n\
                                 fun paired(l: List<Int>): Pair<Int, Long> = Pair(l[0], 2L)\n\
                                 \n\
                                 fun boxed(l: List<Long>): Box<Long> = Box(keep(l[0]))\n\
                                 \n\
                                 fun put(m: MutableMap<String, Int>, l: List<Int>) {\n\
                                 \x20   m.put(\"k\", l[0])\n\
                                 }\n\
                                 \n\
                                 fun printed(m: Map<String, Boolean>) {\n\
                                 \x20   println(m.getValue(\"k\"))\n\
                                 }\n";

#[test]
fn erased_scalar_results_passed_to_dependency_reference_slots_are_byte_identical_to_kotlinc() {
    for class in [
        "store/ErasedScalarDependencyArgumentKt",
        "store/ErasedScalarDependencyArgumentKt$propertyValue$p$1",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "ErasedScalarDependencyArgument",
            DEPENDENCY_SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

const SPILLED_SOURCE: &str = "package store\n\
                              \n\
                              fun spilledPair(l: List<Int>): Pair<Int, Long> =\n\
                              \x20   Pair(l[0], try { 2L } catch (_: Throwable) { 3L })\n\
                              \n\
                              fun spilledStatic(l: List<Int>): Boolean =\n\
                              \x20   java.util.Objects.equals(l[0], try { 2 } catch (_: Throwable) { 3 })\n\
                              \n\
                              fun spilledVirtual(m: MutableMap<Int, Int>, l: List<Int>) {\n\
                              \x20   m.put(l[0], try { 2 } catch (_: Throwable) { 3 })\n\
                              }\n\
                              \n\
                              fun box(): String {\n\
                              \x20   val l = listOf(5)\n\
                              \x20   if (spilledPair(l) != Pair(5, 2L)) return \"pair\"\n\
                              \x20   if (!spilledStatic(listOf(2))) return \"static\"\n\
                              \x20   val m = mutableMapOf<Int, Int>()\n\
                              \x20   spilledVirtual(m, l)\n\
                              \x20   if (m != mapOf(5 to 2)) return \"virtual\"\n\
                              \x20   return \"OK\"\n\
                              }\n";

/// Spilled calls match kotlinc byte-for-byte, keeping the erased `List.get` result in an `Object`
/// temporary without `Number.intValue`/`Integer.valueOf`.
#[test]
fn spilled_erased_scalar_arguments_stay_in_their_object_slot() {
    assert_eq!(
        common::expect_box_run_with_stdlib(SPILLED_SOURCE, "ErasedScalarSpilledArgument"),
        "OK"
    );
    common::byte_diff_against_kotlinc_cp(
        "ErasedScalarSpilledArgument",
        SPILLED_SOURCE,
        "store/ErasedScalarSpilledArgumentKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| {
        panic!("store/ErasedScalarSpilledArgumentKt differs from kotlinc: {diff}")
    });
    let classes = common::expect_classes_with_stdlib(SPILLED_SOURCE, "ErasedScalarSpilledArgument");
    let dir = common::scratch_dir().expect("scratch directory for the emitted class");
    for (internal, bytes) in &classes {
        let path = dir.join(format!("{internal}.class"));
        std::fs::create_dir_all(path.parent().expect("class path has a parent"))
            .expect("create class directory");
        std::fs::write(path, bytes).expect("write emitted class");
    }
    let classpath = dir.to_string_lossy().into_owned();
    let text = common::javap(&[
        "-p",
        "-c",
        "-l",
        "-cp",
        classpath.as_str(),
        "store.ErasedScalarSpilledArgumentKt",
    ])
    .expect("javap is provisioned");
    let int_box = "java/lang/Integer.valueOf:(I)Ljava/lang/Integer;";
    let int_unbox = "java/lang/Number.intValue:()I";
    for (method, expected_int_boxes) in [
        ("spilledPair(", 0usize),
        ("spilledStatic(", 1usize),
        ("spilledVirtual(", 1usize),
    ] {
        let insns = common::method_instructions(&text, method);
        assert!(
            !insns.iter().any(|insn| insn.contains(int_unbox)),
            "{method} unexpectedly unboxed an erased scalar: {insns:?}"
        );
        let box_count = insns.iter().filter(|insn| insn.contains(int_box)).count();
        assert_eq!(
            box_count, expected_int_boxes,
            "{method} boxed unexpected count ({box_count} != {expected_int_boxes}): {insns:?}"
        );
    }
}
