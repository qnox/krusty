use super::*;

#[test]
fn local_classifier_header_resolves_statement_local_type_alias() {
    let source = r#"
abstract class A { abstract val p: String }
fun make(): A {
    typealias Text = String
    class B(override val p: Text) : A()
    return B("OK")
}
"#;
    let inputs = [SourceInput::kotlin(source).with_file_stem("LocalAliasHeader")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &crate::features::Session::default(),
        &mut diagnostics,
    );

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("ordinary local declarations must not block Pass-1 finalization")
        .module
        .index();
    let classifier_declaration = (0..index.declaration_count())
        .map(|raw| crate::fir::DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .declaration_header(*declaration)
                .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS))
                && index
                    .local_class_name_provenance(*declaration)
                    .is_some_and(|provenance| {
                        provenance
                            .segments
                            .last()
                            .is_some_and(|segment| segment == "B")
                    })
        })
        .expect("stable local B declaration");
    let classifier = index
        .classifier_header(classifier_declaration)
        .expect("checked local B classifier header");
    assert_eq!(
        index
            .declaration_name(classifier_declaration)
            .and_then(|name| name.rsplit('.').next()),
        Some("B"),
    );
    assert_eq!(
        index.classifier_identity(classifier_declaration),
        Some(classifier.classifier),
    );
    let constructor = (0..index.declaration_count())
        .map(|raw| crate::fir::DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .declaration_header(*declaration)
                .is_some_and(|header| {
                    header.owner == Some(classifier_declaration)
                        && header.kind == crate::fir::DeclarationKind::Constructor
                })
        })
        .expect("stable B constructor declaration");
    assert!(
        index.signature(constructor).is_none(),
        "an ordinary local constructor header is Pass-2 lexical work"
    );

    let census = crate::frontend::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}

#[test]
fn constructor_and_enum_entry_anonymous_objects_take_executable_owners() {
    let source = r#"
interface Signal { fun fire(): Int }
open class Base(val s: Signal)
open class Outer(
    val p: Signal = object : Signal { override fun fire() = 1 },
) : Base(object : Signal { override fun fire() = 2 }) {
    constructor(a: Int, b: Signal = object : Signal { override fun fire() = a }) : this(b) {
        val c = object : Signal { override fun fire() = 4 }
    }
    class Nested {
        fun tag(): Int = 5
    }
}
enum class E(val s: Signal) {
    ONE(object : Signal { override fun fire() = 6 }),
    TWO(object : Signal { override fun fire() = 9 }) {
        val bodyProp: Signal = object : Signal { override fun fire() = 10 }
        fun bodySignal() = object : Signal { override fun fire() = 8 }
    };
    class Nested {
        fun tag(): Int = 7
    }
}
"#;
    let inputs = [SourceInput::kotlin(source).with_file_stem("ConstructorAndEnumAnonymousOwners")];
    let mut diagnostics = DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &crate::features::Session::default(),
        &mut diagnostics,
    );
    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);

    let streamed = analysis
        .streamed
        .take()
        .expect("the module headers must finalize in Pass 1");
    let (index, _, _, _) = streamed.module.into_parts();
    let mut anonymous_owners = Vec::new();
    let mut enum_class = None;
    for raw in 0..index.declaration_count() {
        let declaration = crate::fir::DeclarationId::from_raw(raw as u32);
        let Some(header) = index.declaration_header(declaration) else {
            continue;
        };
        if header.kind == crate::fir::DeclarationKind::Classifier
            && index.declaration_name(declaration) == Some("E")
        {
            enum_class = Some(declaration);
        }
        if header.kind == crate::fir::DeclarationKind::Classifier
            && header
                .flags
                .has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT)
        {
            let owner = index
                .declaration_anchor(declaration)
                .and_then(|anchor| anchor.owner)
                .expect("anonymous object must have an executable owner anchor");
            let owner_kind = index
                .declaration_anchor(owner)
                .expect("owner must have an anchor")
                .kind;
            anonymous_owners.push(owner_kind);
        }
    }
    let enum_class = enum_class.expect("enum class E must be indexed");
    let entry_names = index
        .owned_declarations(enum_class)
        .iter()
        .copied()
        .filter(|declaration| {
            index
                .declaration_anchor(*declaration)
                .is_some_and(|anchor| anchor.kind == crate::fir::DeclarationKind::EnumEntry)
        })
        .filter_map(|entry| {
            let anchor = index.declaration_anchor(entry)?;
            Some((anchor.sibling, index.declaration_name(entry)?.to_owned()))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        entry_names,
        vec![(0, "ONE".to_string()), (1, "TWO".to_string())],
        "enum entries must preserve source ordinal order even when a later entry has body members"
    );
    assert_eq!(anonymous_owners.len(), 8, "{anonymous_owners:?}");
    assert_eq!(
        anonymous_owners
            .iter()
            .filter(|kind| **kind == crate::fir::DeclarationKind::Constructor)
            .count(),
        4,
        "{anonymous_owners:?}"
    );
    assert_eq!(
        anonymous_owners
            .iter()
            .filter(|kind| **kind == crate::fir::DeclarationKind::Classifier)
            .count(),
        2,
        "{anonymous_owners:?}"
    );
    // The two written in an entry body belong to the declarations of that body's class.
    assert_eq!(
        [
            crate::fir::DeclarationKind::Property,
            crate::fir::DeclarationKind::Function
        ]
        .map(|owned| anonymous_owners
            .iter()
            .filter(|kind| **kind == owned)
            .count()),
        [1, 1],
        "{anonymous_owners:?}"
    );
}

