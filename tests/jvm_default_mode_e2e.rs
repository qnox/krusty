//! `-jvm-default`: the JVM shape an interface's members with bodies are compiled into.
//!
//! Every assertion here is measured against the reference kotlinc, not asserted from the spec: the
//! three modes differ in which classes exist, which methods are abstract, and what `@Metadata`
//! records, and only a differential catches a shape that is plausible but not what kotlinc emits.

use super::common;

use krusty_jvm::ir_emit::JvmDefaultMode;
use std::path::Path;

/// An interface exercising every member kind whose realization `-jvm-default` changes: a property
/// with a default getter, a method with a body, a method with a default parameter value (which adds
/// a `$default` stub), and an abstract method that must stay abstract in all three modes.
const INTERFACE_SOURCE: &str = r#"
interface I {
    val x: Int get() = 1
    fun f(): String = "f" + x
    fun g(a: Int = 5): String = "g$a"
    fun abs(): Int
}

class C : I {
    override fun abs(): Int = 7
}

fun box(): String {
    val c: I = C()
    return if (c.f() == "f1" && c.g() == "g5" && c.x == 1 && c.abs() == 7) "OK" else "fail"
}
"#;

const HOLDER_BYTE_SOURCE: &str = r#"
interface AuditI<T> {
    fun echo(value: T): T = value
    fun text(value: String): String = value
    val answer: Int get() = 42
}

class AuditC : AuditI<String>
"#;

fn class_names(classes: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut names: Vec<String> = classes.iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    names
}

fn collect_classes(root: &Path, dir: &Path, classes: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).expect("read compiler output") {
        let path = entry.expect("read compiler output entry").path();
        if path.is_dir() {
            collect_classes(root, &path, classes);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("class") {
            let name = path
                .strip_prefix(root)
                .expect("class below output root")
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            classes.push((name, std::fs::read(path).expect("read emitted class")));
        }
    }
}

fn compile(mode: JvmDefaultMode) -> Vec<(String, Vec<u8>)> {
    compile_source(mode, INTERFACE_SOURCE, "I")
}

fn compile_source(mode: JvmDefaultMode, source_text: &str, stem: &str) -> Vec<(String, Vec<u8>)> {
    compile_sources(mode, &[(stem, source_text)])
}

