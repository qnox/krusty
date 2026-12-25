//! The class a callable reference compiles to, in the shape kotlinc's `FunctionReferenceLowering`
//! gives it.
//!
//! The carrier declares its own specialized `invoke` over the function type's parameters, which
//! calls the referenced declaration directly (boxing a scalar result that overrides the generic
//! `R`, and returning nothing for `Unit`), plus the erased `FunctionN.invoke(Object…)Object`
//! bridge to it. The class is synthetic, carries the generic header `FunctionReferenceImpl` +
//! `FunctionN<P…, R>`, and its use site casts the carrier to the function type.
//!
//! The comparison pins the carrier contract this pass owns: class/member flags and descriptors,
//! every method's raw `Code` components, and the raw Kotlin-metadata annotation. Enclosure
//! attributes (`EnclosingMethod`/`InnerClasses`) belong to the following local-class enclosure
//! realization and are deliberately outside this test. A carrier with a single dispatching
//! `invoke` also runs, so only this structural contract tells the two paths apart.

use super::common;

fn assert_same_owned_carrier_contract(class: &str, ours: &[u8], reference: &[u8]) {
    use krusty::jvm::classreader::{parse_class, read_class_attribute, read_method_code};

    let ours_info =
        parse_class(ours).unwrap_or_else(|error| panic!("parse krusty {class}: {error:?}"));
    let reference_info =
        parse_class(reference).unwrap_or_else(|error| panic!("parse kotlinc {class}: {error:?}"));

    assert_eq!(
        ours_info.major, reference_info.major,
        "{class}: class version"
    );
    assert_eq!(
        ours_info.access, reference_info.access,
        "{class}: class flags"
    );
    assert_eq!(
        ours_info.this_class, reference_info.this_class,
        "{class}: class name"
    );
    assert_eq!(
        ours_info.super_class, reference_info.super_class,
        "{class}: superclass"
    );
    assert_eq!(
        ours_info.interfaces(),
        reference_info.interfaces(),
        "{class}: interfaces"
    );
    assert_eq!(
        ours_info.signature, reference_info.signature,
        "{class}: generic header"
    );
    assert_eq!(ours_info.fields, reference_info.fields, "{class}: fields");
    assert_eq!(
        ours_info.methods, reference_info.methods,
        "{class}: methods"
    );
    assert_eq!(
        read_class_attribute(ours, "RuntimeVisibleAnnotations"),
        read_class_attribute(reference, "RuntimeVisibleAnnotations"),
        "{class}: raw Kotlin metadata annotation",
    );
    assert_eq!(
        common::raw_kotlin_metadata(ours),
        common::raw_kotlin_metadata(reference),
        "{class}: Kotlin metadata payload",
    );

    for method in &ours_info.methods {
        let ours_code = read_method_code(ours, &method.name, &method.descriptor);
        let reference_code = read_method_code(reference, &method.name, &method.descriptor);
        match (ours_code, reference_code) {
            (None, None) => {}
            (Some(ours), Some(reference)) => {
                assert_eq!(
                    ours.max_stack, reference.max_stack,
                    "{class}.{}: max_stack",
                    method.name
                );
                assert_eq!(
                    ours.max_locals, reference.max_locals,
                    "{class}.{}: max_locals",
                    method.name
                );
                assert_eq!(
                    ours.code, reference.code,
                    "{class}.{}: bytecode",
                    method.name
                );
                assert_eq!(
                    ours.stackmap, reference.stackmap,
                    "{class}.{}: stack map",
                    method.name
                );
                assert_eq!(
                    ours.locals, reference.locals,
                    "{class}.{}: local variables",
                    method.name
                );
                assert_eq!(
                    ours.lines, reference.lines,
                    "{class}.{}: line numbers",
                    method.name
                );
                assert_eq!(
                    ours.source_file, reference.source_file,
                    "{class}.{}: source file",
                    method.name
                );
                assert_eq!(
                    ours.defining_class, reference.defining_class,
                    "{class}.{}: defining class",
                    method.name
                );
                assert_eq!(
                    ours.dependency_source_map, reference.dependency_source_map,
                    "{class}.{}: source map",
                    method.name
                );
                assert_eq!(
                    ours.bootstrap_methods, reference.bootstrap_methods,
                    "{class}.{}: bootstrap methods",
                    method.name
                );
                let ours_handlers = ours
                    .handlers
                    .iter()
                    .map(|handler| {
                        (
                            handler.start_pc,
                            handler.end_pc,
                            handler.handler_pc,
                            handler.catch_type,
                        )
                    })
                    .collect::<Vec<_>>();
                let reference_handlers = reference
                    .handlers
                    .iter()
                    .map(|handler| {
                        (
                            handler.start_pc,
                            handler.end_pc,
                            handler.handler_pc,
                            handler.catch_type,
                        )
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    ours_handlers, reference_handlers,
                    "{class}.{}: handlers",
                    method.name
                );
            }
            (ours, reference) => panic!(
                "{class}.{}{}: Code presence differs (krusty {}, kotlinc {})",
                method.name,
                method.descriptor,
                ours.is_some(),
                reference.is_some(),
            ),
        }
    }
}

const SOURCE: &str = "class Parcel(val label: String)\n\
fun wrap(label: String): Parcel = Parcel(label)\n\
fun deliver(parcel: Parcel) {}\n\
fun echo(value: Any?): Any? = value\n\
class Courier(val name: String) {\n\
\x20   fun sign(parcel: Parcel): String = name + parcel.label\n\
}\n\
fun route(): String {\n\
\x20   val make: (String) -> Parcel = ::wrap\n\
\x20   val drop: (Parcel) -> Unit = ::deliver\n\
\x20   val courier = Courier(\"c\")\n\
\x20   val bound: (Parcel) -> String = courier::sign\n\
\x20   val unbound: (Courier, Parcel) -> String = Courier::sign\n\
\x20   val build: (String) -> Parcel = ::Parcel\n\
\x20   val same: (Any?) -> Any? = ::echo\n\
\x20   val first = make(\"x\")\n\
\x20   drop(first)\n\
\x20   val second = build(\"y\")\n\
\x20   val third = build(\"z\")\n\
\x20   return bound(second) + unbound(courier, third)\n\
}\n\
fun box(): String = if (route() == \"cycz\") \"OK\" else \"fail: \" + route()\n";

const CARRIERS: &[&str] = &[
    "ReferenceInvokeKt$route$make$1",
    "ReferenceInvokeKt$route$drop$1",
    "ReferenceInvokeKt$route$bound$1",
    "ReferenceInvokeKt$route$unbound$1",
    "ReferenceInvokeKt$route$build$1",
    // Its specialization is already the erased `Function1.invoke`, so it has no bridge.
    "ReferenceInvokeKt$route$same$1",
];

/// One source compiled by both compilers, and the carrier classes whose contract it pins.
struct Fixture<'a> {
    source: &'a str,
    stem: &'a str,
    carriers: &'a [&'a str],
    /// A dependency both compilers read as kotlinc compiled it.
    dependency: Option<&'a str>,
}

