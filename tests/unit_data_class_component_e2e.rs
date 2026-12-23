//! Differential bytecode-identity checks for `Unit`-typed data-class `componentN()` methods and
//! `Unit`-bounded type parameters (`<T : Unit>`).

use super::common;

fn assert_byte_identical_and_ok_with_deps(
    stem: &str,
    lib_sources: &[(&str, &str)],
    source: &str,
    classes: &[&str],
) {
    let mut classpath = Vec::new();
    if !lib_sources.is_empty() {
        let lib_out = common::kotlinc_lib_out(lib_sources)
            .unwrap_or_else(|| panic!("{stem}: kotlinc lib compilation failed"));
        classpath.push(lib_out);
    }
    classpath.push(common::stdlib_jar());
    for class in classes {
        if !lib_sources.is_empty() {
            let diffs = common::class_bytes_diffs_against_kotlinc(
                stem,
                lib_sources,
                source,
                class,
                &[class],
            )
            .unwrap_or_else(|| panic!("{stem}/{class}: reference kotlinc unavailable"));
            for diff in diffs {
                diff.unwrap_or_else(|error| panic!("{stem}/{class}: {error}"));
            }
        } else {
            match common::byte_diff_against_kotlinc_cp(stem, source, class, &classpath) {
                Some(Ok(())) => {}
                Some(Err(error)) => panic!("{stem}/{class}: {error}"),
                None => panic!("{stem}/{class}: reference kotlinc unavailable"),
            }
        }
    }
    let output =
        common::compile_and_run_box(source, stem, &classpath, Some(&common::jdk_modules()))
            .unwrap_or_else(|| panic!("{stem}: box runner failed to compile/execute"));
    assert_eq!(output, "OK", "{stem}: unexpected box() output: {output:?}");
}

fn assert_byte_identical_and_ok(stem: &str, source: &str, classes: &[&str]) {
    assert_byte_identical_and_ok_with_deps(stem, &[], source, classes);
}

#[test]
fn plain_nullable_generic_and_private_unit_data_class_components_match_kotlinc() {
    let source = r#"
data class Plain(val x: Unit)
data class Nullable(val x: Unit?)
data class Generic<T : Unit>(val x: T)
data class GenericNull<T : Unit?>(val x: T)
data class Priv(private val x: Unit) {
    fun peek(): Boolean = component1() is Unit
}

fun <T : Unit> idUnitBound(x: T): T = x

fun box(): String {
    val p = Plain(Unit)
    val (u) = p
    p.component1()
    val isUnit = p.component1() is Unit
    val asAny: Any = p.component1()
    val ref = Plain::component1

    val n = Nullable(null)
    val (un) = n

    val g = Generic(Unit)
    val (gu) = g
    val gn = GenericNull<Unit?>(null)
    val (gnu) = gn
    val gi: Any = idUnitBound(Unit)

    val priv = Priv(Unit)
    val copied = p.copy(x = Unit)

    val ok = isUnit && u == Unit && asAny == Unit && ref(p) == Unit && un == null && gu == Unit && gnu == null && gi == Unit && priv.peek() && copied == p
    return if (ok) "OK" else "fail"
}
"#;
    assert_byte_identical_and_ok(
        "UnitDataClassComponentVariants",
        source,
        &[
            "Plain",
            "Nullable",
            "Generic",
            "GenericNull",
            "Priv",
            "UnitDataClassComponentVariantsKt",
        ],
    );
}

#[test]
fn unit_data_class_component_overriding_interfaces_matches_kotlinc() {
    let source = r#"
interface IAny {
    operator fun component1(): Any
}

interface IUnit {
    operator fun component1(): Unit
}

data class OverAny(val x: Unit) : IAny
data class OverStr(val x: String) : IAny
data class OverUnit(val x: Unit) : IUnit

fun box(): String {
    val oa: IAny = OverAny(Unit)
    val os: IAny = OverStr("ok")
    val ou: IUnit = OverUnit(Unit)
    val (u1) = oa
    val (u2) = ou
    val (s1) = os
    val (u3) = OverAny(Unit)
    val (u4) = OverUnit(Unit)
    return if (u1 == Unit && u2 == Unit && s1 == "ok" && u3 == Unit && u4 == Unit) "OK" else "fail"
}
"#;
    assert_byte_identical_and_ok(
        "UnitDataClassComponentOverrides",
        source,
        &[
            "IAny",
            "IUnit",
            "OverAny",
            "OverStr",
            "OverUnit",
            "UnitDataClassComponentOverridesKt",
        ],
    );
}

#[test]
fn cross_module_unit_data_class_component_matches_kotlinc() {
    let lib = [(
        "Lib.kt",
        r#"
data class LibUnitBox(val x: Unit)
data class LibGenericUnit<T : Unit>(val x: T)
"#,
    )];
    let consumer = r#"
fun box(): String {
    val b = LibUnitBox(Unit)
    val (u) = b
    b.component1()
    val asAny: Any = b.component1()
    val g = LibGenericUnit(Unit)
    val (gu) = g
    return if (u == Unit && asAny == Unit && gu == Unit && b.copy() == b) "OK" else "fail"
}
"#;
    assert_byte_identical_and_ok_with_deps(
        "CrossModuleUnitDataClassComponent",
        &lib,
        consumer,
        &["CrossModuleUnitDataClassComponentKt"],
    );
}