fn compile_sources(mode: JvmDefaultMode, sources: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    let flag = match mode {
        JvmDefaultMode::Enable => "enable",
        JvmDefaultMode::NoCompatibility => "no-compatibility",
        JvmDefaultMode::Disable => "disable",
    };
    let work = common::scratch_dir().expect("allocate krusty fixture");
    let output = work.join("out");
    let source_paths = sources
        .iter()
        .map(|(stem, source_text)| {
            let source = work.join(format!("{stem}.kt"));
            std::fs::write(&source, source_text).expect("write krusty fixture");
            source
        })
        .collect::<Vec<_>>();
    let mut command = std::process::Command::new(common::krusty_binary());
    command
        .args(["-d", output.to_str().expect("UTF-8 output")])
        .arg(format!("-jvm-default={flag}"));
    let result = command.args(&source_paths).output().expect("run krusty");
    assert!(
        result.status.success(),
        "krusty failed under {mode:?}: stdout={} stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    classes.sort_by(|left, right| left.0.cmp(&right.0));
    let _ = std::fs::remove_dir_all(work);
    classes
}

fn compile_module_to(
    mode: JvmDefaultMode,
    source_text: &str,
    stem: &str,
    output: &Path,
    classpath: Option<&Path>,
) {
    let flag = match mode {
        JvmDefaultMode::Enable => "enable",
        JvmDefaultMode::NoCompatibility => "no-compatibility",
        JvmDefaultMode::Disable => "disable",
    };
    let source = output
        .parent()
        .expect("module output parent")
        .join(format!("{stem}.kt"));
    std::fs::write(&source, source_text).expect("write module source");
    let mut command = std::process::Command::new(common::krusty_binary());
    command
        .args(["-d", output.to_str().expect("UTF-8 output")])
        .arg(format!("-jvm-default={flag}"));
    if let Some(classpath) = classpath {
        command.args(["-classpath", classpath.to_str().expect("UTF-8 classpath")]);
    }
    let result = command.arg(&source).output().expect("run krusty module");
    assert!(
        result.status.success(),
        "krusty module {stem} failed under {mode:?}: stdout={} stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

fn compile_reference(flag: &str) -> Vec<(String, Vec<u8>)> {
    compile_reference_source(flag, INTERFACE_SOURCE, "I")
}

fn compile_reference_source(flag: &str, source_text: &str, stem: &str) -> Vec<(String, Vec<u8>)> {
    compile_reference_sources(flag, &[(stem, source_text)])
}

fn compile_reference_sources(flag: &str, sources: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    let work = common::scratch_dir().expect("allocate kotlinc fixture");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create kotlinc output");
    let source_paths = sources
        .iter()
        .map(|(stem, source_text)| {
            let source = work.join(format!("{stem}.kt"));
            std::fs::write(&source, source_text).expect("write kotlinc fixture");
            source
        })
        .collect::<Vec<_>>();
    let mut args = vec![
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        format!("-jvm-default={flag}"),
    ];
    args.extend(
        source_paths
            .iter()
            .map(|source| source.to_string_lossy().into_owned()),
    );
    let (code, stderr) = common::kotlinc_compile(&args).expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc failed under {flag}: {stderr}");
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    classes.sort_by(|left, right| left.0.cmp(&right.0));
    let _ = std::fs::remove_dir_all(work);
    classes
}

fn public_method_shape(
    classes: &[(String, Vec<u8>)],
    class_name: &str,
) -> Vec<(String, String, u16)> {
    let bytes = classes
        .iter()
        .find_map(|(name, bytes)| (name == class_name).then_some(bytes))
        .unwrap_or_else(|| panic!("missing {class_name}.class"));
    let class = krusty::jvm::classreader::parse_class(bytes)
        .unwrap_or_else(|_| panic!("parse {class_name}.class"));
    let mut methods = class
        .methods
        .iter()
        .filter(|method| method.is_public())
        .map(|method| {
            (
                method.name.clone(),
                method.descriptor.clone(),
                method.access,
            )
        })
        .collect::<Vec<_>>();
    methods.sort();
    methods
}

/// Compare the published class/member ABI while deliberately excluding constant-pool layout and
/// debug tables. Those byte-layout choices are not Kotlin or JVM conformance and may change without
/// affecting any compiler consumer; descriptors, generic signatures, annotations, flags, nesting,
/// and declaration order are observable and therefore remain exact.
fn assert_class_abi_matches(ours: &[u8], reference: &[u8], class_name: &str) {
    let ours = krusty::jvm::classreader::parse_class(ours)
        .unwrap_or_else(|_| panic!("parse krusty {class_name}.class"));
    let reference = krusty::jvm::classreader::parse_class(reference)
        .unwrap_or_else(|_| panic!("parse kotlinc {class_name}.class"));
    assert_eq!(ours.access, reference.access, "{class_name} class flags");
    assert_eq!(ours.this_class, reference.this_class, "{class_name} name");
    assert_eq!(
        ours.super_class, reference.super_class,
        "{class_name} superclass"
    );
    assert_eq!(
        ours.interfaces.to_vec(),
        reference.interfaces.to_vec(),
        "{class_name} interfaces"
    );
    assert_eq!(
        ours.signature, reference.signature,
        "{class_name} generic signature"
    );
    assert_eq!(ours.fields, reference.fields, "{class_name} fields");
    assert_eq!(ours.methods, reference.methods, "{class_name} methods");
    assert_eq!(
        ours.inner_classes, reference.inner_classes,
        "{class_name} nesting"
    );
}

/// kotlinc's own default emits both the interface default methods AND the `$DefaultImpls`
/// compatibility copy, so krusty's default must keep producing that class.
#[test]
fn enable_keeps_the_default_impls_compatibility_class() {
    let names = class_names(&compile(JvmDefaultMode::Enable));
    assert!(
        names.iter().any(|name| name == "I$DefaultImpls"),
        "`enable` keeps the compatibility holder: {names:?}"
    );
}

/// `enable` is a three-part compatibility surface, all measured against kotlinc: the interface keeps
/// its default methods and gains a `public static synthetic access$<name>$jd` bridge per
/// non-private body; the holder's statics FORWARD to those bridges; and every implementing class
/// gets an `ACC_BRIDGE` forwarder override per inherited default. A shape-level diff of all three
/// classes catches a member emitted with the right name but the wrong owner, flags, or realization.
#[test]
fn enable_public_method_realization_matches_kotlinc() {
    let ours = compile(JvmDefaultMode::Enable);
    let reference = compile_reference("enable");
    for class_name in ["I", "I$DefaultImpls", "C"] {
        assert_eq!(
            public_method_shape(&ours, class_name),
            public_method_shape(&reference, class_name),
            "{class_name} diverges under -jvm-default=enable"
        );
    }
}

/// The `enable` holder is a published ABI class exactly like the `disable` one: generic receiver
/// signatures, the `@java.lang.Deprecated` marker kotlinc puts on each forward, parameter
/// annotations, debug tables, `InnerClasses`, and the synthetic Kotlin metadata record all have to
/// match, or a consumer compiled against kotlinc's holder reads a different ABI from krusty's.
#[test]
fn the_enable_holder_is_byte_identical_to_kotlinc() {
    let ours = compile_source(JvmDefaultMode::Enable, HOLDER_BYTE_SOURCE, "Audit");
    let reference = compile_reference_source("enable", HOLDER_BYTE_SOURCE, "Audit");
    let ours = ours
        .iter()
        .find_map(|(name, bytes)| (name == "AuditI$DefaultImpls").then_some(bytes))
        .expect("krusty AuditI$DefaultImpls.class");
    let reference = reference
        .iter()
        .find_map(|(name, bytes)| (name == "AuditI$DefaultImpls").then_some(bytes))
        .expect("kotlinc AuditI$DefaultImpls.class");
    assert_eq!(ours, reference);
}

/// A defaulted interface member's `$default` stub carries kotlinc's super-call guard, in BOTH modes.
///
/// `super<I>.m()` is a real Kotlin call site, so the marker parameter is genuinely non-null there and
/// the stub must throw — exactly as for an open class. The guard therefore belongs on whichever class
/// carries the mask-expanding body: the INTERFACE under `enable`, the `$DefaultImpls` holder under
/// `disable`. (Under `enable` the holder's copy is a thin forward and correctly carries no guard; the
/// body it forwards to does the checking.)
///
/// Compared as an OPCODE sequence rather than as class bytes: the guard's placement is the fact under
/// test, while the two compilers still intern the pool in a different order around it.
#[test]
fn a_defaulted_interface_member_guards_its_stub_in_both_modes() {
    const SOURCE: &str = "interface GuardI { fun m(a: Int = 1): Int = a }\nclass GuardC : GuardI\n";
    const DESCRIPTOR: &str = "(LGuardI;IILjava/lang/Object;)I";
    for (mode, flag, carrier) in [
        (JvmDefaultMode::Enable, "enable", "GuardI"),
        (JvmDefaultMode::Disable, "disable", "GuardI$DefaultImpls"),
    ] {
        let ours = compile_source(mode, SOURCE, "Guard");
        let reference = compile_reference_source(flag, SOURCE, "Guard");
        let opcodes = |classes: &[(String, Vec<u8>)], who: &str| {
            let bytes = classes
                .iter()
                .find_map(|(name, bytes)| (name == carrier).then_some(bytes.clone()))
                .unwrap_or_else(|| panic!("{who} {carrier}.class under {flag}"));
            let code = krusty::jvm::classreader::read_method_code(&bytes, "m$default", DESCRIPTOR)
                .unwrap_or_else(|| panic!("{who} {carrier}.m$default under {flag}"));
            code.code
        };
        let ours = opcodes(&ours, "krusty");
        let reference = opcodes(&reference, "kotlinc");
        assert_eq!(
            ours.len(),
            reference.len(),
            "{carrier}.m$default must have kotlinc's body length under -jvm-default={flag} \
             (a missing guard is 14 bytes short): {ours:?} vs {reference:?}"
        );
        // Opcodes only: a `new`/`ldc`/`invoke*` operand is a pool index, and the two compilers intern
        // the pool in a different order. The guard is the leading `aload_3; ifnull` pair.
        assert_eq!(
            ours[0], 0x2d,
            "the stub must open by loading the marker: {ours:?}"
        );
        assert_eq!(
            ours[1], 0xc6,
            "the marker load must be followed by ifnull: {ours:?}"
        );
        assert_eq!(
            &ours[..2],
            &reference[..2],
            "{carrier}.m$default must open exactly as kotlinc's does under -jvm-default={flag}"
        );
    }
}

/// A sub-interface that declares NOTHING still republishes the compatibility surface for every
/// default it inherits: its own `access$…$jd` bridge (an `invokespecial` through itself, resolving
/// to the inherited default method) and its own `$DefaultImpls` holder forwarding to that bridge.
/// Without these, a legacy consumer naming `B$DefaultImpls.f` links against a class that exists in
/// kotlinc's output but not krusty's.
#[test]
fn an_empty_subinterface_republishes_the_inherited_compat_surface() {
    const SOURCE: &str =
        "interface A { fun f(): String = \"A.f\" }\ninterface B : A\nclass C : B\n";
    let ours = compile_source(JvmDefaultMode::Enable, SOURCE, "Sub");
    let reference = compile_reference_source("enable", SOURCE, "Sub");
    assert_eq!(
        class_names(&ours),
        class_names(&reference),
        "class set diverges for an empty sub-interface under -jvm-default=enable"
    );
    for class_name in ["B", "B$DefaultImpls", "C"] {
        assert_eq!(
            public_method_shape(&ours, class_name),
            public_method_shape(&reference, class_name),
            "{class_name} diverges for an empty sub-interface under -jvm-default=enable"
        );
    }
}

/// A `suspend` default member's forwarder must keep the CPS shape: kotlinc's implementing-class
/// forwarder is `s(Continuation)Object` (`ACC_BRIDGE`), never the semantic `s()I` — a forwarder
/// built from the declared signature names a method the interface does not have, and the class
/// then calls a `NoSuchMethodError` into existence. Compared against kotlinc on the class only,
/// in BOTH modes that forward (the `disable` forwarder shape was broken the same way): the
/// interface's own `s$suspendImpl` indirection is a separate, pre-existing suspend gap.
#[test]
fn a_suspend_default_member_forwarder_keeps_its_cps_shape() {
    const SOURCE: &str = "interface S1 { suspend fun s(): Int = 1 }\nclass SC : S1\n";
    for (mode, flag) in [
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::Disable, "disable"),
    ] {
        let ours = compile_source(mode, SOURCE, "Susp");
        let reference = compile_reference_source(flag, SOURCE, "Susp");
        assert_eq!(
            public_method_shape(&ours, "SC"),
            public_method_shape(&reference, "SC"),
            "the suspend forwarder shape diverges under -jvm-default={flag}"
        );
    }
}

/// An inherited default whose JVM name collides with a property ACCESSOR of the implementing
/// class must still get its forwarder unless the accessor IS the override (same full descriptor).
/// Suppressing by name alone broke both directions, measured on kotlinc: a `val` emits no setter,
/// so `setX(I)V` still needs its forwarder (dropping it left the class abstract —
/// `AbstractMethodError` under `disable`); and `getX()Ljava/lang/String;` (the accessor) legally
/// COEXISTS with the `getX()I` forwarder, since the JVM keys methods on the full descriptor.
#[test]
fn a_property_accessor_name_does_not_swallow_an_inherited_default() {
    for (name, source) in [
        (
            "val does not stand in for an inherited setter",
            "interface I { fun setX(v: Int) { } }\n\
             class C : I { val x: Int = 1 }\n\
             fun box(): String { val c: I = C(); c.setX(5); return if (C().x == 1) \"OK\" else \"fail\" }\n",
        ),
        (
            "distinct-return accessor coexists with the forwarder",
            "interface I { fun getX(): Int = 1 }\n\
             class C : I { val x: String = \"s\" }\n\
             fun box(): String { val c: I = C(); return if (c.getX() == 1 && C().x == \"s\") \"OK\" else \"fail\" }\n",
        ),
    ] {
        for mode in [JvmDefaultMode::Disable, JvmDefaultMode::Enable] {
            let classes = compile_source(mode, source, "T");
            let box_class = common::find_box_class(&classes)
                .unwrap_or_else(|| panic!("{name} ({mode:?}): no box class emitted"));
            let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
                .unwrap_or_else(|| panic!("{name} ({mode:?}): JVM unavailable"));
            assert_eq!(result, "OK", "{name} under {mode:?}");
        }
    }
}

/// The same inheritance shapes the `disable` table runs, under `enable`: forwarder overrides,
/// diamond selection, transitive inheritance, and interface `super` calls all change realization
/// with the mode, and each of these failed at RUN time in some emitter state, not at compile time.
#[test]
fn every_inheritance_shape_runs_under_enable() {
    for (name, source, expected) in [
        (
            "direct",
            "interface I { fun f(): String = \"I.f\" }\n             class C : I\n             fun box(): String = if (C().f() == \"I.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            "transitive",
            "interface A { fun f(): String = \"A.f\" }\n             interface B : A\n             class C : B\n             fun box(): String { val c: A = C(); return if (c.f() == \"A.f\") \"OK\" else \"fail\" }\n",
            "OK",
        ),
        (
            "generic override",
            "interface I<T> { fun f(t: T): String = \"I.f\" }\n             class C : I<String> { override fun f(t: String): String = \"C.f\" }\n             fun box(): String = if (C().f(\"x\") == \"C.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            "enum",
            "interface I { fun f(): String = \"I.f\" }\n             enum class E : I { A, B }\n             fun box(): String = if (E.A.f() == \"I.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            "super call",
            "interface I { fun f(): String = \"I.f\" }\n             class C : I { override fun f(): String = \"C+\" + super.f() }\n             fun box(): String = if (C().f() == \"C+I.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            "overload, one overridden",
            "interface I { fun f(x: String): String = \"I:$x\"\n                           fun f(x: Int): String = \"I:$x\" }\n             class C : I { override fun f(x: Int): String = \"C:$x\" }\n             fun box(): String { val c: I = C()\n               return if (c.f(\"a\") == \"I:a\" && c.f(1) == \"C:1\") \"OK\" else \"fail\" }\n",
            "OK",
        ),
        (
            "diamond, most derived wins",
            "interface A { fun f(): String = \"A.f\" }\n             interface B : A { override fun f(): String = \"B.f\" }\n             interface D : A\n             class C : D, B\n             fun box(): String = if (C().f() == \"B.f\") \"OK\" else \"fail: \" + C().f()\n",
            "OK",
        ),
        (
            "private member",
            "interface I { private fun h(): String = \"h\"; fun f(): String = h() + \"!\" }\n             class C : I\n             fun box(): String = if (C().f() == \"h!\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            // A sub-interface overriding with an interface `super` call: the body compiles to a
            // direct `invokespecial A.f` from B's default method, and the class forwards to B.
            "sub-interface super chain",
            "interface A { fun f(): String = \"A.f\" }\n             interface B : A { override fun f(): String = \"B+\" + super.f() }\n             class C : B\n             fun box(): String = if (C().f() == \"B+A.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
    ] {
        let classes = compile_source(JvmDefaultMode::Enable, source, "T");
        let box_class = common::find_box_class(&classes)
            .unwrap_or_else(|| panic!("{name}: no box class emitted"));
        let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
            .unwrap_or_else(|| panic!("{name}: JVM unavailable for the enable behavior test"));
        assert_eq!(result, expected, "{name}");
    }
}

/// THE risk this mode models: krusty's `enable` metadata advertises the full compatibility
/// realization (`jvmClassFlags` = 3), and a kotlinc-compiled downstream module in `disable` mode
/// trusts it — measured, its class forwarders are `invokespecial` on the dependency's default
/// methods and its omitted-default call sites `invokestatic` the dependency's interface-side
/// `$default` stub, while the `$DefaultImpls` holder remains the linking surface for
/// already-compiled legacy consumers. Any advertised piece missing from the jar is a
/// `NoSuchMethodError` at RUN time in the consumer's build — this test compiles a real kotlinc
/// consumer against the krusty jar and runs the mixed-compiler program.
#[test]
fn a_kotlinc_disable_consumer_links_against_the_krusty_enable_holder() {
    let work = common::scratch_dir().expect("allocate mixed-compiler jvm-default fixture");
    let library = work.join("library");
    let application = work.join("application");
    compile_module_to(
        JvmDefaultMode::Enable,
        r#"package dep
            interface I {
                val x: Int get() = 3
                fun f(): String = "I.f"
                fun g(value: Int = 7): String = "g$value"
            }
        "#,
        "Library",
        &library,
        None,
    );
    let app_source = work.join("Application.kt");
    std::fs::write(
        &app_source,
        r#"package app
            import dep.I
            class Inherited : I
            fun box(): String {
                val inherited: I = Inherited()
                return if (inherited.x == 3 && inherited.f() == "I.f" && inherited.g() == "g7")
                    "OK" else "fail"
            }
        "#,
    )
    .expect("write kotlinc consumer source");
    std::fs::create_dir_all(&application).expect("create kotlinc consumer output");
    let args = vec![
        "-d".to_string(),
        application.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-jvm-default=disable".to_string(),
        "-classpath".to_string(),
        library.to_string_lossy().into_owned(),
        app_source.to_string_lossy().into_owned(),
    ];
    let (code, stderr) = common::kotlinc_compile(&args).expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc consumer failed: {stderr}");
    let mut classes = Vec::new();
    collect_classes(&library, &library, &mut classes);
    collect_classes(&application, &application, &mut classes);
    let box_class = common::find_box_class(&classes).expect("mixed-compiler box class");
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
        .expect("JVM unavailable for the mixed-compiler jvm-default test");
    assert_eq!(result, "OK");
    let _ = std::fs::remove_dir_all(work);
}

/// The exact class shape a `disable` consumer emits over an `enable` dependency, measured against
/// kotlinc on the SAME kotlinc-built dependency (so only the consumer differs): `invokespecial`
/// forwarders on the implementing class — never `invokestatic` into the dependency's holder,
/// which serves already-compiled legacy consumers only. The runtime test above cannot see the
/// difference (both realizations run); this differential pins the shape.
#[test]
fn a_disable_consumer_class_shape_over_an_enable_dependency_matches_kotlinc() {
    let work = common::scratch_dir().expect("allocate consumer-shape fixture");
    let library = work.join("library");
    std::fs::create_dir_all(&library).expect("create kotlinc dependency output");
    let dependency_source = work.join("Library.kt");
    std::fs::write(
        &dependency_source,
        r#"package dep
            interface I {
                val x: Int get() = 3
                fun f(): String = "I.f"
                fun g(value: Int = 7): String = "g$value"
            }
        "#,
    )
    .expect("write kotlinc dependency source");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        library.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-jvm-default=enable".to_string(),
        dependency_source.to_string_lossy().into_owned(),
    ])
    .expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc dependency failed: {stderr}");

    const APP: &str = "package app\nimport dep.I\nclass Inherited : I\n";
    let ours_dir = work.join("ours");
    compile_module_to(
        JvmDefaultMode::Disable,
        APP,
        "Application",
        &ours_dir,
        Some(&library),
    );
    let reference_dir = work.join("reference");
    std::fs::create_dir_all(&reference_dir).expect("create kotlinc consumer output");
    let reference_source = work.join("Reference.kt");
    std::fs::write(&reference_source, APP).expect("write kotlinc consumer source");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_dir.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-jvm-default=disable".to_string(),
        "-classpath".to_string(),
        library.to_string_lossy().into_owned(),
        reference_source.to_string_lossy().into_owned(),
    ])
    .expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc consumer failed: {stderr}");

    let mut ours = Vec::new();
    collect_classes(&ours_dir, &ours_dir, &mut ours);
    let mut reference = Vec::new();
    collect_classes(&reference_dir, &reference_dir, &mut reference);
    assert_eq!(
        public_method_shape(&ours, "app/Inherited"),
        public_method_shape(&reference, "app/Inherited"),
        "the disable-consumer class shape over an enable dependency diverges from kotlinc"
    );
    let _ = std::fs::remove_dir_all(work);
}