const FIXTURE: Fixture<'static> = Fixture {
    source: SOURCE,
    stem: "ReferenceInvoke",
    carriers: CARRIERS,
    dependency: None,
};

/// `javap -p -c -s` of `class` from both compilers, with constant-pool indices and column
/// alignment removed so two pools interned in different orders compare equal.
fn disassembly_both(
    fixture: &Fixture<'_>,
    classes: &[&str],
) -> Option<Vec<(String, String, String)>> {
    let dir = common::scratch_dir()?;
    let reference_dir = dir.join("ref");
    let ours_dir = dir.join("out");
    std::fs::create_dir_all(&reference_dir).ok()?;
    std::fs::create_dir_all(&ours_dir).ok()?;
    let source_path = dir.join(format!("{}.kt", fixture.stem));
    std::fs::write(&source_path, fixture.source).ok()?;
    let dependency = match fixture.dependency {
        Some(source) => Some(common::kotlinc_library(source)?),
        None => None,
    };
    let mut arguments = vec![
        "-d".to_string(),
        reference_dir.to_string_lossy().into_owned(),
    ];
    if let Some(dependency) = &dependency {
        arguments.push("-cp".to_string());
        arguments.push(dependency.to_string_lossy().into_owned());
    }
    arguments.push(source_path.to_string_lossy().into_owned());
    let (code, stderr) = common::kotlinc_compile(&arguments)?;
    assert_eq!(code, 0, "kotlinc failed: {stderr}");
    let mut classpath = vec![common::stdlib_jar()];
    classpath.extend(dependency.clone());
    let emitted = common::compile_in_process_metadata_cp(fixture.source, fixture.stem, &classpath)
        .expect("krusty compiles the carriers");
    for (name, bytes) in &emitted {
        let path = ours_dir.join(format!("{name}.class"));
        std::fs::create_dir_all(path.parent().expect("class parent")).ok()?;
        std::fs::write(&path, bytes).ok()?;
    }
    let normalize = |dump: String| {
        dump.lines()
            .filter(|line| !line.starts_with("Compiled from"))
            .map(|line| {
                line.split_whitespace()
                    .filter(|word| !word.starts_with('#'))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let dump = |root: &std::path::Path, class: &str| {
        let mut roots = vec![root.to_path_buf()];
        roots.extend(dependency.clone());
        let classpath = std::env::join_paths(roots).expect("class roots join");
        common::javap(&["-p", "-c", "-s", "-cp", &classpath.to_string_lossy(), class])
            .map(normalize)
    };
    let mut out = Vec::new();
    for class in classes {
        if fixture.carriers.contains(class) {
            let reference = std::fs::read(reference_dir.join(format!("{class}.class")))
                .unwrap_or_else(|error| panic!("kotlinc did not emit {class}: {error}"));
            let ours = std::fs::read(ours_dir.join(format!("{class}.class")))
                .unwrap_or_else(|error| panic!("krusty did not emit {class}: {error}"));
            assert_same_owned_carrier_contract(class, &ours, &reference);
        }
        out.push((
            class.to_string(),
            dump(&reference_dir, class)?,
            dump(&ours_dir, class)?,
        ));
    }
    Some(out)
}

#[test]
fn reference_carriers_declare_kotlincs_specialized_invoke_and_bridge() {
    let Some(dumps) = disassembly_both(&FIXTURE, CARRIERS) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    for (class, reference, ours) in dumps {
        assert_eq!(ours, reference, "{class}: carrier differs from kotlinc");
    }
}

/// The use site hands the carrier on as the function type, as kotlinc's implicit cast does.
#[test]
fn reference_use_site_casts_the_carrier_to_its_function_type() {
    let Some(dumps) = disassembly_both(&FIXTURE, &["ReferenceInvokeKt"]) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    let route = |dump: &str| {
        dump.lines()
            .skip_while(|line| !line.starts_with("public static final java.lang.String route()"))
            .take_while(|line| !line.starts_with("public static final java.lang.String box()"))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    for (class, reference, ours) in dumps {
        let reference = route(&reference);
        assert!(!reference.is_empty(), "{class}: kotlinc emitted route()");
        assert_eq!(
            route(&ours),
            reference,
            "{class}.route differs from kotlinc"
        );
    }
}

#[test]
fn reference_carriers_run() {
    common::expect_box_same_as_kotlinc(SOURCE, "ReferenceInvokeRun");
}

/// Shapes that cannot yet move their adapter into the carrier retain the dispatching `invoke`.
/// This pins executable behavior only. Exact class parity is not claimed for the retained path:
/// its specialized invoke/bridge, capture fields, and metadata remain migration work. The owning
/// backend unit test separately pins the exact decision that keeps these shapes on that path.
#[test]
fn retained_dispatching_reference_shapes_run() {
    let source = "class Host(val prefix: String) {\n\
         \x20   fun shapes(): String {\n\
         \x20       fun local(value: String): String = prefix + value\n\
         \x20       val captured: (String) -> String = ::local\n\
         \x20       arrayOf<Any>(captured)\n\
         \x20       return captured(\"!\")\n\
         \x20   }\n\
         }\n\
         fun box(): String = if (Host(\"K\").shapes() == \"K!\") \"OK\" else \"fail\"\n";
    let emitted = common::compile_in_process_metadata_cp(
        source,
        "ReferenceInvokeRetainedRun",
        &[common::stdlib_jar()],
    )
    .expect("krusty compiles retained reference shapes");
    let retained_plan = emitted
        .iter()
        .filter(|(name, _)| name.contains("$shapes$"))
        .map(|(name, bytes)| {
            let info =
                krusty::jvm::classreader::parse_class(bytes).expect("parse retained carrier");
            (
                name.clone(),
                info.fields
                    .iter()
                    .map(|field| (field.name.clone(), field.access, field.descriptor.clone()))
                    .collect::<Vec<_>>(),
                info.methods
                    .iter()
                    .map(|method| {
                        (
                            method.name.clone(),
                            method.access,
                            method.descriptor.clone(),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    // kotlinc's own carrier for a local function that captures the dispatch receiver: the
    // receiver in `this$0`, the function's own `invoke(String)`, and the erased bridge.
    let expected = vec![(
        "Host$shapes$captured$1".to_string(),
        vec![("this$0".to_string(), 0x1010, "LHost;".to_string())],
        vec![
            ("<init>".to_string(), 0, "(LHost;)V".to_string()),
            (
                "invoke".to_string(),
                0x0011,
                "(Ljava/lang/String;)Ljava/lang/String;".to_string(),
            ),
            (
                "invoke".to_string(),
                0x1041,
                "(Ljava/lang/Object;)Ljava/lang/Object;".to_string(),
            ),
        ],
    )];
    assert_eq!(
        retained_plan, expected,
        "a local function reference carrier must match the shape kotlinc emits",
    );
    common::expect_box_same_as_kotlinc(source, "ReferenceInvokeRetainedRun");
}

/// Compare `fixture`'s carriers with kotlinc's, then run its `box()` under both compilers.
fn assert_carriers_match_and_run(fixture: &Fixture<'_>) {
    let dumps =
        disassembly_both(fixture, fixture.carriers).expect("reference kotlinc is provisioned");
    for (class, reference, ours) in dumps {
        assert_eq!(ours, reference, "{class}: carrier differs from kotlinc");
    }
    let Some(dependency) = fixture.dependency else {
        common::expect_box_same_as_kotlinc(fixture.source, &format!("{}Run", fixture.stem));
        return;
    };
    let library = common::kotlinc_library(dependency).expect("reference kotlinc is provisioned");
    let reference = common::kotlinc_box_result_with_classpath(fixture.source, &[library]);
    assert_eq!(
        reference, "OK",
        "{}: kotlinc fixture must succeed",
        fixture.stem
    );
    assert_eq!(
        common::expect_box_run_against_kotlinc(dependency, fixture.source)
            .expect("reference kotlinc is provisioned"),
        reference,
        "{}: krusty and kotlinc box results differ",
        fixture.stem,
    );
}

const VALUE_CLASS_CONSTRUCTOR_SOURCE: &str = r##"@JvmInline
value class Tag(val raw: Int)

@JvmInline
value class Name(val raw: String)

class Held(vararg val all: Any)

class Wrap(val tag: Tag)

class Pair2(val tag: Tag, val name: Name?)

fun carriers(): Held = Held(::Wrap, ::Pair2)

fun box(): String {
    val all = carriers().all
    if ((all[0] as (Tag) -> Wrap)(Tag(4)).tag.raw != 4) return "wrap"
    if ((all[1] as (Tag, Name?) -> Pair2)(Tag(1), Name("n")).name?.raw != "n") return "pair"
    return "OK"
}
"##;

/// A constructor that declares a value-class parameter is private, so its reference reflects and
/// calls kotlinc's `DefaultConstructorMarker` accessor, still under the name `<init>`.
#[test]
fn value_class_constructor_references_reflect_the_marker_accessor() {
    assert_carriers_match_and_run(&Fixture {
        source: VALUE_CLASS_CONSTRUCTOR_SOURCE,
        stem: "ValueClassConstructorReference",
        dependency: None,
        carriers: &[
            "ValueClassConstructorReferenceKt$carriers$1",
            "ValueClassConstructorReferenceKt$carriers$2",
        ],
    });
}

const VALUE_CLASS_DEPENDENCY: &str = r##"package lib

@JvmInline
value class Id(val raw: Int)

fun decode(id: Id): Int = id.raw + 1

@JvmName("encoded")
fun encode(value: Int): Id = Id(value * 2)

fun Id.next(): Id = Id(raw + 1)
"##;

const VALUE_CLASS_DEPENDENCY_SOURCE: &str = r##"import lib.Id
import lib.decode
import lib.encode
import lib.next

class Held(vararg val all: Any)

fun carriers(): Held = Held(::decode, ::encode, Id::next)

fun box(): String {
    val all = carriers().all
    if ((all[0] as (Id) -> Int)(Id(41)) != 42) return "decode"
    if ((all[1] as (Int) -> Id)(21).raw != 42) return "encode"
    if ((all[2] as (Id) -> Id)(Id(1)).raw != 2) return "next"
    return "OK"
}
"##;

/// A dependency publishes its declaration's Kotlin name beside the JVM method a value-class hash
/// or `@JvmName` realizes it as. Its reference reflects the Kotlin name and calls, and signs, the
/// published method verbatim.
#[test]
fn dependency_value_class_references_keep_the_published_method() {
    assert_carriers_match_and_run(&Fixture {
        source: VALUE_CLASS_DEPENDENCY_SOURCE,
        stem: "ValueClassDependencyReference",
        dependency: Some(VALUE_CLASS_DEPENDENCY),
        carriers: &[
            "ValueClassDependencyReferenceKt$carriers$1",
            "ValueClassDependencyReferenceKt$carriers$2",
            "ValueClassDependencyReferenceKt$carriers$3",
        ],
    });
}

const SUSPEND_SOURCE: &str = r##"import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext

class Held(vararg val all: Any)

object Unused : Continuation<Any?> {
    override val context: CoroutineContext get() = EmptyCoroutineContext
    override fun resumeWith(result: Result<Any?>) {}
}

suspend fun later(value: Int): Int = value + 1
fun name(value: String): String = value

class Tank(val level: Int) {
    suspend fun fill(by: Int): Int = level + by
}

var drained = 0

suspend fun Tank.drain() {
    drained = level
}

fun carriers(tank: Tank): Held {
    val converted: suspend (String) -> String = ::name
    val declared = ::later
    val bound = tank::fill
    val unbound = Tank::fill
    val boundExtension = tank::drain
    return Held(converted, declared, bound, unbound, boundExtension)
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val all = carriers(Tank(10)).all
    if ((all[0] as (String, Continuation<Any?>) -> Any?)("n", Unused) != "n") return "converted"
    if ((all[1] as (Int, Continuation<Any?>) -> Any?)(41, Unused) != 42) return "declared"
    if ((all[2] as (Int, Continuation<Any?>) -> Any?)(5, Unused) != 15) return "bound"
    if ((all[3] as (Tank, Int, Continuation<Any?>) -> Any?)(Tank(1), 2, Unused) != 3) return "unbound"
    if ((all[4] as (Continuation<Any?>) -> Any?)(Unused) != Unit || drained != 10) return "drained"
    return "OK"
}
"##;

/// A suspend reference's carrier declares kotlinc's typed `invoke`, which takes the continuation
/// last and returns an object, plus the erased bridge that casts the continuation to it. This holds
/// for a suspend declaration, bound or not, and for an ordinary one converted to a suspend type.
#[test]
fn suspend_reference_carriers_declare_kotlincs_typed_invoke() {
    assert_carriers_match_and_run(&Fixture {
        source: SUSPEND_SOURCE,
        stem: "SuspendReferenceInvoke",
        dependency: None,
        carriers: &[
            "SuspendReferenceInvokeKt$carriers$converted$1",
            "SuspendReferenceInvokeKt$carriers$declared$1",
            "SuspendReferenceInvokeKt$carriers$bound$1",
            "SuspendReferenceInvokeKt$carriers$unbound$1",
            "SuspendReferenceInvokeKt$carriers$boundExtension$1",
        ],
    });
}

const VALUE_CLASS_SOURCE: &str = r##"class Held(vararg val all: Any)

@JvmInline
value class Tag(val text: String) {
    fun mark(): String = text + "#"
}

@JvmInline
value class Num(val raw: Int)

@JvmInline
value class Crate(val item: Any)

fun Tag.shout(): String = text + "!"
fun makeTag(text: String): Tag = Tag(text)
fun bump(num: Num): Num = Num(num.raw + 1)
fun widen(value: UInt): Long = 7L
fun maybe(tag: Tag?): String = if (tag == null) "none" else tag.text
fun pack(item: Any): Crate = Crate(item)
fun unsign(value: Int): UInt = 9u

fun carriers(tag: Tag): Held {
    val extension = Tag::shout
    val made = ::makeTag
    val bumped = ::bump
    val widened = ::widen
    val member = Tag::mark
    val boundMember = tag::mark
    val boundExtension = tag::shout
    val nullable = ::maybe
    val packed = ::pack
    val unsigned = ::unsign
    return Held(
        extension, made, bumped, widened, member, boundMember, boundExtension, nullable, packed,
        unsigned,
    )
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val tag = Tag("t")
    val all = carriers(tag).all
    if ((all[0] as (Tag) -> String)(tag) != "t!") return "extension"
    if ((all[1] as (String) -> Tag)("m") != Tag("m")) return "made"
    if ((all[2] as (Num) -> Num)(Num(1)) != Num(2)) return "bumped"
    if ((all[3] as (UInt) -> Long)(3u) != 7L) return "widened"
    if ((all[4] as (Tag) -> String)(tag) != "t#") return "member"
    if ((all[5] as () -> String)() != "t#") return "bound member"
    if ((all[6] as () -> String)() != "t!") return "bound extension"
    val nullable = all[7] as (Tag?) -> String
    if (nullable(null) != "none") return "nullable null"
    if (nullable(tag) != "t") return "nullable value"
    if ((all[8] as (Any) -> Crate)("c") != Crate("c")) return "packed"
    if ((all[9] as (Int) -> UInt)(1) != 9u) return "unsigned"
    return "OK"
}
"##;

/// A reference whose signature mentions a value class gets kotlinc's typed `invoke`, mangled over
/// the carriers it takes and returns, and a bridge that unboxes each value-class argument (keeping
/// a null one null) and boxes a value-class or unsigned result, even where the mangled invoke
/// erases to the bridge's own descriptor. A value-class member is reflected as its static
/// implementation over the carrier.
#[test]
fn value_class_reference_carriers_declare_kotlincs_mangled_invoke() {
    assert_carriers_match_and_run(&Fixture {
        source: VALUE_CLASS_SOURCE,
        stem: "ValueClassReferenceInvoke",
        dependency: None,
        carriers: &[
            "ValueClassReferenceInvokeKt$carriers$extension$1",
            "ValueClassReferenceInvokeKt$carriers$made$1",
            "ValueClassReferenceInvokeKt$carriers$bumped$1",
            "ValueClassReferenceInvokeKt$carriers$widened$1",
            "ValueClassReferenceInvokeKt$carriers$member$1",
            "ValueClassReferenceInvokeKt$carriers$boundMember$1",
            "ValueClassReferenceInvokeKt$carriers$boundExtension$1",
            "ValueClassReferenceInvokeKt$carriers$nullable$1",
            "ValueClassReferenceInvokeKt$carriers$packed$1",
            "ValueClassReferenceInvokeKt$carriers$unsigned$1",
        ],
    });
}

const EXTENSION_SOURCE: &str = r##"class Held(vararg val all: Any)

class Gauge(val level: Int)

fun Gauge.read(): Int = level
fun String.twice(): String = this + this

fun carriers(gauge: Gauge): Held {
    val unbound = Gauge::read
    val text = String::twice
    val boundText = "x"::twice
    val bound = gauge::read
    return Held(unbound, text, boundText, bound)
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val all = carriers(Gauge(4)).all
    if ((all[0] as (Gauge) -> Int)(Gauge(3)) != 3) return "unbound"
    if ((all[1] as (String) -> String)("y") != "yy") return "text"
    if ((all[2] as () -> String)() != "xx") return "bound text"
    if ((all[3] as () -> Int)() != 4) return "bound"
    return "OK"
}
"##;

/// An extension reference is reflected with its receiver as the declaration's first parameter,
/// and a bound one enters the reference's line at its call, after the stored receiver is read.
#[test]
fn extension_reference_carriers_reflect_the_receiver_parameter() {
    assert_carriers_match_and_run(&Fixture {
        source: EXTENSION_SOURCE,
        stem: "ExtensionReferenceInvoke",
        dependency: None,
        carriers: &[
            "ExtensionReferenceInvokeKt$carriers$unbound$1",
            "ExtensionReferenceInvokeKt$carriers$text$1",
            "ExtensionReferenceInvokeKt$carriers$boundText$1",
            "ExtensionReferenceInvokeKt$carriers$bound$1",
        ],
    });
}

const LOCAL_FUNCTION_SOURCE: &str = r##"class Held(vararg val all: Any)

fun carriers(k: Int, label: String, wide: Long): Held {
    fun twice(x: Int): Int = x * 2
    fun shift(x: Int): Int = x + k
    fun describe(x: Int): String = label + x + wide
    val plain = ::twice
    val offset = ::shift
    val text = ::describe
    return Held(plain, offset, text)
}

fun box(): String {
    val all = carriers(40, "n", 7L).all
    if ((all[0] as (Int) -> Int)(21) != 42) return "plain"
    if ((all[1] as (Int) -> Int)(2) != 42) return "offset"
    if ((all[2] as (Int) -> String)(4) != "n47") return "text"
    return "OK"
}
"##;

/// A local function is reflected on kotlinc's `Intrinsics$Kotlin` owner under its lifted
/// signature, and a carrier stores each captured value in a synthetic field named after it.
#[test]
fn local_function_reference_carriers_store_named_captures() {
    assert_carriers_match_and_run(&Fixture {
        source: LOCAL_FUNCTION_SOURCE,
        stem: "LocalFunctionReferenceInvoke",
        dependency: None,
        carriers: &[
            "LocalFunctionReferenceInvokeKt$carriers$plain$1",
            "LocalFunctionReferenceInvokeKt$carriers$offset$1",
            "LocalFunctionReferenceInvokeKt$carriers$text$1",
        ],
    });
}

const SHARED_CAPTURE_SOURCE: &str = r##"class Held(vararg val all: Any)

var total = 0L

fun carriers(): Held {
    var count = 0
    var sum = 0L
    var seen = "K"
    fun note(value: String): String {
        seen += value
        return seen
    }
    fun bump(by: Int): Int {
        count += by
        return count
    }
    fun add(by: Long): Long {
        sum += by
        total = sum
        return sum
    }
    val counter = ::bump
    val adder = ::add
    val noter = ::note
    counter(1)
    return Held(counter, adder, noter)
}

fun box(): String {
    val all = carriers().all
    if ((all[0] as (Int) -> Int)(2) != 3) return "counter"
    if ((all[1] as (Long) -> Long)(40L) != 40L || total != 40L) return "adder"
    if ((all[2] as (String) -> String)("!") != "K!") return "noter"
    return "OK"
}
"##;

/// A local function that writes a captured `var` shares the variable's cell with its reference:
/// the carrier stores that cell in a field named after the variable and passes it to the lifted
/// function, which names it after the variable too. An object cell is typed `Ref.ObjectRef<T>`,
/// so the carrier's field and constructor carry that generic `Signature`.
#[test]
fn shared_capture_reference_carriers_store_the_cell() {
    assert_carriers_match_and_run(&Fixture {
        source: SHARED_CAPTURE_SOURCE,
        stem: "SharedCaptureReferenceInvoke",
        dependency: None,
        carriers: &[
            "SharedCaptureReferenceInvokeKt$carriers$counter$1",
            "SharedCaptureReferenceInvokeKt$carriers$adder$1",
            "SharedCaptureReferenceInvokeKt$carriers$noter$1",
        ],
    });
}

const MIXED_CAPTURE_SOURCE: &str = r##"fun mixed(step: Int): Int {
    var count = 0
    fun bump(by: Int): Int {
        count += by * step
        return count
    }
    val counter = ::bump
    return counter(1)
}

fun box(): String = if (mixed(2) == 2) "OK" else "fail"
"##;

const CAPTURE_NAMES_SOURCE: &str = r##"fun literal(): Int {
    var c = 0
    val l = { c += 1 }
    l()
    return c
}

fun anonymous(): Int {
    var c = 0
    val l = fun(): Int {
        c += 1
        return c
    }
    return l()
}

fun copied(): Int {
    val step = 2
    fun bump(by: Int): Int = by * step
    return bump(1)
}

fun nested(): Int {
    val a = 1
    fun outer(): Int {
        val b = 2
        fun inner(): Int = a + b
        return inner()
    }
    return outer()
}

fun looped(): Int {
    var t = 0
    for (i in 0..2) {
        fun f(): Int = i
        t += f()
    }
    return t
}
"##;

/// kotlinc's `LocalDeclarationsLowering` names a lifted parameter after what it captures: a
/// variable keeps its own name when a named local function or an anonymous function captures it,
/// a shared cell included; a captured parameter, and whatever a lambda literal captures, gets a
/// `$` prefix. A value captured from further out is named where it was declared. The lifted
/// functions' code and `LocalVariableTable` match kotlinc for each form.
#[test]
fn lifted_functions_name_their_captures_like_kotlinc() {
    let lifted = [
        (
            SHARED_CAPTURE_SOURCE,
            "SharedCaptureLifted",
            "private static final int carriers$bump",
        ),
        (
            SHARED_CAPTURE_SOURCE,
            "SharedCaptureLifted",
            "private static final long carriers$add",
        ),
        (
            SHARED_CAPTURE_SOURCE,
            "SharedCaptureLifted",
            "private static final java.lang.String carriers$note",
        ),
        (
            MIXED_CAPTURE_SOURCE,
            "MixedCaptureLifted",
            "private static final int mixed$bump",
        ),
        (
            CAPTURE_NAMES_SOURCE,
            "CaptureNames",
            "private static final kotlin.Unit literal$lambda$0",
        ),
        (
            CAPTURE_NAMES_SOURCE,
            "CaptureNames",
            "private static final int anonymous$lambda$0",
        ),
        (
            CAPTURE_NAMES_SOURCE,
            "CaptureNames",
            "private static final int copied$bump",
        ),
        (
            CAPTURE_NAMES_SOURCE,
            "CaptureNames",
            "private static final int nested$outer",
        ),
        (
            CAPTURE_NAMES_SOURCE,
            "CaptureNames",
            "private static final int nested$outer$inner",
        ),
        (
            CAPTURE_NAMES_SOURCE,
            "CaptureNames",
            "private static final int looped$f",
        ),
    ];
    for (source, stem, method) in lifted {
        let class = format!("{stem}Kt");
        common::class_bytes_diff_against_kotlinc(stem, &[], source, &class, method)
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{diff}"));
    }
}

const HIGH_ARITY_SOURCE: &str = r##"class Held(vararg val all: Any)

fun wide(
    p0: Int, p1: Int, p2: Int, p3: Int, p4: Int, p5: Int, p6: Int, p7: Int, p8: Int, p9: Int,
    p10: Int, p11: Int, p12: Int, p13: Int, p14: Int, p15: Int, p16: Int, p17: Int, p18: Int,
    p19: Int, p20: Int, p21: Int, p22: String?
): Int = p0 + p21

var seen = ""

fun record(
    p0: Int, p1: Int, p2: Int, p3: Int, p4: Int, p5: Int, p6: Int, p7: Int, p8: Int, p9: Int,
    p10: Int, p11: Int, p12: Int, p13: Int, p14: Int, p15: Int, p16: Int, p17: Int, p18: Int,
    p19: Int, p20: Int, p21: Int, p22: Long, p23: String
) {
    seen = p23
}

fun carriers(): Held = Held(::wide, ::record)

fun box(): String {
    val all = carriers().all
    val wide = all[0] as (
        Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
        Int, Int, Int, Int, String?
    ) -> Int
    if (wide(1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 41, null) != 42) {
        return "wide"
    }
    val record = all[1] as (
        Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
        Int, Int, Int, Int, Long, String
    ) -> Unit
    record(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7L, "OK")
    return seen
}
"##;

/// Past the numbered `FunctionN` interfaces, a carrier declares kotlinc's typed `invoke` with a
/// scalar result, and an array bridge that checks the argument count before unboxing each one.
#[test]
fn high_arity_reference_carriers_declare_kotlincs_typed_invoke() {
    assert_carriers_match_and_run(&Fixture {
        source: HIGH_ARITY_SOURCE,
        stem: "HighArityReferenceInvoke",
        dependency: None,
        carriers: &[
            "HighArityReferenceInvokeKt$carriers$1",
            "HighArityReferenceInvokeKt$carriers$2",
        ],
    });
}

/// PLATFORM: JVM nominal function/reflection interface slots retain their callable invocation.
#[test]
fn nominal_function_slots_remain_invocable_through_their_declared_function_type() {
    common::expect_box_same_as_kotlinc(
        r#"fun step(value: Int): Int = value + 1
fun fromNominal(value: kotlin.Function1<Int, Int>): (Int) -> Int = value
fun fromReflective(value: kotlin.reflect.KFunction1<Int, Int>): (Int) -> Int = value
fun <P, R> fromGeneric(value: kotlin.Function1<P, R>): (P) -> R = value
open class DeclaredCallable : (Int) -> Int {
    override fun invoke(value: Int): Int = value + 1
}
class InheritedCallable : DeclaredCallable()
fun box(): String {
    val nominal: kotlin.Function1<Int, Int> = ::step
    val reflective: kotlin.reflect.KFunction1<Int, Int> = ::step
    if (fromNominal(nominal)(41) != 42) return "nominal"
    if (fromReflective(reflective)(41) != 42) return "reflective"
    if (fromGeneric(nominal)(41) != 42) return "generic"
    if (fromNominal(InheritedCallable())(41) != 42) return "inherited"
    return "OK"
}
"#,
        "NominalFunctionSubtyping",
    );
}
