//! Differential bytecode-identity checks for intersection fake-override calls across
//! supertype preorder (same-depth interfaces, unequal-depth interfaces, abstract superclass +
//! interface, generic substitution unification, primitive unboxing, type-parameter intersection
//! bounds, multi-file, and compiled library dependencies).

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
fn same_and_unequal_depth_interface_intersection_fake_overrides_match_kotlinc() {
    let source = r#"
interface IA { fun foo(): Any }
interface IB { fun foo(): CharSequence }
interface IC1 : IA, IB
interface IC2 : IB, IA
interface ID1 : IA, IC2
interface ID2 : IC2, IA
interface IWrapA : IA
interface IWrapB : IB
interface IE1 : IA, IWrapB
interface IE2 : IWrapB, IA
interface IF1 : IWrapA, IB
interface IF2 : IB, IWrapA

class Impl : IC1, IC2, ID1, ID2, IE1, IE2, IF1, IF2 {
    override fun foo(): String = "ok"
}

fun callIC1(x: IC1): CharSequence = x.foo()
fun callIC2(x: IC2): CharSequence = x.foo()
fun callID1(x: ID1): CharSequence = x.foo()
fun callID2(x: ID2): CharSequence = x.foo()
fun callIE1(x: IE1): CharSequence = x.foo()
fun callIE2(x: IE2): CharSequence = x.foo()
fun callIF1(x: IF1): CharSequence = x.foo()
fun callIF2(x: IF2): CharSequence = x.foo()

fun box(): String {
    val impl = Impl()
    val all = listOf(
        callIC1(impl), callIC2(impl),
        callID1(impl), callID2(impl),
        callIE1(impl), callIE2(impl),
        callIF1(impl), callIF2(impl),
    )
    return if (all.all { it == "ok" }) "OK" else "FAIL:$all"
}
"#;
    assert_byte_identical_and_ok(
        "IntersectionFakeOverrideDepths",
        source,
        &[
            "IntersectionFakeOverrideDepthsKt",
            "IC1",
            "IC2",
            "ID1",
            "ID2",
            "IE1",
            "IE2",
            "IF1",
            "IF2",
            "Impl",
        ],
    );
}

#[test]
fn abstract_superclass_and_interface_intersection_fake_overrides_match_kotlinc() {
    let source = r#"
abstract class AbsBaseObj {
    abstract fun qux(): Any
}
interface ISubCS {
    fun qux(): CharSequence
}
abstract class AbsMix1 : AbsBaseObj(), ISubCS
abstract class AbsMix2 : ISubCS, AbsBaseObj()

class Concrete1 : AbsMix1() {
    override fun qux(): String = "1"
}
class Concrete2 : AbsMix2() {
    override fun qux(): String = "2"
}

fun testAbsMix1(x: AbsMix1): CharSequence = x.qux()
fun testAbsMix2(x: AbsMix2): CharSequence = x.qux()

fun box(): String =
    if (testAbsMix1(Concrete1()).toString() + testAbsMix2(Concrete2()).toString() == "12") "OK" else "FAIL"
"#;
    assert_byte_identical_and_ok(
        "IntersectionAbstractSuperclass",
        source,
        &[
            "IntersectionAbstractSuperclassKt",
            "AbsMix1",
            "AbsMix2",
            "Concrete1",
            "Concrete2",
        ],
    );
}

#[test]
fn generic_substitution_and_overload_intersection_fake_overrides_match_kotlinc() {
    let source = r#"
interface IGen<T> {
    fun qux(x: T): Any
}
interface IStr {
    fun qux(x: String): CharSequence
}
interface IGenStr : IGen<String>, IStr
interface IStrGen : IStr, IGen<String>
interface IGenIntStr : IGen<Int>, IStr

interface IOver1 { fun baz(x: Any): Any }
interface IOver2 { fun baz(x: String): CharSequence }
interface IOver12 : IOver1, IOver2

class GenStrImpl : IGenStr, IStrGen {
    override fun qux(x: String): String = x
}
class GenIntStrImpl : IGenIntStr {
    override fun qux(x: Int): Any = x
    override fun qux(x: String): CharSequence = x
}
class OverImpl : IOver12 {
    override fun baz(x: Any): Any = x
    override fun baz(x: String): CharSequence = x
}

fun callGenStr(x: IGenStr, s: String): CharSequence = x.qux(s)
fun callStrGen(x: IStrGen, s: String): CharSequence = x.qux(s)
fun callGenIntStr(x: IGenIntStr, s: String): CharSequence = x.qux(s)
fun callOver12(x: IOver12, s: String): CharSequence = x.baz(s)

fun box(): String {
    val gs = GenStrImpl()
    val gis = GenIntStrImpl()
    val ov = OverImpl()
    return if (
        callGenStr(gs, "a") == "a" &&
        callStrGen(gs, "b") == "b" &&
        callGenIntStr(gis, "c") == "c" &&
        callOver12(ov, "d") == "d"
    ) "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok(
        "IntersectionGenericOverloads",
        source,
        &[
            "IntersectionGenericOverloadsKt",
            "IGenStr",
            "IStrGen",
            "IGenIntStr",
            "IOver12",
            "GenStrImpl",
            "GenIntStrImpl",
            "OverImpl",
        ],
    );

    let gen_int_lib = r#"
interface IGen<T> {
    fun qux(x: T): Any
}
interface IInt {
    fun qux(x: Int): Int
}
interface IGenInt : IGen<Int>, IInt
interface IIntGen : IInt, IGen<Int>

class GenIntImpl : IGenInt, IIntGen {
    override fun qux(x: Int): Int = x + 1
}
"#;
    let gen_int_caller = r#"
fun callGenInt(x: IGenInt, v: Int): Int = x.qux(v)
fun callIntGen(x: IIntGen, v: Int): Int = x.qux(v)

fun box(): String {
    val gi = GenIntImpl()
    return if (callGenInt(gi, 10) == 11 && callIntGen(gi, 20) == 21) "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok_with_deps(
        "IntersectionGenericIntCallers",
        &[("GenIntDefs.kt", gen_int_lib)],
        gen_int_caller,
        &["IntersectionGenericIntCallersKt"],
    );
}