/// The same consumption story inside krusty: a `disable`-mode module implementing an
/// `enable`-compiled dependency interface forwards through the dependency's PUBLISHED realization
/// (`invokespecial` to its default methods), not through a holder shape the consumer's own mode
/// would have produced.
#[test]
fn a_krusty_disable_consumer_uses_the_enable_dependency_defaults() {
    let work = common::scratch_dir().expect("allocate cross-module jvm-default fixture");
    let library = work.join("library");
    let application = work.join("application");
    compile_module_to(
        JvmDefaultMode::Enable,
        r#"package dep
            interface I {
                val x: Int get() = 3
                fun f(): String = "I.f"
            }
        "#,
        "Library",
        &library,
        None,
    );
    compile_module_to(
        JvmDefaultMode::Disable,
        r#"package app
            import dep.I
            class Inherited : I
            class Explicit : I {
                override fun f(): String = "E+" + super.f()
            }
            fun box(): String {
                val inherited: I = Inherited()
                return if (inherited.x == 3 && inherited.f() == "I.f" &&
                    Explicit().f() == "E+I.f") "OK" else "fail"
            }
        "#,
        "Application",
        &application,
        Some(&library),
    );
    let mut classes = Vec::new();
    collect_classes(&library, &library, &mut classes);
    collect_classes(&application, &application, &mut classes);
    let box_class = common::find_box_class(&classes).expect("cross-module box class");
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
        .expect("JVM unavailable for cross-module jvm-default test");
    assert_eq!(result, "OK");
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn delegated_dependency_member_uses_the_sibling_interface_default() {
    let work = common::scratch_dir().expect("allocate delegated-default fixture");
    let library = work.join("library");
    let application = work.join("application");
    compile_module_to(
        JvmDefaultMode::Enable,
        r#"package dep
            interface Body {
                fun run(value: String): String = value
            }
            interface Contract {
                fun run(value: String = "OK"): String
            }
            class Combined(body: Body) : Body by body, Contract
        "#,
        "Library",
        &library,
        None,
    );
    compile_module_to(
        JvmDefaultMode::Enable,
        r#"package app
            import dep.Body
            import dep.Combined
            class Implementation : Body
            fun box(): String = Combined(Implementation()).run()
        "#,
        "Application",
        &application,
        Some(&library),
    );
    let mut classes = Vec::new();
    collect_classes(&library, &library, &mut classes);
    collect_classes(&application, &application, &mut classes);
    let box_class = common::find_box_class(&classes).expect("delegated-default box class");
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
        .expect("JVM unavailable for delegated-default test");
    assert_eq!(result, "OK");
    let _ = std::fs::remove_dir_all(work);
}

/// The mode intellij-community builds with (`-Xjvm-default=all`). kotlinc emits NO `$DefaultImpls`
/// at all — a build that links against these classes would resolve a holder that should not exist.
#[test]
fn no_compatibility_emits_no_default_impls_class() {
    let names = class_names(&compile(JvmDefaultMode::NoCompatibility));
    assert!(
        !names.iter().any(|name| name.contains("DefaultImpls")),
        "`no-compatibility` emits no compatibility holder: {names:?}"
    );
    assert!(
        names.iter().any(|name| name == "I"),
        "the interface itself is still emitted: {names:?}"
    );
}

/// `disable`: no default methods at all. Every interface member is abstract, every body moves to the
/// `$DefaultImpls` holder as a static taking the receiver as parameter 0, and each implementing class
/// forwards to it with `invokestatic`. Measured against kotlinc 2.4.10 — the class SET and the member
/// set of all three classes must match.
#[test]
fn disable_moves_every_body_to_the_holder() {
    let ours = compile(JvmDefaultMode::Disable);
    let reference = compile_reference("disable");
    assert_eq!(
        class_names(&ours),
        class_names(&reference),
        "class set diverges under -jvm-default=disable"
    );
    for class_name in ["I", "I$DefaultImpls", "C"] {
        let mut mine = public_method_shape(&ours, class_name);
        let mut theirs = public_method_shape(&reference, class_name);
        mine.sort();
        theirs.sort();
        assert_eq!(
            mine, theirs,
            "{class_name} diverges under -jvm-default=disable"
        );
    }
}

/// The holder is a published ABI class, not an implementation detail. This fixture covers every
/// published attribute that adding its receiver can shift: generic signatures, parameter
/// annotations, flags, member order, and nested-class metadata. Constant-pool order and debug tables
/// are intentionally excluded because they are not language or linking conformance.
#[test]
fn the_disable_holder_abi_matches_kotlinc() {
    let ours = compile_source(JvmDefaultMode::Disable, HOLDER_BYTE_SOURCE, "Audit");
    let reference = compile_reference_source("disable", HOLDER_BYTE_SOURCE, "Audit");
    let ours = ours
        .iter()
        .find_map(|(name, bytes)| (name == "AuditI$DefaultImpls").then_some(bytes))
        .expect("krusty AuditI$DefaultImpls.class");
    let reference = reference
        .iter()
        .find_map(|(name, bytes)| (name == "AuditI$DefaultImpls").then_some(bytes))
        .expect("kotlinc AuditI$DefaultImpls.class");
    assert_class_abi_matches(ours, reference, "AuditI$DefaultImpls");
}

/// A bodied interface whose PROPERTY comes FIRST. `AuditI` above declares its property last, which
/// the old functions-then-accessors grouping happened to reproduce — this fixture is the one that
/// tells the source-order rule apart from the grouping under `disable`. The holder (published ABI)
/// must be byte-identical; the interface class still carries a known, unrelated `@Metadata` flags
/// gap on bodied members (kotlinc marks them OPEN), so its member ORDER is compared through the
/// classreader instead of whole-file bytes: `getAnswer` before `echo` before `getTail`.
const PROPERTY_FIRST_SOURCE: &str = r#"
interface PropFirstI {
    val answer: Int get() = 42
    fun echo(value: String): String = value
    val tail: Int get() = 7
}

class PropFirstC : PropFirstI
"#;

#[test]
fn disable_keeps_property_first_member_order() {
    let ours = compile_source(JvmDefaultMode::Disable, PROPERTY_FIRST_SOURCE, "PropFirst");
    let reference = compile_reference_source("disable", PROPERTY_FIRST_SOURCE, "PropFirst");
    let mine = ours
        .iter()
        .find_map(|(name, bytes)| (name == "PropFirstI$DefaultImpls").then_some(bytes))
        .expect("krusty PropFirstI$DefaultImpls.class");
    let theirs = reference
        .iter()
        .find_map(|(name, bytes)| (name == "PropFirstI$DefaultImpls").then_some(bytes))
        .expect("kotlinc PropFirstI$DefaultImpls.class");
    assert_class_abi_matches(mine, theirs, "PropFirstI$DefaultImpls");
    // ORDERED method tables (no sort — the order is the assertion).
    let ordered = |classes: &[(String, Vec<u8>)]| -> Vec<(String, String)> {
        let bytes = classes
            .iter()
            .find_map(|(name, bytes)| (name == "PropFirstI").then_some(bytes))
            .expect("missing PropFirstI.class");
        let class = krusty::jvm::classreader::parse_class(bytes).expect("parse PropFirstI.class");
        class
            .methods
            .iter()
            .map(|method| (method.name.clone(), method.descriptor.clone()))
            .collect()
    };
    assert_eq!(
        ordered(&ours),
        ordered(&reference),
        "PropFirstI member order diverges under -jvm-default=disable"
    );
}

/// The forwarders are what make the artifact correct: without them an implementing class does not
/// implement its own interface, and every inherited call is an `AbstractMethodError` at run time.
#[test]
fn a_disable_compiled_program_still_runs() {
    let classes = compile(JvmDefaultMode::Disable);
    let box_class = common::find_box_class(&classes).expect("no box class emitted");
    let Some(result) = common::run_box(&classes, &box_class, &[common::stdlib_jar()]) else {
        return; // no JVM available — the shape assertions above still ran
    };
    assert_eq!(result, "OK");
}

/// The set of class files krusty produces must match kotlinc's for the same sources and the same
/// `-jvm-default` value. This is the check that would have caught krusty emitting its one interface
/// strategy regardless of the flag.
#[test]
fn the_emitted_class_set_matches_kotlinc_per_mode() {
    for (mode, flag) in [
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::NoCompatibility, "no-compatibility"),
    ] {
        let reference = class_names(&compile_reference(flag));
        let ours = class_names(&compile(mode));
        assert_eq!(
            ours, reference,
            "class set diverges under -jvm-default={flag}"
        );
    }
}