#[test]
fn nested_class_pass_two_root_skips_enclosing_classifier_local_declarations() {
    // An outer classifier with a nested class and a secondary constructor anonymous object must
    // keep the nested class's checked local-signature publication disjoint from the constructor's.
    let source = r#"
interface Signal { fun fire(): Int }
open class Outer {
    class Nested {
        fun read(): Int = 1
    }
    constructor()
    constructor(x: Int) : this() {
        val local = object : Signal { override fun fire() = x }
    }
}
"#;
    let inputs = [SourceInput::kotlin(source).with_file_stem("NestedRootDisjointFromOuter")];
    let mut diagnostics = DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &crate::features::Session::default(),
        &mut diagnostics,
    );
    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    let source_id = crate::fir::SourceFileId::from_raw(0);
    let streamed = analysis
        .streamed
        .take()
        .expect("the module headers must finalize in Pass 1");
    let (mut index, _, _, _) = streamed.module.into_parts();
    let active = crate::fir::ActiveSourceDeclarations::bind_complete_source(
        &analysis.files[0],
        source_id,
        &index,
    )
    .expect("active bindings");
    let nested_root = (0..index.declaration_count())
        .map(|raw| crate::fir::DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            active
                .class(&analysis.files[0], *declaration)
                .is_some_and(|(_, class)| class.name.rsplit('.').next() == Some("Nested"))
        })
        .expect("stable Nested classifier");
    let nested_body = index
        .owned_declaration(nested_root, crate::fir::DeclarationKind::Constructor, 0)
        .expect("Nested primary constructor");
    let nested_bodies = crate::fx_hash::HashSet::from_iter([nested_body]);
    let checked_info = analysis.types[0]
        .as_ref()
        .expect("Pass 2 checked local declarations");
    crate::resolve::publish_checked_local_signatures_in_active_root(
        &analysis.files[0],
        &active,
        source_id,
        &analysis.symbols,
        checked_info,
        &mut index,
        nested_root,
        &nested_bodies,
    )
    .expect("checking Nested's active root must not pull Outer's local declarations");
    crate::resolve::publish_checked_local_signatures(
        &analysis.files[0],
        source_id,
        &analysis.symbols,
        checked_info,
        &mut index,
    )
    .expect("checked local signatures must publish");
}

#[test]
fn nested_local_parent_uses_outer_function_capture_not_nearer_class_formal() {
    assert_streaming_frontend(
        r#"interface Callback { fun foo() }
           interface Values<in T> { fun accept(value: T) }
           interface Combined<in T> : Values<T>, Callback
           interface Observer<in T>
           interface CombinedObserver<in T> : Observer<T>, Combined<T>
           fun <Outer> test(emitter: Combined<Outer>) {
               class Local<Near> : CombinedObserver<Outer>, Callback by emitter {
                   override fun accept(value: Outer) {}
                   fun enter(value: Outer) {
                       class Nested : CombinedObserver<Outer>, Observer<Outer> by this,
                           Combined<Outer> by emitter
                   }
               }
           }"#,
        "NestedLocalCaptureIdentity",
    );
}
