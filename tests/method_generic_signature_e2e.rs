//! The generic `Signature` attribute kotlinc writes on a method. It writes none on a synthetic
//! method (a value class's private constructor), none on a lambda body, and none that only spells
//! the erased descriptor back.

use super::common;

const SIGNATURES: &str = "class Tag<T>(val label: T)\n\
@JvmInline value class Slot(val tag: Tag<String>)\n\
class Holder(val tags: Array<Tag<String>>, val plain: Array<String>)\n\
fun <T> apply(tag: Tag<T>, step: (Tag<T>) -> Tag<T>): Tag<T> = step(tag)\n\
fun box(): String {\n\
    val tag = apply(Tag(\"OK\")) { seen: Tag<String> -> seen }\n\
    val holder = Holder(arrayOf(tag), arrayOf(\"x\"))\n\
    return Slot(holder.tags[0]).tag.label\n\
}\n";

#[test]
fn signature_shapes_run() {
    common::expect_box_ok_with_stdlib(SIGNATURES, "Signatures");
}

#[test]
fn generic_signatures_match_kotlinc() {
    let krusty = common::expect_classes_with_stdlib(SIGNATURES, "Signatures");
    let dir = common::scratch_dir().expect("scratch directory");
    let path = dir.join("Signatures.kt");
    std::fs::write(&path, SIGNATURES).expect("write source");
    let out = dir.join("ref");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        out.to_string_lossy().into_owned(),
        path.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(code, 0, "kotlinc failed: {stderr}");
    // Only the methods this test is about: the value class's other members follow the value-class
    // lowering, which is covered elsewhere.
    for (class, methods) in [
        ("Slot", &["<init>"][..]),
        ("Holder", &["<init>", "getTags", "getPlain"][..]),
        ("SignaturesKt", &["apply", "box", "box$lambda$0"][..]),
    ] {
        let reference = std::fs::read(out.join(format!("{class}.class")))
            .unwrap_or_else(|_| panic!("kotlinc did not emit {class}"));
        let (_, emitted) = krusty
            .iter()
            .find(|(emitted, _)| emitted == class)
            .unwrap_or_else(|| panic!("krusty did not emit {class}"));
        assert_eq!(
            method_signatures(emitted, methods),
            method_signatures(&reference, methods),
            "{class}: generic method signatures"
        );
    }
}

/// The named methods' descriptor and generic `Signature`, in classfile order.
fn method_signatures(bytes: &[u8], methods: &[&str]) -> Vec<(String, String, Option<String>)> {
    let class = krusty::jvm::classreader::parse_class(bytes).expect("parse class");
    class
        .methods
        .iter()
        .filter(|method| methods.contains(&method.name.as_str()))
        .map(|method| {
            (
                method.name.clone(),
                method.descriptor.clone(),
                method.signature.clone(),
            )
        })
        .collect()
}

#[test]
fn captured_result_projections_match_kotlinc() {
    const SOURCE: &str = include_str!("box_regressions/capturedResultProjections.kt");
    const METHODS: &[&str] = &[
        "bounded",
        "boundedExplicit",
        "narrowed",
        "unspecified",
        "mapped",
        "memberOwner",
        "memberDistinct",
        "memberExplicit",
        "memberOut",
        "memberIn",
        "extensionOut",
        "extensionIn",
        "inNullable",
        "outCovariant",
        "inCovariant",
        "outContravariant",
        "inContravariant",
        "extensionOwner",
        "extensionDistinct",
        "memberOwnerMap",
        "memberDistinctMap",
        "extensionOwnerMap",
        "extensionDistinctMap",
        "samePartial",
        "swapPartial",
        "sameNestedPartial",
        "crossPartial",
        "inheritedSame",
        "inheritedOther",
        "inheritedProperty",
        "propertyDirect",
        "argumentDistinct",
        "argumentSame",
        "boundedRead",
        "invariantNestedRead",
        "covariantNestedRead",
        "contravariantNestedRead",
        "combined",
    ];
    let classes =
        common::classes_against_kotlinc_module(&[("CapturedResultProjections.kt", SOURCE)]);
    let expected = method_signatures(&classes.reference["CapturedResultProjectionsKt"], METHODS);
    let emitted = &classes.krusty["CapturedResultProjectionsKt"];
    assert_eq!(expected.len(), METHODS.len());
    assert_eq!(method_signatures(emitted, METHODS), expected);
}

#[test]
fn compiled_callees_keep_the_provenance_of_captured_result_arguments() {
    const LIBRARY: &str = r#"package sample

class Wrapper<T>(val value: T)
class Consumer<in T>
class Box<T : CharSequence>(val value: T) {
    fun same(): Box<T> = this
    fun member(): Wrapper<T> = Wrapper(value)
    val property: Wrapper<T> get() = Wrapper(value)
}
fun <T : CharSequence> Box<T>.extension(): Wrapper<T> = Wrapper(value)
val <T : CharSequence> Box<T>.extensionProperty: Wrapper<T> get() = Wrapper(value)
fun <T : CharSequence> ordinary(value: Box<T>): Wrapper<T> = Wrapper(value.value)
fun <T : CharSequence> nested(value: Box<T>): Wrapper<Wrapper<T>?> = Wrapper(Wrapper(value.value))
fun <T : CharSequence> sink(value: Box<T>): Consumer<Wrapper<T>?> = Consumer()
"#;
    const CLIENT: &str = r#"import sample.*

fun member(value: Box<*>) = value.member()
fun kept(value: Box<*>) = value.same()
fun property(value: Box<*>) = value.property
fun extension(value: Box<*>) = value.extension()
fun extensionProperty(value: Box<*>) = value.extensionProperty
fun readOrdinary(value: Box<*>) = ordinary(value)
fun readNested(value: Box<*>) = nested(value)
fun readSink(value: Box<*>) = sink(value)
"#;
    const METHODS: &[&str] = &[
        "member",
        "kept",
        "property",
        "extension",
        "extensionProperty",
        "readOrdinary",
        "readNested",
        "readSink",
    ];
    let classes = common::classes_against_kotlinc_lib("Client", &[("Library.kt", LIBRARY)], CLIENT)
        .expect("reference kotlinc is provisioned");
    let expected = method_signatures(&classes.reference["ClientKt"], METHODS);
    assert_eq!(expected.len(), METHODS.len());
    assert_eq!(
        method_signatures(&classes.krusty["ClientKt"], METHODS),
        expected
    );
}