/// `no-compatibility` is claimed as a fully modelled class shape, so compare the public methods and
/// their concrete/abstract/static realization as well as the class set. A class-name-only check
/// cannot distinguish a correctly emitted interface from one whose methods live in the wrong owner.
#[test]
fn no_compatibility_public_method_shape_matches_kotlinc() {
    let ours = compile(JvmDefaultMode::NoCompatibility);
    let reference = compile_reference("no-compatibility");
    for class_name in ["I", "C"] {
        assert_eq!(
            public_method_shape(&ours, class_name),
            public_method_shape(&reference, class_name),
            "{class_name} public method shape"
        );
    }
}

/// `jvmClassFlags` (`Class` JvmProtoBuf extension field 104) records the shape a consumer will find:
/// bit 0 "bodies live on the interface", bit 1 "a compatibility copy exists". kotlinc writes 3 for
/// `enable` and 1 for `no-compatibility`.
///
/// Asserted on the EMITTED metadata, not on the enum: a mode that changed the class set but left the
/// metadata saying "a compatibility copy exists" would publish a class file whose bytes and whose
/// metadata disagree, which is exactly what a consumer compiling against it would act on.
#[test]
fn the_emitted_metadata_records_the_mode_that_produced_the_class() {
    for (mode, flag, trailer) in [
        (JvmDefaultMode::Enable, "enable", "\\u0006\\u0003"),
        (
            JvmDefaultMode::NoCompatibility,
            "no-compatibility",
            "\\u0006\\u0001",
        ),
    ] {
        let classes = compile(mode);
        let metadata = interface_metadata_line(&classes);
        let reference_metadata = interface_metadata_line(&compile_reference(flag));
        assert!(
            reference_metadata.contains(trailer),
            "kotlinc {flag}: expected jvmClassFlags trailer {trailer} in {reference_metadata}"
        );
        assert!(
            metadata.contains(trailer),
            "{mode:?}: expected the jvmClassFlags trailer {trailer} in {metadata}"
        );
    }
}

/// The `d1` line of `I`'s `@Metadata`, via the required pooled `javap` tool.
fn interface_metadata_line(classes: &[(String, Vec<u8>)]) -> String {
    let dir = common::scratch_dir().expect("allocate metadata fixture");
    for (name, bytes) in classes {
        let path = dir.join(format!("{name}.class"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create metadata class directory");
        }
        std::fs::write(path, bytes).expect("write metadata class");
    }
    let class_file = dir.join("I.class");
    let text = common::javap(&["-v", "-p", &class_file.to_string_lossy()])
        .expect("JVM unavailable for metadata inspection");
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("d1="))
        .expect("interface Metadata.d1")
        .to_string();
    let _ = std::fs::remove_dir_all(&dir);
    line
}

