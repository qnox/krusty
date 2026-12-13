//! `-Xlambdas=class`: the pre-2.0 lambda strategy, where each lambda becomes its own class extending
//! `kotlin.jvm.internal.Lambda` instead of an `invokedynamic` call site.
//!
//! intellij-community needs this: 40 of its `BUILD.bazel` files pass `x_lambdas = "class"`
//! explicitly, so refusing the flag blocks those modules outright.

use std::path::Path;

use super::common;

/// Every shape whose emitted `invoke` differs. `(Int) -> Int` alone is NOT enough: its erased slot
/// takes the unbox path, which happens to emit the `checkcast` that a plain reference parameter
/// needs, so a fixture of only that shape hides four separate verification failures. Each entry
/// below pins one of them:
///   * `(String) -> Int` — the erased `Object` slot must be cast to the body's parameter type,
///     which `LambdaMetafactory` used to insert and nothing inserts under this strategy;
///   * a `Float` SAM — `F` is neither wide nor a reference, so it must not load as an `int`;
///   * two capturing lambdas in ONE call — the second is built while the first is live, so the
///     instantiation's stack accounting has to be right;
///   * a lambda inside an interface default method — its body is a static ON AN INTERFACE, which
///     constrains both its access flags and the constant kind referencing it;
///   * lambdas in a CLASS-INITIALIZATION context (a property initializer, an init-block local, a
///     direct init-block argument) — kotlinc names these from the class-init context with NO
///     function segment (`Named$h$1`, `Named$x$1`, `Named$1`), so a naming scheme that reads the
///     lexically enclosing function picks up whichever member was lowered last instead;
///   * a property and an init-block local with the SAME name (`Collide.x`) — their origin contexts
///     differ (`("x", None)` vs `("", Some("x"))`) but RENDER the same `Collide$x$…` prefix, so an
///     ordinal counter keyed by the raw context pair numbers both `$1` and one class file silently
///     overwrites the other (one lambda then computes the other's value at runtime); kotlinc
///     numbers the rendered prefix as one sequence — `Collide$x$1`, `Collide$x$2`.
const LAMBDA_SOURCE: &str = r#"
fun interface Handler { fun handle(x: Int): Int }
fun interface FloatHandler { fun handle(x: Float): Float }
fun useHandler(h: Handler): Int = h.handle(2)
fun useFloat(h: FloatHandler): Float = h.handle(1.5f)
fun useLambda(f: (Int) -> Int): Int = f(3)
fun useString(f: (String) -> Int): Int = f("hey")
fun useTwo(a: (Int) -> Int, b: (Int) -> Int): Int = a(1) + b(2)
fun useLocal(seed: Int): Int = useLambda { value ->
    fun add(delta: Int): Int = value + seed + delta
    add(4)
}

interface Defaulted { fun go(): Int = useLambda { it * 4 } }
class Impl : Defaulted

class MultiCtor {
    val value: () -> Int = { 7 }
    constructor()
    constructor(ignored: Int)
}

class Collide {
    val x: () -> Int = { 1 }
    var q = 0
    init {
        val x = { 2 }
        q = x()
    }
}

class Named {
    val h: () -> Int = { 40 }
    var q = 0
    init {
        val x = { 9 }
        q = useLambda { it + x() }
    }
    fun member(): Int {
        val m = { 5 }
        return m()
    }
}

fun box(): String {
    val plain = useLambda { it * 2 }
    val captured = 10
    val closing = useLambda { it + captured }
    val sam = useHandler { it * 3 }
    val text = useString { it.length }
    val real = useFloat { it * 2f }
    val other = 20
    val pair = useTwo({ it + captured }, { it + other })
    val viaDefault = (Impl() as Defaulted).go()
    val viaBothConstructors = MultiCtor().value() + MultiCtor(0).value()
    val named = Named()
    val viaClassInit = named.h() + named.q + named.member()
    val collide = Collide()
    val viaCollidingNames = collide.x() * 10 + collide.q
    val viaLocal = useLocal(5)
    val ok = plain == 6 && closing == 13 && sam == 6 && text == 3 &&
        real == 3.0f && pair == 33 && viaDefault == 12 && viaBothConstructors == 14 &&
        viaClassInit == 57 && viaCollidingNames == 12 && viaLocal == 12
    return if (ok) "OK" else "fail: $plain $closing $sam $text $real $pair $viaDefault $viaBothConstructors $viaClassInit $viaCollidingNames $viaLocal"
}
"#;

fn collect_classes(root: &Path, dir: &Path, classes: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read compiler output") {
        let path = entry.expect("read compiler output entry").path();
        if path.is_dir() {
            collect_classes(root, &path, classes);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("class") {
            classes.push(
                path.strip_prefix(root)
                    .expect("class below output root")
                    .with_extension("")
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
            );
        }
    }
}