#[test]
fn primitive_vs_reference_intersection_fake_overrides_match_kotlinc() {
    let source = r#"
interface IAny { fun foo(): Any }
interface IInt { fun foo(): Int }
interface IIntAny1 : IAny, IInt
interface IIntAny2 : IInt, IAny

fun test1(x: IIntAny1): Int = x.foo()
fun test2(x: IIntAny2): Int = x.foo()
fun discard1(x: IIntAny1) { x.foo() }
fun discard2(x: IIntAny2) { x.foo() }
"#;
    for class in ["IntersectionPrimitiveReturnsKt", "IIntAny1", "IIntAny2"] {
        match common::byte_diff_against_kotlinc_cp(
            "IntersectionPrimitiveReturns",
            source,
            class,
            &[common::stdlib_jar()],
        ) {
            Some(Ok(())) => {}
            Some(Err(error)) => panic!("IntersectionPrimitiveReturns/{class}: {error}"),
            None => panic!("IntersectionPrimitiveReturns/{class}: reference kotlinc unavailable"),
        }
    }

    let lib = r#"
interface IAny { fun foo(): Any }
interface IInt { fun foo(): Int }
interface IIntAny1 : IAny, IInt
interface IIntAny2 : IInt, IAny

class IntAnyImpl : IIntAny1, IIntAny2 {
    override fun foo(): Int = 42
}
"#;
    let caller = r#"
fun test1(x: IIntAny1): Int = x.foo()
fun test2(x: IIntAny2): Int = x.foo()
fun discard1(x: IIntAny1) { x.foo() }
fun discard2(x: IIntAny2) { x.foo() }

fun box(): String {
    val impl = IntAnyImpl()
    discard1(impl)
    discard2(impl)
    return if (test1(impl) + test2(impl) == 84) "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok_with_deps(
        "IntersectionPrimitiveCrossModule",
        &[("PrimDefs.kt", lib)],
        caller,
        &["IntersectionPrimitiveCrossModuleKt"],
    );
}

#[test]
fn widened_override_call_result_narrowing_and_coercions_match_kotlinc() {
    let source = r#"
interface Wide {
    fun make(): CharSequence
}

interface Narrow {
    fun make(): String
}

abstract class Pick : Wide, Narrow {
    fun length(): Int = make().length
    fun asStr(): String = make()
    fun asCs(): CharSequence = make()
    fun asAny(): Any = make()
    fun asComparable(): Comparable<String> = make()
    fun isStr(): Boolean = make() is String
    fun castStr(): String = make() as String
    fun castCs(): CharSequence = make() as CharSequence
    fun charAt(): Char = make()[0]
    fun sub(): CharSequence = make().subSequence(0, 2)
    fun eqNull(): Boolean = make() == null
    fun refEq(x: Any?): Boolean = make() === x
    fun blockAsCs(): CharSequence = run { make() }
    fun csLen(): Int = (make() as CharSequence).length
}

class Word(private val value: String) : Pick() {
    override fun make(): String = value
}

fun box(): String {
    val w = Word("hello")
    return if (
        w.length() == 5 &&
        w.asStr() == "hello" &&
        w.asCs() == "hello" &&
        w.asAny() == "hello" &&
        w.asComparable().compareTo("hello") == 0 &&
        w.isStr() &&
        w.castStr() == "hello" &&
        w.castCs() == "hello" &&
        w.charAt() == 'h' &&
        w.sub() == "he" &&
        !w.eqNull() &&
        !w.refEq("other") &&
        w.blockAsCs() == "hello" &&
        w.csLen() == 5
    ) "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok(
        "WidenedOverrideNarrowing",
        source,
        &[
            "WidenedOverrideNarrowingKt",
            "Wide",
            "Narrow",
            "Pick",
            "Word",
        ],
    );
}