/// The shape change must not change behavior: the same program produces the same result whichever
/// compatibility strategy its interfaces were compiled with.
#[test]
fn a_program_behaves_the_same_under_every_modelled_mode() {
    for mode in [JvmDefaultMode::Enable, JvmDefaultMode::NoCompatibility] {
        let classes = compile(mode);
        let Some(box_class) = common::find_box_class(&classes) else {
            panic!("{mode:?}: no box class emitted");
        };
        let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
            .expect("JVM unavailable for jvm-default behavior test");
        assert_eq!(result, "OK", "{mode:?}");
    }
}

/// The shapes a one-interface fixture cannot see. Each of these compiled clean and then failed at RUN
/// time before the emitter handled it — `AbstractMethodError`, `ClassFormatError`, `VerifyError` —
/// so each asserts the program's OUTPUT, not its class shape.
#[test]
fn every_inheritance_shape_runs_under_disable() {
    for (name, source, expected) in [
        (
            "direct",
            "interface I { fun f(): String = \"I.f\" }\n             class C : I\n             fun box(): String = if (C().f() == \"I.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            // The body is inherited through an intermediate interface: forwarding only for DIRECT
            // superinterfaces leaves the class not implementing its own interface.
            "transitive",
            "interface A { fun f(): String = \"A.f\" }\n             interface B : A\n             class C : B\n             fun box(): String { val c: A = C(); return if (c.f() == \"A.f\") \"OK\" else \"fail\" }\n",
            "OK",
        ),
        (
            // The class already carries an erasure bridge with this signature; a forwarder beside it
            // makes two methods with one name and descriptor, and the class will not load.
            "generic override",
            "interface I<T> { fun f(t: T): String = \"I.f\" }\n             class C : I<String> { override fun f(t: String): String = \"C.f\" }\n             fun box(): String = if (C().f(\"x\") == \"C.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            // An enum reaches emission through a different function than an ordinary class.
            "enum",
            "interface I { fun f(): String = \"I.f\" }\n             enum class E : I { A, B }\n             fun box(): String = if (E.A.f() == \"I.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            // `super.f()` is a non-virtual call to a body that now lives on the holder.
            "super call",
            "interface I { fun f(): String = \"I.f\" }\n             class C : I { override fun f(): String = \"C+\" + super.f() }\n             fun box(): String = if (C().f() == \"C+I.f\") \"OK\" else \"fail\"\n",
            "OK",
        ),
        (
            // Two same-arity overloads, one overridden: keying the skip on arity alone dropped the
            // OTHER one's forwarder, and the class stopped implementing its interface.
            "overload, one overridden",
            "interface I { fun f(x: String): String = \"I:$x\"\n                           fun f(x: Int): String = \"I:$x\" }\n             class C : I { override fun f(x: Int): String = \"C:$x\" }\n             fun box(): String { val c: I = C()\n               return if (c.f(\"a\") == \"I:a\" && c.f(1) == \"C:1\") \"OK\" else \"fail\" }\n",
            "OK",
        ),
        (
            // A member declared on `A` and overridden on `B` must forward to the MOST DERIVED
            // declaration. Taking whichever the walk reached first made the answer depend on the
            // order the class listed its supertypes.
            "diamond, most derived wins",
            "interface A { fun f(): String = \"A.f\" }\n             interface B : A { override fun f(): String = \"B.f\" }\n             interface D : A\n             class C : D, B\n             fun box(): String = if (C().f() == \"B.f\") \"OK\" else \"fail: \" + C().f()\n",
            "OK",
        ),
        (
            // A private interface member: its body moves to the holder as a PRIVATE static, it gets
            // no class forwarder, and the call inside the moved body must go to the holder too — an
            // `invokespecial` naming the interface from another class does not even verify.
            "private member",
            "interface I { private fun h(): String = \"h\"; fun f(): String = h() + \"!\" }\n             class C : I\n             fun box(): String = if (C().f() == \"h!\") \"OK\" else \"fail\"\n",
            "OK",
        ),
    ] {
        let classes = compile_source(JvmDefaultMode::Disable, source, "T");
        let box_class = common::find_box_class(&classes)
            .unwrap_or_else(|| panic!("{name}: no box class emitted"));
        let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
            .unwrap_or_else(|| panic!("{name}: JVM unavailable for the disable behavior test"));
        assert_eq!(result, expected, "{name}");
    }
}

/// A private interface member's body is a PRIVATE static on the holder, and never a member of the
/// implementing class's ABI — both measured against kotlinc.
#[test]
fn a_private_interface_member_stays_private_under_disable() {
    let source = "interface I { private fun h(): String = \"h\"; fun f(): String = h() + \"!\" }\n                  class C : I\n";
    let ours = compile_source(JvmDefaultMode::Disable, source, "T");
    let holder = public_method_shape(&ours, "I$DefaultImpls");
    assert!(
        !holder.iter().any(|(name, _, _)| name == "h"),
        "a private holder static is not public: {holder:?}"
    );
    let implementer = public_method_shape(&ours, "C");
    assert!(
        !implementer.iter().any(|(name, _, _)| name == "h"),
        "a private interface member never reaches the class ABI: {implementer:?}"
    );
    // kotlinc 2.4.20 (measured): `disable` writes the private member ONLY as the holder's private
    // static — the interface itself declares no `h` at all (a private ABSTRACT method is not even
    // a legal class-file shape).
    let bytes = ours
        .iter()
        .find_map(|(name, bytes)| (name == "I").then_some(bytes))
        .expect("missing I.class");
    let interface = krusty::jvm::classreader::parse_class(bytes).expect("parse I.class");
    assert_eq!(
        interface
            .methods
            .iter()
            .map(|method| (method.name.as_str(), method.access))
            .collect::<Vec<_>>(),
        [("f", 0x0401)],
        "the interface declares only the public abstract member"
    );
}

/// A private interface member WITH default parameters under `disable`: the member and its
/// `$default` stub live only on the holder, the stub is `public static synthetic`, and it
/// dispatches to the holder's own private static with `invokestatic` — an `invokeinterface` would
/// target a method the interface does not declare. Holder flags measured against kotlinc 2.4.20.
#[test]
fn a_private_interface_member_with_defaults_runs_under_disable() {
    let source = "interface I { private fun h(x: Int = 7): String = \"h$x\"; fun f(): String = h() + \"!\" }\n                  class C : I\n                  fun box(): String = if (C().f() == \"h7!\") \"OK\" else \"fail\"\n";
    let classes = compile_source(JvmDefaultMode::Disable, source, "T");
    let box_class =
        common::find_box_class(&classes).unwrap_or_else(|| panic!("no box class emitted"));
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
        .unwrap_or_else(|| panic!("JVM unavailable for the disable behavior test"));
    assert_eq!(result, "OK");
    let bytes = classes
        .iter()
        .find_map(|(name, bytes)| (name == "I$DefaultImpls").then_some(bytes))
        .expect("missing I$DefaultImpls.class");
    let holder = krusty::jvm::classreader::parse_class(bytes).expect("parse I$DefaultImpls.class");
    let mut shape = holder
        .methods
        .iter()
        .map(|method| (method.name.as_str(), method.access))
        .collect::<Vec<_>>();
    shape.sort();
    assert_eq!(
        shape,
        [("f", 0x0009), ("h", 0x000a), ("h$default", 0x1009)],
        "holder member flags match kotlinc 2.4.20"
    );
}