fn compile_krusty_with_modes_and_args(
    lambda_strategy: &str,
    sam_strategy: &str,
    extra_args: &[&str],
) -> Vec<String> {
    let work = common::scratch_dir().expect("allocate krusty class-lambda fixture");
    let source = work.join("L.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create krusty output");
    std::fs::write(&source, LAMBDA_SOURCE).expect("write krusty class-lambda fixture");
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
        .args([
            &format!("-Xlambdas={lambda_strategy}"),
            &format!("-Xsam-conversions={sam_strategy}"),
        ])
        .args(extra_args)
        .arg(&source)
        .output()
        .expect("run krusty CLI");
    assert!(
        result.status.success(),
        "krusty rejected lambda={lambda_strategy}, sam={sam_strategy}: stdout={} stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    classes.sort();
    let _ = std::fs::remove_dir_all(work);
    classes
}

fn compile_krusty_with_modes(lambda_strategy: &str, sam_strategy: &str) -> Vec<String> {
    compile_krusty_with_modes_and_args(lambda_strategy, sam_strategy, &[])
}

fn compile_krusty() -> Vec<String> {
    compile_krusty_with_modes("class", "class")
}

fn compile_reference_with_modes(lambda_strategy: &str, sam_strategy: &str) -> Vec<String> {
    let work = common::scratch_dir().expect("allocate kotlinc class-lambda fixture");
    let source = work.join("L.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create kotlinc output");
    std::fs::write(&source, LAMBDA_SOURCE).expect("write kotlinc class-lambda fixture");
    let args = vec![
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        format!("-Xlambdas={lambda_strategy}"),
        format!("-Xsam-conversions={sam_strategy}"),
        source.to_string_lossy().into_owned(),
    ];
    let (code, stderr) = common::kotlinc_compile(&args).expect("reference compiler unavailable");
    assert_eq!(
        code, 0,
        "kotlinc rejected the class-lambda fixture: {stderr}"
    );
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    classes.sort();
    let _ = std::fs::remove_dir_all(work);
    classes
}

/// The flag must be accepted at all — it is refused today, which is what blocks the intellij modules.
#[test]
fn class_lambdas_are_accepted() {
    assert!(
        !compile_krusty().is_empty(),
        "krusty emitted no classes under -Xlambdas=class"
    );
}

/// One class per lambda. A strategy that quietly emitted the indy shape under this flag would pass
/// the runtime check below while producing a different artifact set, so the count is what pins the
/// strategy.
///
/// Measured as the DELTA each compiler adds between its own two strategies, not as an absolute
/// count: the fixture also has an interface default method, and kotlinc emits a `$DefaultImpls`
/// holder for it that krusty does not. That is an unrelated `-jvm-default` gap, and comparing
/// absolute counts would report it here as a lambda defect.
#[test]
fn class_lambdas_emit_one_class_per_lambda() {
    let ours = compile_krusty_with_modes("class", "class").len()
        - compile_krusty_with_modes("indy", "indy").len();
    let reference = compile_reference_with_modes("class", "class").len()
        - compile_reference_with_modes("indy", "indy").len();
    assert_eq!(
        ours, reference,
        "the class strategy must add the same number of classes as it does for kotlinc"
    );
}

#[test]
fn lambda_and_sam_strategies_are_independent() {
    let ours_base = compile_krusty_with_modes("indy", "indy").len();
    let reference_base = compile_reference_with_modes("indy", "indy").len();
    for (lambda_strategy, sam_strategy) in [("class", "indy"), ("indy", "class")] {
        let ours = compile_krusty_with_modes(lambda_strategy, sam_strategy).len() - ours_base;
        let reference =
            compile_reference_with_modes(lambda_strategy, sam_strategy).len() - reference_base;
        assert_eq!(
            ours, reference,
            "lambda={lambda_strategy}, sam={sam_strategy} must select only its own class strategy"
        );
    }
}

/// A `-jvm-target` below 1.8 predates what kotlinc 2.x can emit, so the class strategy has no older
/// target to serve. Both compilers must refuse every such value (and every other spelling kotlinc
/// does not know) with the same error and exit status, and write nothing.
#[test]
fn jvm_targets_kotlinc_refuses_are_refused_in_its_words() {
    use krusty::kotlin_version::{environment_release, Quirk, ReferenceProfile};

    for target in ["1.6", "1.7", "6", "7", "8", "1.9", "29", "banana"] {
        assert_refused_as_kotlinc_refuses(&["-jvm-target", target]);
    }
    if ReferenceProfile::of_release(environment_release()).has(Quirk::JvmTargetsEndAt26) {
        for target in ["27", "28"] {
            assert_refused_as_kotlinc_refuses(&["-jvm-target", target]);
        }
    }
}

/// `-Xjdk-release` names the target too: a release kotlinc does not know, one below 1.8 without an
/// explicit `-jvm-target`, and one that conflicts with the target are refused as kotlinc refuses them.
#[test]
fn jdk_releases_kotlinc_refuses_are_refused_in_its_words() {
    for arguments in [
        &["-Xjdk-release=1.6"][..],
        &["-Xjdk-release=7"],
        &["-Xjdk-release=5"],
        &["-Xjdk-release=1.9"],
        &["-Xjdk-release=27"],
        &["-Xjdk-release=banana"],
        &["-Xjdk-release=11", "-jvm-target", "17"],
        &["-Xjdk-release=1.6", "-jvm-target", "1.6"],
    ] {
        assert_refused_as_kotlinc_refuses(arguments);
    }
}

/// Compile the class-strategy lambda fixture with `arguments` on both compilers: kotlinc must
/// refuse it, and krusty must print kotlinc's errors, exit with kotlinc's status and write nothing.
fn assert_refused_as_kotlinc_refuses(arguments: &[&str]) {
    let work = common::scratch_dir().expect("allocate refused-target fixture");
    let source = work.join("L.kt");
    std::fs::write(&source, LAMBDA_SOURCE).expect("write fixture");
    let reference_output = work.join("reference");
    let mut reference_args = vec![
        "-d".to_string(),
        reference_output.to_string_lossy().into_owned(),
        "-Xlambdas=class".to_string(),
        "-Xsam-conversions=class".to_string(),
    ];
    reference_args.extend(arguments.iter().map(|argument| argument.to_string()));
    reference_args.push(source.to_string_lossy().into_owned());
    let (code, kotlinc_stderr) =
        common::kotlinc_compile(&reference_args).expect("reference compiler unavailable");
    assert_ne!(code, 0, "kotlinc {arguments:?}: {kotlinc_stderr}");

    let output = work.join("out");
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
        .args(["-Xlambdas=class", "-Xsam-conversions=class"])
        .args(arguments)
        .arg(&source)
        .output()
        .expect("run krusty CLI");
    assert_eq!(result.status.code(), Some(code), "krusty {arguments:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        kotlinc_stderr,
        "{arguments:?}"
    );
    assert!(!output.exists(), "krusty wrote output for {arguments:?}");
    let _ = std::fs::remove_dir_all(work);
}

/// `-Xlambdas=class` keeps working on the oldest target kotlinc accepts: the emitted classes
/// declare class-file version 52.
#[test]
fn class_strategy_emits_the_oldest_supported_target() {
    let work = common::scratch_dir().expect("allocate class-lambda target fixture");
    let source = work.join("L.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create output");
    std::fs::write(&source, LAMBDA_SOURCE).expect("write fixture");
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
        .args(["-Xlambdas=class", "-Xsam-conversions=class"])
        .args(["-jvm-target", "1.8"])
        .arg(&source)
        .output()
        .expect("run krusty CLI");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    assert!(
        !classes.is_empty(),
        "no classes emitted for -jvm-target 1.8"
    );
    for name in &classes {
        let bytes = std::fs::read(output.join(format!("{name}.class"))).expect("read class");
        let major = u16::from_be_bytes([bytes[6], bytes[7]]);
        assert_eq!(major, 52, "{name} must declare class-file version 52 (1.8)");
    }
    let _ = std::fs::remove_dir_all(work);
}

/// Compare the exact class names each compiler's class strategy adds over its own indy strategy.
/// Taking the set difference excludes unrelated artifact differences such as `$DefaultImpls`.
#[test]
fn class_lambda_names_match_kotlinc() {
    let ours_class = compile_krusty();
    let ours_indy = compile_krusty_with_modes("indy", "indy");
    let reference_class = compile_reference_with_modes("class", "class");
    let reference_indy = compile_reference_with_modes("indy", "indy");
    let added = |class: Vec<String>, indy: Vec<String>| {
        class
            .into_iter()
            .filter(|name| !indy.contains(name))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        added(ours_class, ours_indy),
        added(reference_class, reference_indy),
        "lambda class names differ from kotlinc under -Xlambdas=class"
    );
}

/// The emitted classes must actually run: a lambda class that verifies but computes the wrong thing
/// (or drops its captured value) passes every shape assertion above. This compiles THROUGH the flag
/// rather than through the default strategy, which would run the indy classes and prove nothing.
#[test]
fn class_lambdas_run() {
    let work = common::scratch_dir().expect("allocate class-lambda run fixture");
    let source = work.join("L.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create output");
    std::fs::write(&source, LAMBDA_SOURCE).expect("write fixture");
    let stdlib = common::stdlib_jar();
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
        .args(["-Xlambdas=class", "-Xsam-conversions=class"])
        .args(["-classpath", stdlib.to_str().expect("UTF-8 stdlib")])
        .arg(&source)
        .output()
        .expect("run krusty CLI");
    assert!(
        result.status.success(),
        "krusty rejected -Xlambdas=class: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut names = Vec::new();
    collect_classes(&output, &output, &mut names);
    let classes: Vec<(String, Vec<u8>)> = names
        .iter()
        .map(|name| {
            let bytes = std::fs::read(output.join(format!("{name}.class"))).expect("read class");
            (name.clone(), bytes)
        })
        .collect();
    let outcome = common::run_box(&classes, "LKt", &[stdlib]);
    let _ = std::fs::remove_dir_all(work);
    assert_eq!(
        outcome.as_deref(),
        Some("OK"),
        "class-strategy lambdas did not run correctly"
    );
}

/// Compile `source` under `-Xlambdas=class -Xsam-conversions=class` with either compiler.
fn compile_source_with_class_modes(source: &str, reference: bool) -> Vec<(String, Vec<u8>)> {
    let work = common::scratch_dir().expect("allocate class-mode fixture");
    let file = work.join("L.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create output");
    std::fs::write(&file, source).expect("write fixture");
    if reference {
        let args = vec![
            "-d".to_string(),
            output.to_string_lossy().into_owned(),
            "-nowarn".to_string(),
            "-Xlambdas=class".to_string(),
            "-Xsam-conversions=class".to_string(),
            file.to_string_lossy().into_owned(),
        ];
        let (code, stderr) =
            common::kotlinc_compile(&args).expect("reference compiler unavailable");
        assert_eq!(code, 0, "kotlinc rejected the class-mode fixture: {stderr}");
    } else {
        let stdlib = common::stdlib_jar();
        let result = std::process::Command::new(common::krusty_binary())
            .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
            .args(["-Xlambdas=class", "-Xsam-conversions=class"])
            .args(["-classpath", stdlib.to_str().expect("UTF-8 stdlib")])
            .arg(&file)
            .output()
            .expect("run krusty CLI");
        assert!(
            result.status.success(),
            "krusty rejected the class-mode fixture: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let mut names = Vec::new();
    collect_classes(&output, &output, &mut names);
    let classes = names
        .iter()
        .map(|name| {
            let bytes = std::fs::read(output.join(format!("{name}.class"))).expect("read class");
            (name.clone(), bytes)
        })
        .collect();
    let _ = std::fs::remove_dir_all(work);
    classes
}

fn generic_sam_class_name(classes: &[(String, Vec<u8>)]) -> &str {
    let mut matches = classes
        .iter()
        .filter(|(name, _)| name.contains("$genericSam$"));
    let name = matches
        .next()
        .map(|(name, _)| name.as_str())
        .expect("genericSam emits its SAM class");
    assert!(matches.next().is_none(), "genericSam emits one SAM class");
    name
}

/// A lambda converted to a SAM under `-Xsam-conversions=class` is a class whose method IS the
/// lambda body (kotlinc's `sam/lambdaGenericFunInterface` listing): the captured `f` is the
/// synthetic final field `$f` with a generic `Signature`, the method keeps the generic result `T`,
/// and the class names its enclosing method. A forwarding wrapper over a static `lambda$0` has a
/// `$captured$0` field and an erased method instead.
#[test]
fn sam_lambda_class_holds_the_body_and_the_captured_value_like_kotlinc() {
    let source = r#"
fun interface Sam<T> { fun get(): T }
fun <T> genericSam(f: () -> T): Sam<T> = Sam { f() }
fun box(): String {
    val sam = genericSam { "x" }
    val type = sam.javaClass
    val fields = type.declaredFields
    if (fields.map { it.name } != listOf("\$f")) return "fields: " + fields.map { it.name }
    if (!fields[0].isSynthetic) return "field is not synthetic"
    val field = fields[0].genericType.toString()
    if (field != "kotlin.jvm.functions.Function0<T>") return "field type: " + field
    val method = type.getDeclaredMethod("get")
    if (method.genericReturnType.toString() != "T") return "result: " + method.genericReturnType
    if (type.enclosingMethod?.name != "genericSam") return "enclosing: " + type.enclosingMethod
    if (type.declaredMethods.any { it.name.contains("lambda") }) return "forwarding method"
    return if (sam.get() == "x") "OK" else "wrong value"
}
"#;
    let ours = compile_source_with_class_modes(source, false);
    let reference = compile_source_with_class_modes(source, true);
    let sam_class = generic_sam_class_name(&ours);
    assert_eq!(sam_class, generic_sam_class_name(&reference));
    let class_sets = common::ClassSets {
        reference: reference.iter().cloned().collect(),
        krusty: ours.iter().cloned().collect(),
    };
    let (reference_listing, krusty_listing) = class_sets.class_listing(sam_class);
    assert_eq!(
        krusty_listing, reference_listing,
        "generic SAM class ABI differs from kotlinc"
    );

    let stdlib = common::stdlib_jar();
    let ours_result = common::run_box(&ours, "LKt", std::slice::from_ref(&stdlib));
    let reference_result = common::run_box(&reference, "LKt", &[stdlib]);
    assert_eq!(ours_result.as_deref(), Some("OK"));
    assert_eq!(reference_result.as_deref(), Some("OK"));
    assert_eq!(ours_result, reference_result);
}

/// A DELEGATED property's initializer lambda (`val z by lazy { 7 }`) carries the property name, so
/// it cannot share the bare `C$<ordinal>` family with unbound init-block lambdas (where a shared
/// counter once let names collide). kotlinc names it `Deleg$z$2`.
#[test]
fn delegated_property_lambda_takes_the_property_name() {
    let source_text = r#"
fun use(f: () -> Int) = f()
class Deleg {
    val z: Int by lazy { 7 }
    var q = 0
    init {
        q = use { 2 }
    }
}
fun box(): String {
    val d = Deleg()
    return if (d.z == 7 && d.q == 2) "OK" else "fail: ${d.z} ${d.q}"
}
"#;
    let work = common::scratch_dir().expect("allocate delegate class-lambda fixture");
    let source = work.join("L.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create output");
    std::fs::write(&source, source_text).expect("write fixture");
    let stdlib = common::stdlib_jar();
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
        .args(["-Xlambdas=class", "-Xsam-conversions=class"])
        .args(["-classpath", stdlib.to_str().expect("UTF-8 stdlib")])
        .arg(&source)
        .output()
        .expect("run krusty CLI");
    assert!(
        result.status.success(),
        "krusty rejected the delegate fixture: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut names = Vec::new();
    collect_classes(&output, &output, &mut names);
    let mut synthetic: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| name.contains('$'))
        .collect();
    synthetic.sort_unstable();
    assert_eq!(
        synthetic,
        ["Deleg$1", "Deleg$z$2"],
        "delegate initializer lambda must carry the property name"
    );
    let classes: Vec<(String, Vec<u8>)> = names
        .iter()
        .map(|name| {
            let bytes = std::fs::read(output.join(format!("{name}.class"))).expect("read class");
            (name.clone(), bytes)
        })
        .collect();
    let outcome = common::run_box(&classes, "LKt", &[stdlib]);
    let _ = std::fs::remove_dir_all(work);
    assert_eq!(outcome.as_deref(), Some("OK"), "delegate fixture must run");
}

const REFLECTED_LAMBDAS: &str = r#"
fun check(expected: String, obj: Any?) {
    val actual = obj.toString()
    if (actual != expected) throw AssertionError("Expected: $expected, actual: $actual")
}
fun <T> id(): (T) -> T = { t: T -> t }
class Holder<T> {
    fun <V : T> pick(v: V): (List<T>) -> V = fun(t: List<T>): V = v
}
fun box(): String {
    check("() -> kotlin.Unit", { -> })
    check("(kotlin.String) -> kotlin.Long", fun (s: String) = 42.toLong())
    check("kotlin.Int.() -> kotlin.Unit", fun Int.() {})
    val n = 1
    check("() -> kotlin.Int", { -> n })
    check("(T) -> T", id<String>().toString())
    check("(kotlin.collections.List<T>) -> V", Holder<String>().pick("").toString())
    return "OK"
}
"#;

/// kotlin-reflect renders `Lambda.toString()` from the class's `@Metadata`. The class strategy
/// must print the function type, including a receiver and a type parameter, the way kotlinc does.
#[test]
fn class_lambda_to_string_matches_kotlinc() {
    let source = REFLECTED_LAMBDAS;
    let reflect = common::dist_jar("kotlin-reflect.jar").expect("kotlin-reflect.jar");
    let stdlib = common::stdlib_jar();
    let work = common::scratch_dir().expect("allocate class-lambda toString fixture");
    let source_path = work.join("Main.kt");
    std::fs::write(&source_path, source).expect("write fixture");
    let krusty_output = work.join("krusty-out");
    let reference_output = work.join("reference-out");
    std::fs::create_dir_all(&krusty_output).expect("create krusty output");
    let classpath = format!("{}:{}", stdlib.to_string_lossy(), reflect.to_string_lossy());
    let krusty = std::process::Command::new(common::krusty_binary())
        .args(["-d", krusty_output.to_str().expect("UTF-8 output")])
        .args(["-Xlambdas=class", "-no-reflect"])
        .args(["-classpath", &classpath])
        .arg(&source_path)
        .output()
        .expect("run krusty");
    assert!(
        krusty.status.success(),
        "krusty rejected the class-lambda toString fixture: {}",
        String::from_utf8_lossy(&krusty.stderr)
    );
    let reference_args = [
        "-classpath".to_string(),
        classpath,
        "-Xlambdas=class".to_string(),
    ];
    let (code, stderr) = common::kotlinc_compile(
        &std::iter::once(source_path.to_string_lossy().into_owned())
            .chain(reference_args)
            .chain([
                "-d".to_string(),
                reference_output.to_string_lossy().into_owned(),
            ])
            .collect::<Vec<_>>(),
    )
    .expect("kotlinc");
    assert_eq!(
        code, 0,
        "kotlinc rejected the class-lambda toString fixture: {stderr}"
    );
    let runtime = [stdlib, reflect];
    let reference = common::run_box(
        &[],
        "MainKt",
        &[reference_output, runtime[0].clone(), runtime[1].clone()],
    )
    .expect("run kotlinc class-lambda toString fixture");
    let krusty = common::run_box(
        &[],
        "MainKt",
        &[krusty_output, runtime[0].clone(), runtime[1].clone()],
    )
    .expect("run krusty class-lambda toString fixture");
    let _ = std::fs::remove_dir_all(work);
    assert_eq!(reference, "OK", "kotlinc class-lambda toString fixture");
    assert_eq!(
        krusty, reference,
        "class-lambda toString differs from kotlinc"
    );
}

/// The class kotlin-reflect reads is the `@Metadata` record, not only the string `toString()`
/// prints. Every lambda class in the same fixture must carry kotlinc's `k`, `mv`, `xi`, `d1`, and
/// `d2`.
#[test]
fn class_lambda_metadata_matches_kotlinc() {
    let work = common::scratch_dir().expect("allocate class-lambda metadata fixture");
    let source_path = work.join("Main.kt");
    std::fs::write(&source_path, REFLECTED_LAMBDAS).expect("write fixture");
    let krusty_output = work.join("krusty-out");
    let reference_output = work.join("reference-out");
    std::fs::create_dir_all(&krusty_output).expect("create krusty output");
    std::fs::create_dir_all(&reference_output).expect("create kotlinc output");
    let krusty = std::process::Command::new(common::krusty_binary())
        .args(["-d", krusty_output.to_str().expect("UTF-8 output")])
        .args(["-Xlambdas=class"])
        .arg(&source_path)
        .output()
        .expect("run krusty");
    assert!(
        krusty.status.success(),
        "krusty rejected the class-lambda metadata fixture: {}",
        String::from_utf8_lossy(&krusty.stderr)
    );
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_output.to_string_lossy().into_owned(),
        "-Xlambdas=class".to_string(),
        source_path.to_string_lossy().into_owned(),
    ])
    .expect("kotlinc");
    assert_eq!(
        code, 0,
        "kotlinc rejected the class-lambda metadata fixture: {stderr}"
    );
    let mut krusty_classes = Vec::new();
    let mut reference_classes = Vec::new();
    collect_classes(&krusty_output, &krusty_output, &mut krusty_classes);
    collect_classes(&reference_output, &reference_output, &mut reference_classes);
    let lambdas = |classes: Vec<String>| {
        classes
            .into_iter()
            .filter(|name| name.contains('$'))
            .collect::<Vec<_>>()
    };
    let krusty_lambdas = lambdas(krusty_classes);
    let reference_lambdas = lambdas(reference_classes);
    assert_eq!(
        krusty_lambdas, reference_lambdas,
        "lambda class names differ from kotlinc"
    );
    for name in &reference_lambdas {
        let ours = std::fs::read(krusty_output.join(format!("{name}.class"))).expect("read krusty");
        let theirs =
            std::fs::read(reference_output.join(format!("{name}.class"))).expect("read kotlinc");
        assert_eq!(
            common::kotlin_metadata::kotlin_metadata_ints(&ours),
            common::kotlin_metadata::kotlin_metadata_ints(&theirs),
            "{name}: @Metadata header differs from kotlinc"
        );
        assert_eq!(
            common::raw_kotlin_metadata(&ours),
            common::raw_kotlin_metadata(&theirs),
            "{name}: @Metadata payload differs from kotlinc"
        );
    }
    let _ = std::fs::remove_dir_all(work);
}

/// A lambda class declares kotlinc's typed `invoke` (`invoke(ILToken;)Ljava/lang/Integer;`, a
/// `Unit` lambda's `invoke()V`) beside the erased `FunctionN.invoke` bridge, and its `@Metadata`
/// names that method. An unbounded `T` erases the typed `invoke` to the interface slot itself, so
/// there is no bridge. Each class's `invoke` methods and header must equal kotlinc's.
const METADATA_SOURCE: &str = r#"
class Token(val n: Int)
fun plain(): Any = { x: Int, t: Token -> x + t.n }
fun extension(): Any = fun String.(s: String?): Long = 42L
fun <T : Comparable<T>> generic(): Any = { t: T -> t }
fun capturing(base: Token): Any = { y: Int -> base.n + y }
fun unitResult(): Any = { -> }
fun nullable(): Any = { x: Int? -> x }
fun <T> erased(): Any = { t: T -> t }
"#;

/// A class's `invoke` methods (access, descriptor, signature), its `@Metadata` integer elements
/// (`mv`, `k`, `xi`), and its `d1`/`d2` payload.
type InvokeShape = (
    Vec<String>,
    Option<Vec<(String, Vec<i32>)>>,
    Option<(Vec<u8>, Vec<String>)>,
);

fn class_mode_metadata(
    source_text: &str,
    classes: &[&str],
    compile: impl FnOnce(&Path, &Path),
) -> Vec<InvokeShape> {
    let work = common::scratch_dir().expect("allocate class-lambda metadata fixture");
    let source = work.join("M.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create output");
    std::fs::write(&source, source_text).expect("write fixture");
    compile(&source, &output);
    let headers = classes
        .iter()
        .map(|class| {
            let bytes = std::fs::read(output.join(format!("{class}.class")))
                .unwrap_or_else(|_| panic!("{class} was not emitted"));
            let invokes = common::member_table(&bytes)
                .into_iter()
                .filter(|member| member.contains(" invoke("))
                .collect();
            (
                invokes,
                common::kotlin_metadata::kotlin_metadata_ints(&bytes),
                common::kotlin_metadata::raw_kotlin_metadata(&bytes),
            )
        })
        .collect();
    let _ = std::fs::remove_dir_all(work);
    headers
}

/// Compile `source` with both compilers under `-Xlambdas=class` and compare the headers of the
/// lambda `classes`.
fn assert_class_lambda_invoke_matches_kotlinc(source: &str, classes: &[&str]) {
    let reference = class_mode_metadata(source, classes, |source, output| {
        let args = vec![
            "-d".to_string(),
            output.to_string_lossy().into_owned(),
            "-nowarn".to_string(),
            "-Xlambdas=class".to_string(),
            source.to_string_lossy().into_owned(),
        ];
        let (code, stderr) =
            common::kotlinc_compile(&args).expect("reference compiler unavailable");
        assert_eq!(code, 0, "kotlinc rejected the metadata fixture: {stderr}");
    });
    let ours = class_mode_metadata(source, classes, |source, output| {
        let stdlib = common::stdlib_jar();
        let result = std::process::Command::new(common::krusty_binary())
            .args(["-d", output.to_str().expect("UTF-8 output")])
            .args(["-Xlambdas=class"])
            .args(["-classpath", stdlib.to_str().expect("UTF-8 stdlib")])
            .arg(source)
            .output()
            .expect("run krusty CLI");
        assert!(
            result.status.success(),
            "krusty rejected the metadata fixture: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    });
    for ((class, expected), emitted) in classes.iter().zip(&reference).zip(&ours) {
        assert!(expected.1.is_some(), "kotlinc {class} carries no @Metadata");
        assert_eq!(
            emitted, expected,
            "{class}: invoke or @Metadata differs from kotlinc"
        );
    }
}

#[test]
fn class_lambda_typed_invoke_matches_kotlinc() {
    assert_class_lambda_invoke_matches_kotlinc(
        METADATA_SOURCE,
        &[
            "MKt$plain$1",
            "MKt$extension$1",
            "MKt$generic$1",
            "MKt$capturing$1",
            "MKt$unitResult$1",
            "MKt$nullable$1",
            "MKt$erased$1",
        ],
    );
}

/// A builder-inferred lambda's function type names a type parameter of the library function that
/// inferred it (`buildSet`'s element), which is not in the lambda's scope. kotlinc approximates
/// the declaration; the class must still be emitted with kotlinc's record.
#[test]
fn builder_inferred_class_lambda_metadata_matches_kotlinc() {
    let source = r#"
fun <R, C : MutableCollection<in R>> flatMapTo1(destination: C, transform: (List<String>) -> Iterable<R>) {}
fun build(): Any = buildSet { flatMapTo1(this) { it } }
"#;
    assert_class_lambda_invoke_matches_kotlinc(source, &["MKt$build$1$1"]);
}

/// The lambda names the function's `T : Number`, which shadows the class's `T : CharSequence`.
/// The record must carry the function's parameter, chosen by identity rather than by spelling.
#[test]
fn shadowed_type_parameter_class_lambda_metadata_matches_kotlinc() {
    let source = r#"
class Outer<T : CharSequence> {
    fun <T : Number> inner(): Any = { x: T -> x }
    fun outer(): Any = { x: T -> x }
}
"#;
    assert_class_lambda_invoke_matches_kotlinc(source, &["Outer$inner$1", "Outer$outer$1"]);
}

/// Compile `source` (file `B.kt`) with both compilers under `-Xlambdas=class` and require every
/// class kotlinc writes to be byte-identical: the lambda classes extend `Lambda`, hold the body in
/// their typed `invoke`, and the callers construct them.
fn assert_class_mode_identical_to_kotlinc(source: &str) {
    assert_lambda_mode_identical_to_kotlinc(source, "class");
}

fn assert_lambda_mode_identical_to_kotlinc(source: &str, mode: &str) {
    let work = common::scratch_dir().expect("allocate class-lambda byte fixture");
    let source_path = work.join("B.kt");
    std::fs::write(&source_path, source).expect("write fixture");
    let krusty_output = work.join("krusty-out");
    let reference_output = work.join("reference-out");
    std::fs::create_dir_all(&krusty_output).expect("create krusty output");
    std::fs::create_dir_all(&reference_output).expect("create kotlinc output");
    let stdlib = common::stdlib_jar();
    let krusty = std::process::Command::new(common::krusty_binary())
        .args(["-d", krusty_output.to_str().expect("UTF-8 output")])
        // This isolated byte fixture supplies its complete stdlib classpath and uses no
        // reflection. Do not make its local run depend on a kotlin-reflect distribution jar.
        .arg("-no-reflect")
        .arg(format!("-Xlambdas={mode}"))
        .args(["-classpath", stdlib.to_str().expect("UTF-8 stdlib")])
        .arg(&source_path)
        .output()
        .expect("run krusty");
    assert!(
        krusty.status.success(),
        "krusty rejected the class-lambda byte fixture: {}",
        String::from_utf8_lossy(&krusty.stderr)
    );
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_output.to_string_lossy().into_owned(),
        format!("-Xlambdas={mode}"),
        source_path.to_string_lossy().into_owned(),
    ])
    .expect("kotlinc");
    assert_eq!(
        code, 0,
        "kotlinc rejected the class-lambda byte fixture: {stderr}"
    );
    let mut krusty_classes = Vec::new();
    let mut reference_classes = Vec::new();
    collect_classes(&krusty_output, &krusty_output, &mut krusty_classes);
    collect_classes(&reference_output, &reference_output, &mut reference_classes);
    krusty_classes.sort();
    reference_classes.sort();
    assert_eq!(
        krusty_classes, reference_classes,
        "class set differs from kotlinc"
    );
    let differing = reference_classes
        .iter()
        .filter(|name| {
            let ours =
                std::fs::read(krusty_output.join(format!("{name}.class"))).expect("read krusty");
            let theirs = std::fs::read(reference_output.join(format!("{name}.class")))
                .expect("read kotlinc");
            ours != theirs
        })
        .cloned()
        .collect::<Vec<_>>();
    let _ = std::fs::remove_dir_all(work);
    assert_eq!(
        differing,
        Vec::<String>::new(),
        "classes differ from kotlinc"
    );
}

/// Each lambda shape becomes kotlinc's `Lambda` subclass: a singleton, captured values in final
/// synthetic fields, a capture of the enclosing function's type parameter (`TT;`), a receiver
/// lambda (its guard names `$this$<label>`), an anonymous function and a labeled return (whose
/// unreachable tail interns nothing), lambdas nested in a lambda (the inner one encloses the outer
/// class's `invoke`), and lambdas initializing object and class properties.
const CLASS_LAMBDA_SHAPES: &str = r#"
package p

fun <T> go(f: () -> T): T = f()
fun go2(f: (Int, String) -> Unit) = f(1, "a")
fun goR(f: String.(Int) -> Unit) = "r".f(2)

fun nested(x: Int): Int = go { go { x + 1 } }
fun unitLambda() = go2 { a, b -> println("$a$b") }
fun receiver() = goR { println(length + it) }
fun <T> generic(t: T): () -> T = { t }
val prop: (Int) -> Int = { it * 2 }
class K {
  val f: () -> String = { toString() }
  fun m(s: String) = go { s + this }
  companion object { val g = { 42 } }
}
object O { val h = { "o" } }
fun local(): Int {
  fun inner(y: Int) = go { y }
  return inner(3)
}
fun stored(): List<() -> Int> = listOf({ 1 }, { 2 })
fun nothing(): () -> Nothing = { throw IllegalStateException() }
fun anon() = go(fun(): Int { return 5 })
fun labeled() = go lbl@{ return@lbl 7 }
"#;

#[test]
fn class_lambda_shapes_are_identical_to_kotlinc() {
    assert_class_mode_identical_to_kotlinc(CLASS_LAMBDA_SHAPES);
}

/// A local function declared and called by the lambda belongs to the lambda class beside
/// `invoke`; retaining it on the facade is both a byte mismatch and a private-owner access bug.
#[test]
fn class_lambda_owns_local_function_bytes_like_kotlinc() {
    assert_class_mode_identical_to_kotlinc(
        r#"
fun use(f: (Int) -> Int): Int = f(3)
fun local(seed: Int): Int = use { value ->
    fun add(delta: Int): Int = value + seed + delta
    add(4)
}
fun box(): String = if (local(5) == 12) "OK" else "fail"
"#,
    );
}

/// `FunctionN`'s packed `Object[]` bridge is a supported class representation, so arity 23 must
/// take the same IR-owned class path as the numbered function interfaces.
#[test]
fn high_arity_class_lambda_bytes_match_kotlinc() {
    assert_class_mode_identical_to_kotlinc(
        r#"
fun high(seed: Int): Any = {
    p00: Int, p01: Int, p02: Int, p03: Int, p04: Int, p05: Int,
    p06: Int, p07: Int, p08: Int, p09: Int, p10: Int, p11: Int,
    p12: Int, p13: Int, p14: Int, p15: Int, p16: Int, p17: Int,
    p18: Int, p19: Int, p20: Int, p21: Int, p22: Int ->
    seed + p00 + p01 + p02 + p03 + p04 + p05 + p06 + p07 + p08 + p09 + p10 +
        p11 + p12 + p13 + p14 + p15 + p16 + p17 + p18 + p19 + p20 + p21 + p22
}
"#,
    );
}

/// A lambda copied into a `$default` body keeps one declaration-owned class and its exact
/// enclosure instead of reaching the emitter's legacy class shim.
#[test]
fn default_argument_class_lambda_bytes_match_kotlinc() {
    assert_class_mode_identical_to_kotlinc(
        r#"
fun use(seed: Int, f: () -> Int = { seed + 1 }): Int = f()
fun box(): String = if (use(4) == 5) "OK" else "fail"
"#,
    );
}

// The existing whole portable input already owns its runtime-corpus entry. These classfile
// comparisons additionally pin the constructor receiver's complete ABI in both lambda strategies.
#[test]
fn constructor_prefix_receiver_matches_complete_reference_bytes_in_both_lambda_modes() {
    let source = include_str!(
        "../src/fir/body_check/local_class_tests/fixtures/localSuperclassOuterCapture.kt"
    );
    for mode in ["indy", "class"] {
        assert_lambda_mode_identical_to_kotlinc(source, mode);
    }
}

/// A lifted suspend lambda whose body builds an unrealized nested suspend lambda (such as an
/// inlined `crossinline` suspend lambda) cannot become a `SuspendLambda` class or a synchronous
/// `kotlin.jvm.internal.Lambda` class. Under `-Xlambdas=class`, it stays on `invokedynamic` and
/// executes with parity against `kotlinc`.
#[test]
fn crossinline_suspend_lambda_runs_under_class_lambda_mode() {
    const CROSSINLINE_SUSPEND_SOURCE: &str = r#"
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

private val pending = mutableListOf<Continuation<Unit>>()

private suspend fun yieldStep() {
    suspendCoroutineUninterceptedOrReturn<Unit> { cont ->
        pending.add(cont)
        COROUTINE_SUSPENDED
    }
}

private suspend fun <T> myCoroutineScope(block: suspend () -> T): T = block()

private suspend fun <T> myAsync(shouldYield: Boolean, block: suspend () -> T): T {
    if (shouldYield) yieldStep()
    return block()
}

private suspend inline fun <T, U> List<T>.mapConcurrent(
    shouldYield: Boolean,
    crossinline transform: suspend (T) -> U,
): List<U> =
    myCoroutineScope {
        map {
            myAsync(shouldYield) { transform(it) }
        }
    }

private fun <T> runSuspend(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    while (outcome == null && pending.isNotEmpty()) {
        val next = pending.removeAt(0)
        next.resume(Unit)
    }
    return outcome!!.getOrThrow()
}

private class Packer(private val prefix: String) {
    private fun pack(item: String, tag: String?): String =
        if (tag == null) "$prefix:$item" else "$prefix:$item[$tag]"

    fun packAll(items: List<String>, special: String, shouldYield: Boolean): List<String> =
        runSuspend {
            items.mapConcurrent(shouldYield) { item ->
                if (shouldYield) yieldStep()
                val tag = if (item == special) "S" else null
                pack(item, tag)
            }
        }
}

fun box(): String {
    val packer = Packer("p")
    val expected = listOf("p:a", "p:b[S]", "p:c")
    val immediate = packer.packAll(listOf("a", "b", "c"), "b", shouldYield = false)
    if (immediate != expected) return "Fail immediate: $immediate"
    val suspended = packer.packAll(listOf("a", "b", "c"), "b", shouldYield = true)
    if (suspended != expected) return "Fail suspended: $suspended"
    return "OK"
}
"#;
    let source = CROSSINLINE_SUSPEND_SOURCE;
    let stdlib = common::stdlib_jar();
    let work = common::scratch_dir().expect("allocate crossinline suspend fixture");
    let source_path = work.join("CrossinlineSuspend.kt");
    std::fs::write(&source_path, source).expect("write crossinline suspend fixture");

    for (lambda_strategy, sam_strategy) in [("class", "class"), ("indy", "indy")] {
        let krusty_out = work.join(format!("krusty-{lambda_strategy}-{sam_strategy}"));
        std::fs::create_dir_all(&krusty_out).expect("create krusty output");
        let output = std::process::Command::new(common::krusty_binary())
            .args([
                "-d",
                krusty_out.to_str().expect("UTF-8 output"),
                "-no-reflect",
                &format!("-Xlambdas={lambda_strategy}"),
                &format!("-Xsam-conversions={sam_strategy}"),
            ])
            .arg(&source_path)
            .output()
            .expect("run krusty CLI");
        assert!(
            output.status.success(),
            "krusty rejected crossinline suspend fixture under lambda={lambda_strategy}, sam={sam_strategy}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let outcome = common::run_box(&[], "CrossinlineSuspendKt", &[krusty_out, stdlib.clone()])
            .expect("run krusty crossinline suspend fixture");
        assert_eq!(
            outcome, "OK",
            "krusty lambda={lambda_strategy}, sam={sam_strategy}"
        );
    }

    let reference_out = work.join("reference-class");
    let reference_args = [
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-Xlambdas=class".to_string(),
        "-Xsam-conversions=class".to_string(),
        source_path.to_string_lossy().into_owned(),
    ];
    let (code, stderr) = common::kotlinc_compile(&reference_args).expect("reference compiler");
    assert_eq!(code, 0, "kotlinc rejected crossinline suspend: {stderr}");
    let reference = common::run_box(&[], "CrossinlineSuspendKt", &[reference_out, stdlib])
        .expect("run kotlinc crossinline suspend fixture");
    assert_eq!(reference, "OK");

    let _ = std::fs::remove_dir_all(work);
}