#[test]
fn unmerged_type_parameter_intersection_bounds_match_kotlinc() {
    let source = r#"
interface IA { fun foo(): Any }
interface IB { fun foo(): CharSequence }
class Impl : IA, IB {
    override fun foo(): String = "ok"
}

fun <T> generic1(x: T): CharSequence where T : IA, T : IB = x.foo()
fun <T> generic2(x: T): CharSequence where T : IB, T : IA = x.foo()

fun box(): String {
    val impl = Impl()
    return if (generic1(impl).toString() + generic2(impl).toString() == "okok") "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok(
        "IntersectionTypeParamBounds",
        source,
        &["IntersectionTypeParamBoundsKt", "Impl"],
    );
}

#[test]
fn multifile_and_cross_module_intersection_fake_overrides_match_kotlinc() {
    let cross_lib = r#"
interface IA { fun foo(): Any }
interface IB { fun foo(): CharSequence }
interface IC1 : IA, IB
interface IC2 : IB, IA
interface IWrapB : IB
interface IE2 : IWrapB, IA
interface IAny { fun num(): Any }
interface IInt { fun num(): Int }
interface IIntAny1 : IAny, IInt
interface IIntAny2 : IInt, IAny
class Impl : IC1, IC2, IE2, IIntAny1, IIntAny2 {
    override fun foo(): String = "ok"
    override fun num(): Int = 7
}
"#;
    let cross_caller = r#"
fun callIC1(x: IC1): CharSequence = x.foo()
fun callIC2(x: IC2): CharSequence = x.foo()
fun callIE2(x: IE2): CharSequence = x.foo()
fun callInt1(x: IIntAny1): Int = x.num()
fun callInt2(x: IIntAny2): Int = x.num()

fun box(): String {
    val impl = Impl()
    return if (
        callIC1(impl) == "ok" &&
        callIC2(impl) == "ok" &&
        callIE2(impl) == "ok" &&
        callInt1(impl) + callInt2(impl) == 14
    ) "OK" else "FAIL"
}
"#;

    // Cross-module dependency check (library compiled with kotlinc).
    assert_byte_identical_and_ok_with_deps(
        "CrossModuleIntersectionCaller",
        &[("Defs.kt", cross_lib)],
        cross_caller,
        &["CrossModuleIntersectionCallerKt"],
    );

    // Same-module multi-file check.
    let a_src = r#"
interface IA { fun foo(): Any }
interface IB { fun foo(): CharSequence }
interface IC1 : IA, IB
interface IC2 : IB, IA
interface IWrapB : IB
interface IE2 : IWrapB, IA
class Impl : IC1, IC2, IE2 {
    override fun foo(): String = "ok"
}
"#;
    let b_src = r#"
fun callIC1(x: IC1): CharSequence = x.foo()
fun callIC2(x: IC2): CharSequence = x.foo()
fun callIE2(x: IE2): CharSequence = x.foo()

fun box(): String {
    val impl = Impl()
    return if (
        callIC1(impl) == "ok" &&
        callIC2(impl) == "ok" &&
        callIE2(impl) == "ok"
    ) "OK" else "FAIL"
}
"#;
    let dir = common::scratch_dir().expect("scratch dir");
    let ref_dir = dir.join("ref");
    std::fs::create_dir_all(&ref_dir).expect("ref dir");
    let a_path = dir.join("Defs.kt");
    let b_path = dir.join("Callers.kt");
    std::fs::write(&a_path, a_src).expect("write Defs.kt");
    std::fs::write(&b_path, b_src).expect("write Callers.kt");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        ref_dir.to_string_lossy().into_owned(),
        a_path.to_string_lossy().into_owned(),
        b_path.to_string_lossy().into_owned(),
    ])
    .expect("kotlinc unavailable");
    assert_eq!(code, 0, "kotlinc multi-file compile failed: {stderr}");

    let krusty_classes = common::compile_in_process_files(
        &[("Defs.kt", a_src), ("Callers.kt", b_src)],
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
    )
    .expect("krusty multi-file compile failed");
    for class in [
        "DefsKt",
        "CallersKt",
        "IA",
        "IB",
        "IC1",
        "IC2",
        "IWrapB",
        "IE2",
        "Impl",
    ] {
        let ref_path = ref_dir.join(format!("{class}.class"));
        if !ref_path.exists() {
            continue;
        }
        let ref_bytes = std::fs::read(&ref_path).expect("read ref class");
        let (_, krusty_bytes) = krusty_classes
            .iter()
            .find(|(name, _)| name == class)
            .unwrap_or_else(|| panic!("krusty missing multi-file class {class}"));
        if krusty_bytes != &ref_bytes {
            let offset = krusty_bytes
                .iter()
                .zip(ref_bytes.iter())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| krusty_bytes.len().min(ref_bytes.len()));
            panic!(
                "multi-file class {class} diverges at offset {offset} (krusty {} B, kotlinc {} B)",
                krusty_bytes.len(),
                ref_bytes.len()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);

    let box_out = common::compile_and_run_box_files(
        &[("Defs.kt", a_src), ("Callers.kt", b_src)],
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
    )
    .expect("multi-file box runner failed");
    assert_eq!(box_out, "OK");
}