/// A dependency's declaration and physical realization are one provider record. The consumer's own
/// `-jvm-default` setting must not reinterpret a classpath interface: ordinary dispatch uses the
/// inherited class forwarder, `super.f()` and omitted defaults use the exact holder targets published
/// by the dependency.
#[test]
fn a_disable_dependency_is_consumed_through_its_recorded_realizations() {
    let work = common::scratch_dir().expect("allocate cross-module jvm-default fixture");
    let library = work.join("library");
    let application = work.join("application");
    compile_module_to(
        JvmDefaultMode::Disable,
        r#"package dep
            interface I {
                val x: Int get() = 3
                fun f(): String = "I.f"
                fun g(value: Int = 7): String = "g$value"
            }
        "#,
        "Library",
        &library,
        None,
    );
    compile_module_to(
        JvmDefaultMode::NoCompatibility,
        r#"package app
            import dep.I
            class Inherited : I
            class Explicit : I {
                override val x: Int get() = super.x + 1
                override fun f(): String = "E+" + super.f()
            }
            fun box(): String {
                val inherited: I = Inherited()
                return if (inherited.x == 3 && inherited.f() == "I.f" && inherited.g() == "g7" &&
                    Explicit().x == 4 && Explicit().f() == "E+I.f") "OK" else "fail"
            }
        "#,
        "Application",
        &application,
        Some(&library),
    );
    let mut classes = Vec::new();
    collect_classes(&library, &library, &mut classes);
    collect_classes(&application, &application, &mut classes);
    let box_class = common::find_box_class(&classes).expect("cross-module box class");
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
        .expect("JVM unavailable for cross-module jvm-default test");
    assert_eq!(result, "OK");
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_kotlinc_disable_dependency_supplies_the_exact_default_call_target() {
    let parameters = (0..33)
        .map(|index| format!("p{index}: Int = {index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let library_text = format!(
        r#"package dep
        interface I {{
            fun value(number: Int = 7): String = "v$number"
            fun many({parameters}): Int = p0 + p32
        }}
        class C : I
    "#
    );
    const APPLICATION: &str = r#"package app
        import dep.C
        import dep.I
        fun box(): String {
            val direct: I = C()
            val nullable: I? = direct
            return if (direct.value() == "v7" && direct.value(3) == "v3" &&
                nullable?.value() == "v7" && direct.many() == 32 &&
                direct.many(p32 = 10) == 10) "OK" else "fail"
        }
    "#;

    let work = common::scratch_dir().expect("allocate default-call fixture");
    let library = work.join("library");
    let reference = work.join("reference");
    std::fs::create_dir_all(&library).expect("create dependency output");
    std::fs::create_dir_all(&reference).expect("create reference output");
    let library_source = work.join("Library.kt");
    let application_source = work.join("Application.kt");
    std::fs::write(&library_source, library_text).expect("write dependency source");
    std::fs::write(&application_source, APPLICATION).expect("write application source");

    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        library.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-jvm-default=disable".to_string(),
        library_source.to_string_lossy().into_owned(),
    ])
    .expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc dependency failed: {stderr}");

    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let classpath = [library.clone(), stdlib.clone()];
    let ours = common::expect_box_run(APPLICATION, "Application", &classpath, Some(&jdk));

    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-classpath".to_string(),
        library.to_string_lossy().into_owned(),
        application_source.to_string_lossy().into_owned(),
    ])
    .expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc application failed: {stderr}");
    let mut reference_classes = Vec::new();
    collect_classes(&reference, &reference, &mut reference_classes);
    let reference_box = common::find_box_class(&reference_classes).expect("reference box class");
    let expected = common::run_box(&reference_classes, &reference_box, &[library, stdlib])
        .expect("JVM unavailable for reference default-call fixture");
    assert_eq!(expected, "OK");
    assert_eq!(ours, expected);
    let _ = std::fs::remove_dir_all(work);
}

/// Sibling files are declarations from the same normalized module provider, not a special IR-only
/// classifier kind. A class emitted from one file must receive the property forwarder declared by
/// an interface in another file without searching that class's current-file IR.
#[test]
fn a_disable_property_forwarder_crosses_source_files() {
    let classes = compile_sources(
        JvmDefaultMode::Disable,
        &[
            ("Api", "interface I { val x: Int get() = 4 }"),
            (
                "Impl",
                "class C : I\nfun box(): String { val value: I = C(); return if (value.x == 4) \"OK\" else \"fail\" }",
            ),
        ],
    );
    let box_class = common::find_box_class(&classes).expect("cross-file box class");
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
        .expect("JVM unavailable for cross-file jvm-default test");
    assert_eq!(result, "OK");
}

/// A compatibility holder is not evidence that an interface accessor lives there. Under `enable`
/// the interface method is concrete and must retain virtual dispatch, including when a consumer is
/// compiled in another mode. Calling through the interface type therefore reaches the override.
#[test]
fn an_enable_dependency_property_keeps_virtual_dispatch() {
    let work = common::scratch_dir().expect("allocate cross-module jvm-default fixture");
    let library = work.join("library");
    let application = work.join("application");
    compile_module_to(
        JvmDefaultMode::Enable,
        r#"package dep
            interface I { val x: Int get() = 3 }
        "#,
        "Library",
        &library,
        None,
    );
    compile_module_to(
        JvmDefaultMode::NoCompatibility,
        r#"package app
            import dep.I
            class C : I { override val x: Int get() = 9 }
            fun box(): String {
                val value: I = C()
                return if (value.x == 9) "OK" else "fail: " + value.x
            }
        "#,
        "Application",
        &application,
        Some(&library),
    );
    let mut classes = Vec::new();
    collect_classes(&library, &library, &mut classes);
    collect_classes(&application, &application, &mut classes);
    let box_class = common::find_box_class(&classes).expect("cross-module box class");
    let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
        .expect("JVM unavailable for cross-module jvm-default test");
    assert_eq!(result, "OK");
    let _ = std::fs::remove_dir_all(work);
}

/// Interface defaults a value class inherits without overriding them: a function, a `val` and a
/// `var` accessor, an extension member, a member whose value-class parameter mangles its name, a
/// nullable member, and one inherited through two interfaces (`Left` and `Right` both extend
/// `Base`).
const VALUE_CLASS_INHERITED_SOURCE: &str = r#"package vcd
@JvmInline value class Tag(val id: Int)

interface Base {
    fun shared(x: Int, s: String): String = "shared$x$s"
    val label: String get() = "label"
    var count: Int
        get() = 7
        set(value) {}
    fun String.decorate(times: Long): String = "decorate$this$times"
    fun tagged(tag: Tag): Int = tag.id
    fun maybe(s: String?): Any? = s
}

interface Left : Base {
    fun left(): String = "left"
}

interface Right : Base

interface Measured {
    fun measure(): Int
}

@JvmInline value class Held(val raw: Long) : Left, Right, Measured {
    override fun measure(): Int = raw.toInt()
}

@Suppress("unused")
class Plain : Left, Right
"#;

/// kotlinc's value-class lowering gives every compatibility forwarder of a value class (the fake
/// override it replaces) a static: `shared-impl(long, int, String)` checks its `@NotNull`
/// parameters, boxes the carrier and calls the forwarder, which still calls the interface default
/// (`invokespecial Left.shared` under `enable`; `checkcast Base` and `Base$DefaultImpls.shared`
/// under `disable`). A mangled member keeps its name (`tagged-P2Mlbr0`). Each pair follows the
/// class's own members and precedes its private constructor. krusty wrote only the forwarder,
/// after `equals-impl0`, and the forwarder of every class carried the class's header line rather
/// than the line its declaration starts on. Both classes are compared whole.
#[test]
fn a_value_class_realizes_an_inherited_default_with_an_impl_static() {
    for (mode, flag) in [
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::Disable, "disable"),
    ] {
        let ours = compile_source(mode, VALUE_CLASS_INHERITED_SOURCE, "Inherited");
        let reference = compile_reference_source(flag, VALUE_CLASS_INHERITED_SOURCE, "Inherited");
        let classes = common::ClassSets {
            reference: reference.into_iter().collect(),
            krusty: ours.into_iter().collect(),
        };
        for class in ["vcd/Held", "vcd/Plain"] {
            let (reference, krusty) = classes.class_listing(class);
            assert_eq!(
                krusty, reference,
                "{class} diverges from kotlinc under -jvm-default={flag}"
            );
        }
    }
}

/// A generic member and a `suspend` member get the same static-and-forwarder pair, measured on
/// kotlinc's descriptors, flags and member order. (A forwarder over the member's own type
/// parameter omits kotlinc's `<T:...>` `Signature`, a recorded gap, so the comparison is the public
/// shape.)
#[test]
fn a_value_class_inherited_generic_or_suspend_default_has_an_impl_static() {
    const SOURCE: &str = "package vcs\n\
        interface Base {\n\
        \x20   fun <T> echo(t: T): T = t\n\
        \x20   suspend fun later(n: Int): Int = n + 1\n\
        }\n\
        @JvmInline value class Held(val raw: Int) : Base\n";
    for (mode, flag) in [
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::Disable, "disable"),
        (JvmDefaultMode::NoCompatibility, "no-compatibility"),
    ] {
        let ours = compile_source(mode, SOURCE, "Shapes");
        let reference = compile_reference_source(flag, SOURCE, "Shapes");
        assert_eq!(
            public_method_shape(&ours, "vcs/Held"),
            public_method_shape(&reference, "vcs/Held"),
            "vcs/Held diverges from kotlinc under -jvm-default={flag}"
        );
    }
}

/// The inherited defaults answer through the value class — an inherited property read or written
/// on it boxes the carrier for the interface accessor — and through the interface, in every mode.
#[test]
fn an_inherited_default_runs_through_a_value_class_and_its_interface() {
    let source = format!(
        "{VALUE_CLASS_INHERITED_SOURCE}\n\
         fun box(): String {{\n\
         \x20   val held = Held(5L)\n\
         \x20   val base: Base = held\n\
         \x20   if (held.shared(1, \"a\") != \"shared1a\" || base.shared(2, \"b\") != \"shared2b\") return \"fail shared\"\n\
         \x20   if (held.label != \"label\" || base.label != \"label\") return \"fail label\"\n\
         \x20   held.count = 3\n\
         \x20   base.count = 4\n\
         \x20   if (held.count != 7 || base.count != 7) return \"fail count\"\n\
         \x20   if (with(held) {{ \"s\".decorate(2L) }} != \"decorates2\") return \"fail decorate\"\n\
         \x20   if (with(base) {{ \"t\".decorate(3L) }} != \"decoratet3\") return \"fail base decorate\"\n\
         \x20   if (held.tagged(Tag(9)) != 9 || base.tagged(Tag(8)) != 8) return \"fail tagged\"\n\
         \x20   if (held.maybe(null) != null || base.maybe(\"m\") != \"m\") return \"fail maybe\"\n\
         \x20   if (held.left() != \"left\" || (held as Left).left() != \"left\") return \"fail left\"\n\
         \x20   return if (held.measure() == 5) \"OK\" else \"fail measure\"\n\
         }}\n"
    );
    for mode in [
        JvmDefaultMode::Enable,
        JvmDefaultMode::Disable,
        JvmDefaultMode::NoCompatibility,
    ] {
        let classes = compile_source(mode, &source, "Runs");
        let box_class = common::find_box_class(&classes).expect("value-class box class");
        let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
            .expect("JVM unavailable for the value-class inherited-default test");
        assert_eq!(result, "OK", "{mode:?}");
    }
}

/// A kotlinc consumer calls an inherited default through a value class by its static
/// (`Held.shared-impl`, `Held.setCount-impl`, `Held.tagged-P2Mlbr0`), so the static is the value
/// class's published ABI: without it the mixed-compiler program is a `NoSuchMethodError`.
#[test]
fn a_kotlinc_consumer_links_against_a_value_class_inherited_default_static() {
    for (mode, flag) in [
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::Disable, "disable"),
    ] {
        let work = common::scratch_dir().expect("allocate mixed-compiler value-class fixture");
        let library = work.join("library");
        let application = work.join("application");
        compile_module_to(
            mode,
            VALUE_CLASS_INHERITED_SOURCE,
            "Library",
            &library,
            None,
        );
        let app_source = work.join("Application.kt");
        std::fs::write(
            &app_source,
            r#"package app
                import vcd.*
                fun box(): String {
                    val held = Held(5L)
                    held.count = 3
                    return if (held.shared(1, "a") == "shared1a" && held.label == "label" &&
                        held.count == 7 && with(held) { "s".decorate(2L) } == "decorates2" &&
                        held.tagged(Tag(4)) == 4 && held.maybe(null) == null &&
                        held.left() == "left") "OK" else "fail"
                }
            "#,
        )
        .expect("write kotlinc consumer source");
        std::fs::create_dir_all(&application).expect("create kotlinc consumer output");
        let args = vec![
            "-d".to_string(),
            application.to_string_lossy().into_owned(),
            "-nowarn".to_string(),
            format!("-jvm-default={flag}"),
            "-classpath".to_string(),
            library.to_string_lossy().into_owned(),
            app_source.to_string_lossy().into_owned(),
        ];
        let (code, stderr) =
            common::kotlinc_compile(&args).expect("reference compiler unavailable");
        assert_eq!(code, 0, "kotlinc consumer failed under {flag}: {stderr}");
        let mut classes = Vec::new();
        collect_classes(&library, &library, &mut classes);
        collect_classes(&application, &application, &mut classes);
        let box_class = common::find_box_class(&classes).expect("mixed-compiler box class");
        let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
            .expect("JVM unavailable for the mixed-compiler value-class test");
        assert_eq!(result, "OK", "-jvm-default={flag}");
        let _ = std::fs::remove_dir_all(work);
    }
}

/// A value class and a plain class that inherit a default through a specializing supertype.
const SPECIALIZED_INHERITED_SOURCE: &str = r#"package vcg

interface I<T> {
    fun f(value: T): T = value
}

@JvmInline value class V(val raw: Int) : I<String>

class C : I<String>
"#;

/// `I<String>` substitutes the inherited `f(value: T): T`, so kotlinc writes the typed static
/// `String f-impl(int, String)` and the typed forwarder `String f(String)` (`ACC_BRIDGE`), each
/// casting the erased `I.f(Object):Object` result, plus the erased synthetic bridge
/// `Object f(Object)` that delegates to the typed forwarder. A plain class writes the same forwarder
/// and bridge without the static. Both classes are compared whole, generic `Signature`s included.
#[test]
fn a_specializing_supertype_types_the_inherited_default_like_kotlinc() {
    for (mode, flag) in [
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::Disable, "disable"),
    ] {
        let ours = compile_source(mode, SPECIALIZED_INHERITED_SOURCE, "Specialized");
        let reference = compile_reference_source(flag, SPECIALIZED_INHERITED_SOURCE, "Specialized");
        let classes = common::ClassSets {
            reference: reference.into_iter().collect(),
            krusty: ours.into_iter().collect(),
        };
        for class in ["vcg/V", "vcg/C"] {
            let (reference, krusty) = classes.class_listing(class);
            assert_eq!(
                krusty, reference,
                "{class} diverges from kotlinc under -jvm-default={flag}"
            );
        }
    }
}

/// A kotlinc consumer calls the specialized inherited default by its typed ABI
/// (`V.f-impl(int, String): String`, `C.f(String): String`) and through the interface's erased
/// slot, so a krusty library that published only the erased shape fails with `NoSuchMethodError`.
#[test]
fn a_kotlinc_consumer_links_against_a_specialized_inherited_default() {
    for (mode, flag) in [
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::Disable, "disable"),
    ] {
        let work = common::scratch_dir().expect("allocate mixed-compiler specialization fixture");
        let library = work.join("library");
        let application = work.join("application");
        compile_module_to(
            mode,
            SPECIALIZED_INHERITED_SOURCE,
            "Specialized",
            &library,
            None,
        );
        let app_source = work.join("Application.kt");
        std::fs::write(
            &app_source,
            r#"package app
                import vcg.*
                fun box(): String {
                    val v = V(1)
                    val c = C()
                    val viaV: I<String> = v
                    val viaC: I<String> = c
                    return if (v.f("a") == "a" && c.f("b") == "b" && viaV.f("c") == "c" &&
                        viaC.f("d") == "d") "OK" else "fail"
                }
            "#,
        )
        .expect("write kotlinc consumer source");
        std::fs::create_dir_all(&application).expect("create kotlinc consumer output");
        let args = vec![
            "-d".to_string(),
            application.to_string_lossy().into_owned(),
            "-nowarn".to_string(),
            format!("-jvm-default={flag}"),
            "-classpath".to_string(),
            library.to_string_lossy().into_owned(),
            app_source.to_string_lossy().into_owned(),
        ];
        let (code, stderr) =
            common::kotlinc_compile(&args).expect("reference compiler unavailable");
        assert_eq!(code, 0, "kotlinc consumer failed under {flag}: {stderr}");
        let mut classes = Vec::new();
        collect_classes(&library, &library, &mut classes);
        collect_classes(&application, &application, &mut classes);
        let box_class = common::find_box_class(&classes).expect("mixed-compiler box class");
        let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
            .expect("JVM unavailable for the mixed-compiler specialization test");
        assert_eq!(result, "OK", "-jvm-default={flag}");
        let _ = std::fs::remove_dir_all(work);
    }
}

/// The shapes a specializing supertype must still run through: a local class and an anonymous
/// object (renamed to their JVM names after override planning), a value-class substitute (which
/// keeps the erased shape), a `super` call through a superclass that holds the typed forwarder (it
/// names the typed entry; the erased one is a bridge back to it), and a provider's function that
/// the provider also exposes as a property view (`ClosedRange.isEmpty`, one forwarder).
#[test]
fn specialized_inherited_defaults_run_in_every_shape() {
    const SOURCE: &str = r#"package vcr

interface Echo<T> { fun echo(value: T): T = value }

@JvmInline value class Z(val raw: Int) : Echo<Z>

class Plain : Echo<Z>

open class Shout : Echo<String>
class Whisper : Shout() {
    override fun echo(value: String): String = super.echo(value).lowercase()
}

class Span(override val start: Int, override val endInclusive: Int) : ClosedRange<Int>

fun box(): String {
    class Local : Echo<String>
    val anonymous = object : Echo<String> {}
    if (Local().echo("l") != "l" || anonymous.echo("a") != "a") return "fail local"
    if (Z(1).echo(Z(2)).raw != 2 || Plain().echo(Z(3)).raw != 3) return "fail value class"
    if (Whisper().echo("OK") != "ok") return "fail super"
    if (Span(2, 1).isEmpty() != true || 1 !in Span(0, 2)) return "fail range"
    return "OK"
}
"#;
    for mode in [
        JvmDefaultMode::Enable,
        JvmDefaultMode::Disable,
        JvmDefaultMode::NoCompatibility,
    ] {
        let classes = compile_source(mode, SOURCE, "Shapes");
        let box_class = common::find_box_class(&classes).expect("specialization box class");
        let result = common::run_box(&classes, &box_class, &[common::stdlib_jar()])
            .expect("JVM unavailable for the specialization shapes test");
        assert_eq!(result, "OK", "{mode:?}");
    }
}

const ANY_CARRIER_DEFAULT: &str = r#"
@JvmInline value class V(val x: Any)
interface I<T> { fun f(v: T): String = "OK" }
open class D : I<V>
class E : D() {
    override fun f(v: V): String = "E" + super.f(v)
}
fun box(): String {
    val value = V("value")
    val inherited: I<V> = D()
    if (inherited.f(value) != "OK") return "erased interface"
    val overridden: I<V> = E()
    if (overridden.f(value) != "EOK") return "overriding super"
    return "OK"
}
"#;

/// An `Any` carrier keeps the erased descriptor but changes the JVM name: both physical entries
/// must exist, and an overriding `super` call must name the mangled forwarder rather than its bridge.
#[test]
fn an_any_carrier_default_keeps_distinct_physical_method_identities() {
    let ours = compile_source(JvmDefaultMode::Disable, ANY_CARRIER_DEFAULT, "AnyCarrier");
    let reference = compile_reference_source("disable", ANY_CARRIER_DEFAULT, "AnyCarrier");
    for name in ["D", "E"] {
        let ours = &ours.iter().find(|(class, _)| class == name).unwrap().1;
        let reference = &reference.iter().find(|(class, _)| class == name).unwrap().1;
        assert_eq!(
            ours,
            reference,
            "{}",
            common::exact_class_difference(name, reference, ours)
        );
    }
}

#[test]
fn an_any_carrier_default_runs_through_its_bridge_and_overriding_super_call() {
    common::expect_box_same_as_kotlinc_with_args(
        ANY_CARRIER_DEFAULT,
        "AnyCarrierDefault",
        &["-jvm-default=disable"],
    );
}

/// `@JvmDefaultWithoutCompatibility` (allowed under `enable`) and `@JvmDefaultWithCompatibility`
/// (allowed under `no-compatibility`) put one interface or class under the other mode. Whether its
/// `$DefaultImpls` holder exists, which forwarders and erased bridges the class writes, and the
/// interface's `access$…$jd` surface follow the declaration and not the module mode.
const WITHOUT_COMPATIBILITY_SOURCE: &str = "interface Plain<T> { fun m(t: T): T = t }\n\
@JvmDefaultWithoutCompatibility\n\
interface Lean<T> { fun n(t: T): T = t }\n\
interface Sub : Lean<String> { override fun n(t: String): String = t }\n\
class Implements : Plain<String>, Lean<String>\n\
@JvmDefaultWithoutCompatibility\n\
class LeanClass : Plain<String>, Lean<String>\n\
class Inherits : Sub\n";

const WITH_COMPATIBILITY_SOURCE: &str = "interface Plain<T> { fun m(t: T): T = t }\n\
@JvmDefaultWithCompatibility\n\
interface Compat<T> { fun o(t: T): T = t }\n\
interface Sub : Compat<String> { override fun o(t: String): String = t }\n\
class Implements : Plain<String>, Compat<String>\n\
@JvmDefaultWithCompatibility\n\
class CompatClass : Plain<String>, Compat<String>\n\
class Inherits : Sub\n";

#[test]
fn a_declaration_annotated_with_a_jvm_default_mode_matches_kotlinc() {
    for (mode, flag, source) in [
        (
            JvmDefaultMode::Enable,
            "enable",
            WITHOUT_COMPATIBILITY_SOURCE,
        ),
        (
            JvmDefaultMode::NoCompatibility,
            "no-compatibility",
            WITH_COMPATIBILITY_SOURCE,
        ),
    ] {
        let ours = compile_source(mode, source, "Declared");
        let reference = compile_reference_source(flag, source, "Declared");
        assert_eq!(
            class_names(&ours),
            class_names(&reference),
            "-jvm-default={flag}: the emitted classes differ"
        );
        for (name, _) in &reference {
            assert_eq!(
                public_method_shape(&ours, name),
                public_method_shape(&reference, name),
                "-jvm-default={flag}: {name} diverges"
            );
        }
    }
}

#[test]
fn an_annotated_value_class_in_another_file_uses_its_own_default_mode() {
    const LIBRARY: &str = "package mode\n\
        interface Defaults {\n\
            fun answer(): Int = 42\n\
            val label: String get() = \"ready\"\n\
        }\n\
        @JvmInline\n\
        @JvmDefaultWithoutCompatibility\n\
        value class Lean(val raw: Int) : Defaults\n\
        fun libraryResult(): Boolean {\n\
            val direct = Lean(3)\n\
            return direct.answer() == 42 && direct.label == \"ready\"\n\
        }\n";
    const MAIN: &str = "package mode\n\
        fun box(): String {\n\
            if (!libraryResult()) return \"same-file\"\n\
            val direct = Lean(3)\n\
            val boxed: Defaults = direct\n\
            if (direct.answer() != 42 || boxed.answer() != 42) return \"function\"\n\
            if (direct.label != \"ready\" || boxed.label != \"ready\") return \"property\"\n\
            return \"OK\"\n\
        }\n";
    let sources = [("Defaults", LIBRARY), ("Main", MAIN)];
    let ours = compile_sources(JvmDefaultMode::Enable, &sources);
    let reference = compile_reference_sources("enable", &sources);
    let classes = common::ClassSets {
        reference: reference.iter().cloned().collect(),
        krusty: ours.iter().cloned().collect(),
    };
    for class in ["mode/Defaults", "mode/Lean"] {
        let (reference, krusty) = classes.class_listing(class);
        assert_eq!(krusty, reference, "{class} differs from kotlinc");
    }

    let stdlib = common::stdlib_jar();
    let ours_box = common::find_box_class(&ours).expect("krusty box class");
    let reference_box = common::find_box_class(&reference).expect("kotlinc box class");
    let ours_result = common::run_box(&ours, &ours_box, std::slice::from_ref(&stdlib))
        .expect("JVM unavailable for krusty output");
    let reference_result = common::run_box(&reference, &reference_box, &[stdlib])
        .expect("JVM unavailable for kotlinc output");
    assert_eq!(ours_result, "OK");
    assert_eq!(reference_result, "OK");
    assert_eq!(ours_result, reference_result);
}

/// Property annotation carriers are static declarations, but their owner follows the interface
/// body strategy. A legacy holder owns the carrier without gaining an interface receiver.
#[test]
fn interface_property_annotation_carriers_keep_their_mode_selected_owner() {
    let source = r#"
annotation class PropertyMark(val value: String)
interface MarkerI {
    fun f(): String = "f"
    @PropertyMark("property")
    var p: String
        @PropertyMark("getter") get() = "p"
        @PropertyMark("setter") set(value) {}
}
class MarkerC : MarkerI
"#;
    for (mode, flag) in [
        (JvmDefaultMode::Disable, "disable"),
        (JvmDefaultMode::Enable, "enable"),
        (JvmDefaultMode::NoCompatibility, "no-compatibility"),
    ] {
        let ours = compile_source(mode, source, "Marker");
        let reference = compile_reference_source(flag, source, "Marker");
        for owner in ["MarkerI", "MarkerI$DefaultImpls"] {
            let actual = ours
                .iter()
                .find_map(|(name, bytes)| (name == owner).then_some(bytes));
            let expected = reference
                .iter()
                .find_map(|(name, bytes)| (name == owner).then_some(bytes));
            let Some(expected) = expected else {
                assert!(actual.is_none(), "unexpected {owner} under {mode:?}");
                continue;
            };
            let actual = actual.unwrap_or_else(|| panic!("missing {owner} under {mode:?}"));
            if owner == "MarkerI$DefaultImpls" {
                assert_class_abi_matches(actual, expected, owner);
            }
            let marker_frame = |bytes: &[u8]| {
                krusty::jvm::classreader::parse_class(bytes)
                    .expect("parse annotation carrier owner")
                    .methods
                    .into_iter()
                    .filter(|method| method.name == "getP$annotations")
                    .map(|method| (method.name, method.descriptor, method.access))
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                marker_frame(actual),
                marker_frame(expected),
                "{owner} under {mode:?}"
            );
        }
    }
}

/// A class declared in a defaulted interface member's default argument is enclosed by the
/// member's `$default` stub, which is a static of `$DefaultImpls` under `disable` and of the
/// interface itself under `enable`.
#[test]
fn a_class_in_an_interface_default_argument_is_enclosed_by_the_stub_that_holds_it() {
    const SOURCE: &str = "interface EncI { fun g(o: Any = object {}): Any = o }\n";
    for (mode, flag) in [
        (JvmDefaultMode::Disable, "disable"),
        (JvmDefaultMode::Enable, "enable"),
    ] {
        let ours = compile_source(mode, SOURCE, "EncI");
        let reference = compile_reference_source(flag, SOURCE, "EncI");
        assert_eq!(class_names(&ours), class_names(&reference), "{flag}");
        for (name, bytes) in ours.iter().filter(|(name, _)| name.starts_with("EncI$g")) {
            let expected = reference
                .iter()
                .find_map(|(other, bytes)| (other == name).then_some(bytes))
                .expect("kotlinc class");
            assert_eq!(bytes, expected, "{flag}: {name}");
        }
    }
}
