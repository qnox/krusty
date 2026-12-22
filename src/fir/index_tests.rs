use crate::diag::{DiagSink, Span};
use crate::features::Session;
use crate::libraries::EmptySymbolSource;
use crate::source::SourceInput;
use crate::types::Visibility;

use super::*;

#[test]
fn duplicate_classifier_identity_is_ambiguous_without_losing_forward_identities() {
    let mut index = ResolvedModuleIndex::default();
    let first = DeclarationId::from_raw(3);
    let second = DeclarationId::from_raw(6);
    let identity = crate::types::type_name("sample/Duplicate");
    let header = ResolvedDeclarationHeader {
        kind: DeclarationKind::Classifier,
        owner: None,
        name: None,
        visibility: crate::types::Visibility::Public,
        flags: DeclarationFlags::default(),
        initialization_order: None,
    };

    index.publish_declaration_header(first, header, Some("Duplicate"));
    index.publish_declaration_header(second, header, Some("Duplicate"));
    index.publish_classifier_identity(first, identity);
    index.publish_classifier_identity(second, identity);

    assert_eq!(index.classifier_identity(first), Some(identity));
    assert_eq!(index.classifier_identity(second), Some(identity));
    assert_eq!(index.classifier_declaration(identity), None);
}

#[test]
fn a_fork_publishes_declarations_the_frozen_module_and_its_other_forks_never_see() {
    let header = ResolvedDeclarationHeader {
        kind: DeclarationKind::Classifier,
        owner: None,
        name: None,
        visibility: crate::types::Visibility::Public,
        flags: DeclarationFlags::default(),
        initialization_order: None,
    };
    let module_class = DeclarationId::from_raw(0);
    let first_local = DeclarationId::from_raw(1);
    let second_local = DeclarationId::from_raw(2);
    let mut module = ResolvedModuleIndex::default();
    module.publish_declaration_header(module_class, header, Some("Module"));
    module.freeze();

    let mut first = module.fork();
    let mut second = module.fork();
    first.publish_declaration_header(first_local, header, Some("FirstLocal"));
    second.publish_declaration_header(second_local, header, Some("SecondLocal"));

    assert_eq!(first.declaration_name(module_class), Some("Module"));
    assert_eq!(first.declaration_name(first_local), Some("FirstLocal"));
    assert_eq!(first.declaration_header(second_local), None);
    assert!(first.declarations_named("SecondLocal").is_empty());
    assert_eq!(second.declaration_name(module_class), Some("Module"));
    assert_eq!(second.declaration_name(second_local), Some("SecondLocal"));
    assert_eq!(second.declaration_header(first_local), None);
    assert_eq!(module.declaration_header(first_local), None);
    assert_eq!(module.declaration_header(second_local), None);
    assert!(module.declarations_named("FirstLocal").is_empty());
    assert_eq!(module, module.fork());
}

#[test]
fn a_source_fork_keeps_the_inline_bodies_it_retains_from_the_module_and_other_forks() {
    let declarations = (0..3).map(DeclarationId::from_raw).collect::<Vec<_>>();
    let signatures = declarations
        .iter()
        .map(|declaration| {
            let signature = ResolvedSignature::new([], crate::types::Ty::Unit).unwrap();
            (*declaration, SignatureState::Resolved(signature))
        })
        .collect();
    let mut index = finalize_signatures(declarations, signatures).unwrap();
    let mut inline = |raw: u32, name: &str| {
        index.publish_function(
            CallableId::from_raw(raw),
            DeclarationId::from_raw(raw),
            name,
            true,
        )
    };
    let shared = inline(0, "shared");
    let first_local = inline(1, "firstLocal");
    let second_local = inline(2, "secondLocal");
    let body = |callable: &ResolvedCallableHeader| {
        FirBody::new(BodyOwnerId::from_raw(callable.declaration.raw()))
    };
    let mut module = InlineBodyStore::default();
    module.insert(shared, body(&shared));

    let source = SourceFileId::from_raw(0);
    let mut first = module.fork_for_source(source);
    let mut second = module.fork_for_source(source);
    first.insert(first_local, body(&first_local));
    second.insert(second_local, body(&second_local));

    assert!(first.get(shared.id).is_some());
    assert!(first.get(first_local.id).is_some());
    assert!(first.get(second_local.id).is_none());
    assert!(second.get(shared.id).is_some());
    assert!(second.get(second_local.id).is_some());
    assert!(second.get(first_local.id).is_none());
    assert!(module.get(first_local.id).is_none());
    assert_eq!((module.len(), first.len(), second.len()), (1, 2, 2));
}

/// The inherited defaults override planning publishes for each named classifier of `source`.
fn published_inherited_defaults(
    source: &str,
    stem: &str,
    classifiers: &[&str],
) -> Vec<Vec<ResolvedInheritedDefault>> {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(source).with_file_stem(stem)],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    classifiers
        .iter()
        .map(|name| {
            let classifier = (0..index.declaration_count())
                .map(|raw| DeclarationId::from_raw(raw as u32))
                .find(|declaration| index.declaration_name(*declaration) == Some(*name))
                .expect("named classifier");
            index
                .inherited_defaults(classifier)
                .expect("override planning must publish inherited defaults")
                .to_vec()
        })
        .collect()
}

#[test]
fn an_interface_reached_through_the_superclass_publishes_no_inherited_default() {
    let [child] = published_inherited_defaults(
        "package sample\ninterface AncestorContract { fun ancestor() = 1 }\ninterface DirectContract { fun direct() = 2 }\nopen class Parent : AncestorContract\nclass Child : Parent(), DirectContract\n",
        "SuperclassInterfacePaths",
        &["Child"],
    )
    .try_into()
    .expect("one classifier");
    let direct = crate::types::type_name("sample/DirectContract");
    let function = child.first().and_then(|default| default.function);
    assert!(matches!(
        function,
        Some(crate::fir::ResolvedFunctionOverrideTarget::Module(_))
    ));
    assert_eq!(
        child,
        [ResolvedInheritedDefault {
            name: InheritedMemberName::Function("direct".into()),
            function,
            accessor: None,
            annotation_origin: Some(InheritedDefaultAnnotationOrigin::Function(
                function.expect("function target")
            )),
            declaring_interface: direct,
            dispatch_interface: direct,
            parameters: Box::new([]),
            parameter_identities: Box::new([]),
            result: crate::types::Ty::Int,
            applied_parameters: Box::new([]),
            applied_result: crate::types::Ty::Int,
            type_parameters: Box::default(),
            suspend: false,
            vararg: false,
            body: InheritedDefaultBody::Module,
        }]
    );
}

#[test]
fn the_nearest_declaration_of_a_slot_wins_and_names_its_direct_superinterface() {
    let [implementation, left_defaults] = published_inherited_defaults(
        "package sample\ninterface Base { fun f() = 1\n fun g() = 2\n fun h(): Int = 3 }\ninterface Left : Base { override fun g() = 4\n override fun h(): Int }\ninterface Other\nabstract class Impl : Other, Left { override fun f() = 5 }\n",
        "NearestDeclaration",
        &["Impl", "Left"],
    )
    .try_into()
    .expect("two classifiers");
    let left = crate::types::type_name("sample/Left");
    let function = implementation.first().and_then(|default| default.function);
    assert!(matches!(
        function,
        Some(crate::fir::ResolvedFunctionOverrideTarget::Module(_))
    ));
    assert_eq!(
        implementation,
        [ResolvedInheritedDefault {
            name: InheritedMemberName::Function("g".into()),
            function,
            accessor: None,
            annotation_origin: Some(InheritedDefaultAnnotationOrigin::Function(
                function.expect("function target")
            )),
            declaring_interface: left,
            dispatch_interface: left,
            parameters: Box::new([]),
            parameter_identities: Box::new([]),
            result: crate::types::Ty::Int,
            applied_parameters: Box::new([]),
            applied_result: crate::types::Ty::Int,
            type_parameters: Box::default(),
            suspend: false,
            vararg: false,
            body: InheritedDefaultBody::Module,
        }]
    );
    assert_eq!(
        left_defaults
            .iter()
            .map(|default| (&default.name, default.declaring_interface))
            .collect::<Vec<_>>(),
        [(
            &InheritedMemberName::Function("f".into()),
            crate::types::type_name("sample/Base")
        )]
    );
}

/// The record keeps the declaration's own shape for the call it realizes and carries the shape the
/// classifier's applied supertype gives the member, which a specializing realization declares.
#[test]
fn a_specializing_supertype_publishes_the_applied_member_shape() {
    let [specialized] = published_inherited_defaults(
        "package sample\ninterface I<T> { fun f(value: T): T = value }\nclass C : I<String>\n",
        "SpecializedDefault",
        &["C"],
    )
    .try_into()
    .expect("one classifier");
    let [default] = specialized.try_into().expect("one inherited default");
    let declared = default.parameters.to_vec();
    let [parameter] = declared[..] else {
        panic!("the declared parameter stays the interface's `T`: {declared:?}");
    };
    assert!(
        parameter.is_ty_param(),
        "the declared parameter stays the interface's `T`: {declared:?}"
    );
    assert_eq!(default.result, declared[0]);
    let string = crate::types::Ty::obj("kotlin/String");
    assert_eq!(*default.applied_parameters, [string]);
    assert_eq!(default.applied_result, string);
    assert_eq!(
        (default.declaring_interface, default.dispatch_interface),
        (
            crate::types::type_name("sample/I"),
            crate::types::type_name("sample/I")
        )
    );
}

#[test]
fn inherited_property_accessors_publish_their_exact_checked_targets() {
    let [defaults] = published_inherited_defaults(
        "package sample\ninterface I { var answer: Int\n get() = 42\n set(value) {} }\nclass C : I\n",
        "InheritedPropertyTargets",
        &["C"],
    )
    .try_into()
    .expect("one classifier");
    let [getter, setter] = defaults.as_slice() else {
        panic!("a mutable inherited property publishes its getter and setter: {defaults:?}");
    };
    let (Some(ResolvedPropertyOverrideTarget::Module(getter)), None) =
        (getter.accessor, getter.function)
    else {
        panic!("the getter must retain its selected module property identity: {getter:?}");
    };
    let (Some(ResolvedPropertyOverrideTarget::Module(setter)), None) =
        (setter.accessor, setter.function)
    else {
        panic!("the setter must retain its selected module property identity: {setter:?}");
    };
    assert_eq!(getter, setter);
    assert_eq!(
        defaults
            .iter()
            .map(|default| &default.name)
            .collect::<Vec<_>>(),
        [
            &InheritedMemberName::PropertyGetter("answer".into()),
            &InheritedMemberName::PropertySetter("answer".into()),
        ]
    );
}

#[test]
fn inherited_generic_extension_properties_publish_applied_type_parameters() {
    let [defaults] = published_inherited_defaults(
        "package sample\ninterface Marker\ninterface I<E> {\n    val <T : E> T.id: T get() = this\n    var <T : E> T.slot: T\n        get() = this\n        set(value) {}\n}\nclass C : I<Marker>\n",
        "InheritedGenericPropertyTypeParameters",
        &["C"],
    )
    .try_into()
    .expect("one classifier");
    let [id_getter, slot_getter, slot_setter] = defaults.as_slice() else {
        panic!("expected getter/setter inherited defaults for generic properties: {defaults:?}");
    };
    assert_eq!(
        defaults
            .iter()
            .map(|default| &default.name)
            .collect::<Vec<_>>(),
        [
            &InheritedMemberName::PropertyGetter("id".into()),
            &InheritedMemberName::PropertyGetter("slot".into()),
            &InheritedMemberName::PropertySetter("slot".into()),
        ]
    );
    let marker = crate::types::Ty::obj("sample/Marker");
    for default in [id_getter, slot_getter, slot_setter] {
        let [param] = default.type_parameters.as_ref() else {
            panic!(
                "expected 1 type parameter on {:?}: {:?}",
                default.name, default.type_parameters
            );
        };
        assert_eq!(
            crate::types::type_parameter_source_name(&param.semantic_name),
            "T"
        );
        let [bound] = param.bounds.as_ref() else {
            panic!("expected 1 bound on {:?}: {:?}", default.name, param.bounds);
        };
        assert_eq!(bound.ty.get(), marker);
        assert!(bound.is_interface);
        assert_eq!(
            default.applied_parameters[0].ty_param_bound(),
            Some(marker),
            "expected substituted bound on applied receiver of {:?}",
            default.name
        );
    }
    assert_eq!(id_getter.applied_result.ty_param_bound(), Some(marker));
    assert_eq!(slot_getter.applied_result.ty_param_bound(), Some(marker));
    assert_eq!(
        slot_setter.applied_parameters[1].ty_param_bound(),
        Some(marker)
    );
}

#[test]
fn inherited_default_body_and_annotations_keep_separate_exact_declarations() {
    let [base, nearer, derived, private_only] = published_inherited_defaults(
        r#"package sample
interface A {
    fun f(): String = "A"
    var p: String
        get() = "A"
        set(value) {}
}
open class PrivateDecoy {
    private fun f(): String = "private"
    private var p: String = "private"
}
open class B : PrivateDecoy(), A
interface C : A {
    override fun f(): String = "C"
    override var p: String
        get() = "C"
        set(value) {}
}
class AOnly : A
class COnly : C
class D : B(), C
class PrivateOnly : PrivateDecoy(), C
"#,
        "InheritedAnnotationOrigin",
        &["AOnly", "COnly", "D", "PrivateOnly"],
    )
    .try_into()
    .expect("four classifiers");
    assert_eq!(derived.len(), 3, "function, getter and setter");
    for default in &derived {
        let ancestor = base
            .iter()
            .find(|candidate| candidate.name == default.name)
            .expect("exact ancestor slot");
        let body = nearer
            .iter()
            .find(|candidate| candidate.name == default.name)
            .expect("exact nearer body slot");
        assert_eq!(
            (default.function, default.accessor),
            (body.function, body.accessor)
        );
        assert_eq!(
            default.declaring_interface,
            crate::types::type_name("sample/C")
        );
        assert_eq!(default.annotation_origin, ancestor.annotation_origin);
        assert_ne!(default.annotation_origin, body.annotation_origin);
        assert!(matches!(
            default.annotation_origin,
            Some(InheritedDefaultAnnotationOrigin::Function(
                ResolvedFunctionOverrideTarget::Module(_)
            )) | Some(InheritedDefaultAnnotationOrigin::Getter(
                ResolvedPropertyOverrideTarget::Module(_)
            )) | Some(InheritedDefaultAnnotationOrigin::Setter(
                ResolvedPropertyOverrideTarget::Module(_)
            ))
        ));
    }
    assert_eq!(private_only.len(), 3);
    for default in &private_only {
        let body = nearer
            .iter()
            .find(|candidate| candidate.name == default.name)
            .expect("exact body slot");
        assert_eq!(
            default.annotation_origin, body.annotation_origin,
            "private superclass decoys do not supply inherited metadata"
        );
    }
}

#[test]
fn member_source_order_interleaves_functions_and_properties() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "class C {\n    fun before() = 1\n    var value = \"x\"\n    fun after() = value.length\n}\n",
        )
        .with_file_stem("Members")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let class = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .declaration_header(*declaration)
                .is_some_and(|header| {
                    header.kind == DeclarationKind::Classifier
                        && index.declaration_name(*declaration) == Some("C")
                })
        })
        .expect("class C");
    let order = |name: &str| {
        (0..index.declaration_count())
            .map(|raw| DeclarationId::from_raw(raw as u32))
            .find(|declaration| {
                index
                    .declaration_header(*declaration)
                    .is_some_and(|header| {
                        header.owner == Some(class)
                            && index.declaration_name(*declaration) == Some(name)
                    })
            })
            .and_then(|declaration| index.source_order(declaration))
            .unwrap_or_else(|| panic!("member {name}"))
    };

    assert!(order("before") < order("value"));
    assert!(order("value") < order("after"));
}

#[test]
fn generated_data_members_follow_every_declared_member() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[
            SourceInput::kotlin("data class D(val x: Int) {\n    fun declared(): Int = x\n}\n")
                .with_file_stem("DataOrder"),
        ],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let class = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| index.declaration_name(*declaration) == Some("D"))
        .expect("data class D");
    let mut declared_max = 0;
    let mut generated_min = u32::MAX;
    for raw in 0..index.declaration_count() {
        let declaration = DeclarationId::from_raw(raw as u32);
        let Some(header) = index.declaration_header(declaration) else {
            continue;
        };
        if header.owner != Some(class) {
            continue;
        }
        let order = index
            .source_order(declaration)
            .expect("member source order");
        if header.flags.has(DeclarationFlags::COMPILER_GENERATED) {
            generated_min = generated_min.min(order);
        } else {
            declared_max = declared_max.max(order);
        }
    }
    assert!(declared_max < generated_min);
}

#[test]
fn resolved_index_owns_semantic_classifier_graph_without_header_syntax() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "package sample\nopen class Parent<T>\nclass Child : Parent<String>()\nval answer: Int = 42\nfun make(): Child = Child()\nfun String.ext(value: Int): Int = value\n",
        )
        .with_file_stem("Hierarchy")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);

    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    for raw in 0..index.declaration_count() {
        let declaration = DeclarationId::from_raw(raw as u32);
        assert!(
            index.declaration_header(declaration).is_some(),
            "every stable declaration must retain its semantic header"
        );
    }
    let child = (0..index.declaration_count()).find_map(|raw| {
        let declaration = DeclarationId::from_raw(raw as u32);
        let classifier = index.classifier_header(declaration)?;
        (classifier.classifier.segment_ref() == "Child").then_some(classifier)
    });
    let child = child.expect("Child classifier header");
    let superclass = child.superclass.expect("selected superclass").get();
    assert_eq!(
        superclass.obj_internal().map(|name| name.segment_ref()),
        Some("Parent")
    );
    assert_eq!(superclass.type_args(), [crate::types::Ty::String]);

    let make = (0..index.declaration_count()).find_map(|raw| {
        let declaration = DeclarationId::from_raw(raw as u32);
        let header = index.declaration_header(declaration)?;
        (header.kind == DeclarationKind::Function)
            .then(|| index.callable_for_declaration(declaration))?
    });
    let make = make.expect("stable function realization");
    assert_eq!(index.callable_name(make.id), Some("make"));
    let extension = (0..index.declaration_count()).find_map(|raw| {
        let declaration = DeclarationId::from_raw(raw as u32);
        let callable = index.callable_for_declaration(declaration)?;
        (index.callable_name(callable.id) == Some("ext")).then_some(callable)
    });
    let extension = extension.expect("stable extension realization");
    assert_eq!(
        extension.shape.extension_receiver.map(ResolvedTy::get),
        Some(crate::types::Ty::String)
    );
    assert_eq!(
        index
            .signature(extension.declaration)
            .unwrap()
            .parameters
            .len(),
        1,
        "the extension receiver is a selected receiver, not a value argument"
    );
    assert_eq!(index.callable_parameter_name_count(extension.id), 1);
    assert_eq!(
        index.callable_parameter_name(extension.id, 0),
        Some("value")
    );
    assert!(!index
        .callable_parameter(extension.id, 0)
        .expect("resolved extension parameter facts")
        .flags()
        .is_vararg());
    let answer = (0..index.declaration_count()).find_map(|raw| {
        let declaration = DeclarationId::from_raw(raw as u32);
        (index.declaration_header(declaration)?.kind == DeclarationKind::Property)
            .then_some(declaration)
    });
    assert_eq!(
        answer.and_then(|declaration| index.declaration_name(declaration)),
        Some("answer")
    );
    let constructor = (0..index.declaration_count()).find_map(|raw| {
        let declaration = DeclarationId::from_raw(raw as u32);
        let header = index.declaration_header(declaration)?;
        (header.kind == DeclarationKind::Constructor)
            .then(|| index.callable_for_declaration(declaration))?
    });
    assert!(matches!(
        constructor.expect("stable constructor realization").name,
        ResolvedCallableName::Constructor
    ));
}

#[test]
fn property_override_edges_are_exact_pending_free_pass_one_facts() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "open class Base<T> { open var value: T? = null }\n\
             class Child : Base<String>() { override var value: String? = null }\n\
             open class Hidden<T> { private val secret: T? = null }\n\
             class Visible : Hidden<String>() { val secret: String? = null }\n\
             interface ResultAny { val result: Any get() = \"Fail\" }\n\
             interface ResultString : ResultAny {\n\
                 override val result: String get() = \"OK\"\n\
             }\n",
        )
        .with_file_stem("Overrides")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let classifier = |name: &str| {
        (0..index.declaration_count())
            .map(|raw| DeclarationId::from_raw(raw as u32))
            .find(|declaration| {
                index
                    .classifier_header(*declaration)
                    .is_some_and(|header| header.classifier.segment_ref() == name)
            })
            .unwrap_or_else(|| panic!("missing {name} classifier"))
    };

    let [edge] = index.property_overrides(classifier("Child")) else {
        panic!("Child must publish one exact property override")
    };
    assert!(matches!(
        edge.overridden,
        ResolvedPropertyOverrideTarget::Module(_)
    ));
    assert_eq!(edge.overridden_owner.segment_ref(), "Base");
    assert!(!edge.overridden_is_interface);
    assert!(edge.declared_type.get().mentions_ty_param());
    assert_eq!(
        edge.applied_type.get(),
        crate::types::Ty::nullable(crate::types::Ty::String)
    );
    assert_eq!(edge.implementation_type, edge.applied_type);
    assert_eq!(
        edge.overridden_setter_value,
        Some(crate::fir::ResolvedParameterIdentity::PropertySetterValue)
    );
    assert!(edge.implementation_mutable);
    assert!(
        index.property_overrides(classifier("Visible")).is_empty(),
        "same spelling without an override relation must not become a backend bridge candidate"
    );

    let [edge] = index.property_overrides(classifier("ResultString")) else {
        panic!("interface property override must publish its exact parent edge")
    };
    assert!(edge.overridden_is_interface);
    assert_eq!(
        edge.declared_type.get(),
        crate::types::Ty::obj("kotlin/Any")
    );
    assert_eq!(edge.implementation_type.get(), crate::types::Ty::String);
}

#[test]
fn anonymous_object_inferred_override_stays_deferred_until_its_checked_body() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "import kotlin.coroutines.*\n\
             fun make(): Continuation<Any?> = object : Continuation<Any?> {\n\
                 override val context = EmptyCoroutineContext\n\
                 override fun resumeWith(result: Result<Any?>) {}\n\
             }\n",
        )
        .with_file_stem("AnonymousContext")],
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath)
                .expect("JVM provider initialization"),
        )),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let anonymous = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .declaration_header(*declaration)
                .is_some_and(|header| {
                    header
                        .flags
                        .has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT)
                })
        })
        .expect("anonymous classifier declaration");
    let context = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .declaration_header(*declaration)
                .is_some_and(|header| {
                    header.owner == Some(anonymous)
                        && header.kind == crate::fir::DeclarationKind::Property
                        && index.declaration_name(*declaration) == Some("context")
                })
        })
        .expect("anonymous context declaration");
    assert!(index.signature(context).is_none());
    assert!(!index.has_property_override_plan(anonymous));
    assert!(!index.has_function_override_plan(anonymous));
}

#[test]
fn superclass_function_override_edge_precedes_backend_erasure() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "open class Base<T> { open fun choose(value: T): T = value }\n\
             class Child : Base<String>() {\n\
                 override fun choose(value: String): String = value\n\
             }\n",
        )
        .with_file_stem("FunctionOverrides")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let child = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .classifier_header(*declaration)
                .is_some_and(|header| header.classifier.segment_ref() == "Child")
        })
        .expect("Child classifier");
    let [edge] = index.function_overrides(child) else {
        panic!("Child.choose must publish one exact superclass edge")
    };

    assert!(matches!(
        edge.overridden,
        ResolvedFunctionOverrideTarget::Module(_)
    ));
    assert_eq!(edge.overridden_owner.segment_ref(), "Base");
    assert!(!edge.overridden_is_interface);
    assert!(matches!(
        edge.declared_parameters.as_ref(),
        [parameter]
            if matches!(
                parameter.get().kind(),
                crate::types::TyKind::TyParam(_, bound)
                    if bound == crate::types::Ty::nullable(crate::types::Ty::obj("kotlin/Any"))
            )
    ));
    assert_eq!(
        edge.applied_parameters
            .iter()
            .map(|ty| ty.get())
            .collect::<Vec<_>>(),
        [crate::types::Ty::String]
    );
    assert_eq!(
        edge.implementation_parameters, edge.applied_parameters,
        "backend lowering receives the selected edge; it does not match the overload again"
    );
    assert_eq!(edge.applied_result.get(), crate::types::Ty::String);
    assert_eq!(edge.implementation_result, edge.applied_result);
}

#[test]
fn interface_function_override_edge_precedes_backend_erasure() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "interface Matcher<T> { fun matches(value: T): T }\n\
             class StringMatcher : Matcher<String> {\n\
                 override fun matches(value: String): String = value\n\
             }\n",
        )
        .with_file_stem("InterfaceOverrides")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let implementation = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .classifier_header(*declaration)
                .is_some_and(|header| header.classifier.segment_ref() == "StringMatcher")
        })
        .expect("StringMatcher classifier");
    let [edge] = index.function_overrides(implementation) else {
        panic!("StringMatcher.matches must publish one exact interface edge")
    };

    assert!(matches!(
        edge.overridden,
        ResolvedFunctionOverrideTarget::Module(_)
    ));
    assert_eq!(edge.overridden_owner.segment_ref(), "Matcher");
    assert!(edge.overridden_is_interface);
    assert!(edge.declared_parameters[0].get().mentions_ty_param());
    assert_eq!(edge.applied_parameters[0].get(), crate::types::Ty::String);
    assert_eq!(edge.implementation_parameters, edge.applied_parameters);
    assert_eq!(edge.declared_result, edge.declared_parameters[0]);
    assert_eq!(edge.applied_result, edge.applied_parameters[0]);
    assert_eq!(edge.implementation_result, edge.applied_result);
}

#[test]
fn enum_entry_override_edge_is_owned_by_the_stable_entry() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "interface Action<T> { fun apply(value: T): String }\n\
             enum class EntryEnum : Action<String> {\n\
                 ONLY { override fun apply(value: String): String = value }\n\
             }\n",
        )
        .with_file_stem("EnumEntryOverrides")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let entry = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .declaration_header(*declaration)
                .is_some_and(|header| header.kind == DeclarationKind::EnumEntry)
                && index.declaration_name(*declaration) == Some("ONLY")
        })
        .expect("ONLY entry");
    let [edge] = index.function_overrides(entry) else {
        let declarations = (0..index.declaration_count())
            .map(|raw| DeclarationId::from_raw(raw as u32))
            .filter_map(|declaration| {
                index.declaration_header(declaration).map(|header| {
                    (
                        declaration,
                        header.kind,
                        header.owner,
                        header.flags,
                        index.declaration_name(declaration),
                    )
                })
            })
            .collect::<Vec<_>>();
        panic!(
            "the enum-entry override must publish its exact interface edge; declarations={declarations:?} parent_hierarchy={:?}",
            index
                .declaration_header(entry)
                .and_then(|header| header.owner)
                .and_then(|parent| index.classifier_hierarchy(parent))
        )
    };
    assert_eq!(edge.name.as_ref(), "apply");
    assert!(edge.overridden_is_interface);
    assert_eq!(edge.overridden_owner.segment_ref(), "Action");
    assert!(edge.declared_parameters[0].get().mentions_ty_param());
    assert_eq!(edge.applied_parameters[0].get(), crate::types::Ty::String);
    assert_eq!(
        edge.implementation_parameters[0].get(),
        crate::types::Ty::String
    );
    assert!(edge.implementation_owner.matches("EntryEnum$ONLY"));
}

#[test]
fn inherited_interface_implementation_is_published_before_backend_lowering() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "interface Matcher<T> { fun matches(value: T): T }\n\
             open class StringBase { fun matches(value: String): String = value }\n\
             class StringMatcher : StringBase(), Matcher<String>\n",
        )
        .with_file_stem("InheritedInterfaceOverrides")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let implementation = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .classifier_header(*declaration)
                .is_some_and(|header| header.classifier.segment_ref() == "StringMatcher")
        })
        .expect("StringMatcher classifier");
    let [edge] = index.function_overrides(implementation) else {
        panic!("StringMatcher must publish its inherited Matcher satisfaction")
    };

    assert!(matches!(
        edge.implementation,
        ResolvedFunctionOverrideTarget::Module(_)
    ));
    assert_eq!(edge.implementation_owner.segment_ref(), "StringBase");
    assert_eq!(edge.overridden_owner.segment_ref(), "Matcher");
    assert!(edge.overridden_is_interface);
    assert_eq!(edge.name.as_ref(), "matches");
    assert_eq!(edge.applied_parameters[0].get(), crate::types::Ty::String);
    assert_eq!(edge.implementation_parameters, edge.applied_parameters);
}

#[test]
fn inherited_interface_property_is_published_before_backend_lowering() {
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "interface Valued<T> { val value: T }\n\
             open class StringBase { val value: String = \"OK\" }\n\
             class StringValue : StringBase(), Valued<String>\n",
        )
        .with_file_stem("InheritedInterfaceProperties")],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let implementation = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .classifier_header(*declaration)
                .is_some_and(|header| header.classifier.segment_ref() == "StringValue")
        })
        .expect("StringValue classifier");
    let [edge] = index.property_overrides(implementation) else {
        panic!("StringValue must publish its inherited Valued satisfaction")
    };

    assert!(matches!(
        edge.implementation,
        ResolvedPropertyOverrideTarget::Module(_)
    ));
    assert_eq!(edge.implementation_owner.segment_ref(), "StringBase");
    assert_eq!(edge.overridden_owner.segment_ref(), "Valued");
    assert!(edge.overridden_is_interface);
    assert_eq!(edge.name.as_ref(), "value");
    assert_eq!(edge.applied_type.get(), crate::types::Ty::String);
    assert_eq!(edge.implementation_type, edge.applied_type);
}

#[test]
fn mapped_interface_override_publishes_external_declaration_identity() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "abstract class Ints : MutableList<Int> {\n\
                 override fun removeAt(index: Int): Int = index\n\
             }\n",
        )
        .with_file_stem("MappedInterfaceOverride")],
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let implementation = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .classifier_header(*declaration)
                .is_some_and(|header| header.classifier.segment_ref() == "Ints")
        })
        .expect("Ints classifier");
    let edge = index
        .function_overrides(implementation)
        .iter()
        .find(|edge| edge.name.as_ref() == "removeAt")
        .expect("removeAt interface edge");
    let ResolvedFunctionOverrideTarget::External(target) = edge.overridden else {
        panic!("MutableList.removeAt must retain its external declaration identity")
    };
    let realization = classpath
        .external_callable(target)
        .expect("external override target realization");
    assert_eq!(realization.callable.name, "removeAt");
    assert_eq!(realization.callable.physical_name(), "remove");
    assert_eq!(
        realization.callable.reflection_name.as_deref(),
        Some("removeAt")
    );
    assert!(realization.callable.owner.matches("java/util/List"));
}

/// A dependency property publishes its own Kotlin name, so nothing reads one off an accessor.
///
/// An accessor's name is a physical call target and cannot stand in for the property's. A JVM
/// realization may RENAME it — the test above pins `MutableList.removeAt` arriving as
/// `java/util/List.remove` — and where the signature mentions a value class, kotlinc MANGLES it
/// with a hash of the erasure, so `UIntRange.start` is realized as `getStart-pVg5ArA`.
///
/// Recovering the Kotlin name from either is unsound, not merely lossy: nothing in a spelling says
/// the declaration came from Kotlin metadata, so a `-` may belong to a Java accessor rather than to
/// kotlinc. And it is unnecessary — metadata carries the source name and the provider decoded it.
#[test]
fn a_dependency_property_publishes_its_kotlin_name() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let mut diagnostics = DiagSink::new();
    let _ = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "fun f(r: UIntRange): UInt = r.start\n\
             fun e(r: UIntRange): UInt = r.endInclusive\n\
             fun h(s: String): IntRange = s.indices\n",
        )
        .with_file_stem("DependencyPropertyName")],
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);

    // The contract stated as exact pairs: what each property is CALLED, and the accessor spelling
    // it is realized through. Stated rather than tested by predicate — a rule like "the name holds
    // no dash" passes on the wrong base name, and a derivation like `property_getter_name(name)`
    // would only re-assert the guess this removes. `indices` earns its place by having no dash at
    // all, so a fix reaching only the mangled case would not cover it.
    let mut published: Vec<(String, String)> = Vec::new();
    for raw in 0.. {
        let Some(property) =
            classpath.external_property(crate::fir::ExternalPropertyId::from_raw(raw))
        else {
            break;
        };
        let Some(getter) = classpath.external_callable(property.getter) else {
            continue;
        };
        if matches!(property.name.as_str(), "start" | "endInclusive" | "indices") {
            published.push((
                property.name.clone(),
                getter.callable.physical_name().to_string(),
            ));
        }
    }
    published.sort();
    published.dedup();
    let published: Vec<(&str, &str)> = published
        .iter()
        .map(|(property, accessor)| (property.as_str(), accessor.as_str()))
        .collect();
    assert_eq!(
        published,
        vec![
            // The same Kotlin name against several distinct physical accessors — which is the whole
            // point. `indices` is realized five ways: once unmangled for `CharSequence`, and once
            // per unsigned array width, each with its own hash of the erasure. No rule over
            // spellings maps these back, and none has to: each property publishes its own name.
            ("endInclusive", "getEndInclusive"),
            ("endInclusive", "getEndInclusive-pVg5ArA"),
            ("indices", "getIndices"),
            ("indices", "getIndices--ajY-9A"),
            ("indices", "getIndices-GBYM_sE"),
            ("indices", "getIndices-QwZRm1k"),
            ("indices", "getIndices-rL5Bavg"),
            ("start", "getStart"),
            ("start", "getStart-pVg5ArA"),
        ],
        "the property/accessor contract changed"
    );
}

/// A dependency EXTENSION or top-level function publishes its own Kotlin name too.
///
/// The property test above closes the accessor half; this is the other. A facade static's name in
/// the class file is an emit handle, and it moves away from the source name whenever the signature
/// mentions a value class: kotlinc appends a hash of the erasure, so `UInt.downTo` is compiled as
/// `downTo-J1ME1BU` and each unsigned width gets a hash of its own. `@JvmName` moves it for its own
/// reasons. A classifier member already publishes both spellings; a facade static is the same kind
/// of declaration reached another way, and had been publishing only the physical one.
///
/// Stated as exact pairs rather than by predicate, for the reason the property test gives: a rule
/// like "the name holds no dash" passes on the wrong base name.
#[test]
fn a_dependency_extension_publishes_its_kotlin_name() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let mut diagnostics = DiagSink::new();
    let _ = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "fun d(a: UInt, b: UInt): UIntProgression = a downTo b\n\
             fun u(a: UInt, b: UInt): UIntRange = a until b\n\
             fun l(a: ULong, b: ULong): ULongProgression = a downTo b\n\
             fun s(x: List<Int>): Int = x.sum()\n",
        )
        .with_file_stem("DependencyExtensionName")],
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);

    let mut published: Vec<(String, String)> = Vec::new();
    for raw in 0.. {
        let Some(realization) =
            classpath.external_callable(crate::fir::ExternalCallableId::from_raw(raw))
        else {
            break;
        };
        let kotlin = realization.callable.name.clone();
        if matches!(kotlin.as_str(), "downTo" | "until") {
            published.push((kotlin, realization.callable.physical_name().to_string()));
        }
    }
    published.sort();
    published.dedup();
    let published: Vec<(&str, &str)> = published
        .iter()
        .map(|(kotlin, physical)| (kotlin.as_str(), physical.as_str()))
        .collect();
    assert_eq!(
        published,
        vec![
            // One Kotlin name against every physical spelling it is realized under. The signed
            // `RangesKt.downTo`/`until` are the case with no hash at all, so a fix reaching only
            // mangled names would not cover them — and they arrive in the same answer as their four
            // unsigned siblings, which is what makes the point: `UByte`, `UInt`, `ULong` and
            // `UShort` each get their own hash of their own erasure, and no rule over spellings
            // maps any of these back to `downTo`.
            ("downTo", "downTo"),
            ("downTo", "downTo-5PvTz6A"),
            ("downTo", "downTo-J1ME1BU"),
            ("downTo", "downTo-Kr8caGY"),
            ("downTo", "downTo-eb3DHEI"),
            ("until", "until"),
            ("until", "until-5PvTz6A"),
            ("until", "until-J1ME1BU"),
            ("until", "until-Kr8caGY"),
            ("until", "until-eb3DHEI"),
        ],
        "the extension name contract changed"
    );
}

#[test]
fn language_function_classifier_retains_external_invoke_override_edge() {
    let provider = crate::klib_libraries::KlibLibraries::from_packages(Vec::new())
        .expect("the language-owned function classifiers need no serialized KLIB");
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[
            // The language-owned `Function1` names `kotlin.Function` as its supertype, which a
            // real classpath's builtins declare and an empty provider does not.
            SourceInput::kotlin("package kotlin\n\ninterface Function<out R>\n")
                .with_file_stem("FunctionRoot"),
            SourceInput::kotlin(
                "class Target : (Int) -> String {\n\
                     override fun invoke(value: Int): String = \"OK\"\n\
                 }\n",
            )
            .with_file_stem("LanguageFunctionInvokeOverride"),
        ],
        crate::frontend::PlatformProvider::jvm(Box::new(provider)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let implementation = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .classifier_header(*declaration)
                .is_some_and(|header| header.classifier.segment_ref() == "Target")
        })
        .expect("Target classifier");
    let edge = index
        .function_overrides(implementation)
        .iter()
        .find(|edge| edge.name.as_ref() == "invoke")
        .expect("Target.invoke must retain the language interface edge");
    assert!(matches!(
        edge.overridden,
        ResolvedFunctionOverrideTarget::External(_)
    ));
    assert!(edge.overridden_is_interface);
    assert_eq!(
        edge.overridden_semantic_role,
        Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
    );
    assert_eq!(
        edge.overridden_owner,
        crate::types::type_name("kotlin/Function1")
    );
    assert_eq!(
        edge.applied_parameters
            .iter()
            .map(|ty| ty.get())
            .collect::<Vec<_>>(),
        [crate::types::Ty::Int]
    );
}

#[test]
fn value_class_override_publishes_the_generic_interface_edge() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "@JvmInline\n\
             value class InlinedComparable<T : Int>(val value: T) :\n\
                 Comparable<InlinedComparable<T>> {\n\
                 override fun compareTo(other: InlinedComparable<T>): Int = 0\n\
             }\n",
        )
        .with_file_stem("ValueClassComparableOverride")],
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let implementation = (0..index.declaration_count())
        .map(|raw| DeclarationId::from_raw(raw as u32))
        .find(|declaration| {
            index
                .classifier_header(*declaration)
                .is_some_and(|header| header.classifier.segment_ref() == "InlinedComparable")
        })
        .expect("InlinedComparable classifier");
    let edge = index
        .function_overrides(implementation)
        .iter()
        .find(|edge| edge.name.as_ref() == "compareTo")
        .expect("compareTo interface edge");
    assert!(matches!(
        edge.overridden,
        ResolvedFunctionOverrideTarget::External(_)
    ));
    assert!(edge.overridden_is_interface);
    assert_eq!(edge.overridden_owner.segment_ref(), "Comparable");
}

/// Checked local signatures are published per body group, and each group asked the WHOLE
/// declaration inventory which of its entries are local classes — linear in the module, once per
/// body: quadratic. The index lists local-class declarations itself, in declaration-id order.
#[test]
fn local_class_declarations_are_listed_by_the_index() {
    let anchor = |source, lo, kind| DeclarationAnchor {
        source,
        range: Span::new(lo, lo + 1),
        owner: None,
        kind,
        sibling: 0,
    };
    let source = SourceFileId::from_raw(0);
    let mut declarations = DeclarationIds::default();
    let function = declarations.intern(anchor(source, 0, DeclarationKind::Function));
    let first_local = declarations.intern(DeclarationAnchor {
        source,
        range: Span::new(1, 2),
        owner: Some(function),
        kind: DeclarationKind::Classifier,
        sibling: 0,
    });
    let second_local = declarations.intern(DeclarationAnchor {
        source,
        range: Span::new(3, 4),
        owner: Some(function),
        kind: DeclarationKind::Classifier,
        sibling: 1,
    });
    let header = |kind, owner, local| ResolvedDeclarationHeader {
        kind,
        owner,
        name: None,
        visibility: Visibility::Public,
        flags: DeclarationFlags::default().with(DeclarationFlags::LOCAL_CLASS, local),
        initialization_order: None,
    };
    let mut index = ResolvedModuleIndex::default();
    index.publish_declarations(declarations);
    assert_eq!(index.local_class_declarations(), &[]);
    // Out of id order: the list is by identity, not by publication.
    index.publish_declaration_header(
        second_local,
        header(DeclarationKind::Classifier, Some(function), true),
        Some("Second"),
    );
    index.publish_declaration_header(
        function,
        header(DeclarationKind::Function, None, false),
        Some("f"),
    );
    index.publish_declaration_header(
        first_local,
        header(DeclarationKind::Classifier, Some(function), true),
        Some("First"),
    );
    assert_eq!(
        index.local_class_declarations(),
        &[first_local, second_local]
    );
}

/// Layout facts follow the library class that realizes the common declaration's superclass.
#[test]
fn an_actualized_superclass_publishes_the_dependency_dispatch_shape() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let common = crate::source::SourceFragment::new(0, []);
    let platform = crate::source::SourceFragment::new(1, [0]);
    let sources = [
        SourceInput::kotlin(
            r#"// LANGUAGE: +MultiPlatformProjects
package slots

import kotlin.coroutines.CoroutineContext

expect abstract class Carrier(key: CoroutineContext.Key<*>)
class Element(key: CoroutineContext.Key<*>) : Carrier(key)
"#,
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin(
            r#"package slots

actual typealias Carrier = kotlin.coroutines.AbstractCoroutineContextElement
"#,
        )
        .with_file_stem("Platform")
        .with_fragment(platform),
    ];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &sources,
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath)
                .expect("JVM provider initialization"),
        )),
        &Session::from(crate::features::LangFeatures::from_source(sources[0].text)),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let observed = index
        .dependency_superclasses()
        .iter()
        .map(|superclass| superclass.classifier)
        .collect::<Vec<_>>();
    assert_eq!(
        observed,
        [crate::types::type_name(
            "kotlin/coroutines/AbstractCoroutineContextElement"
        )],
    );
}

/// A dependency class a module class extends is published with its dispatch shape, selected while
/// its provider is live: its own dispatched members and their override edges, by provider
/// identity, so a target numbering slots never reopens the provider.
#[test]
fn dependency_superclass_publishes_its_dispatch_shape() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin(
            "import kotlin.coroutines.AbstractCoroutineContextElement\n\
             import kotlin.coroutines.CoroutineContext\n\
             class Name(val name: String) : AbstractCoroutineContextElement(Name) {\n\
                 companion object Key : CoroutineContext.Key<Name>\n\
             }\n",
        )
        .with_file_stem("DependencySuperclass")],
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let superclasses = index.dependency_superclasses();
    assert_eq!(superclasses.len(), 1, "{superclasses:?}");
    let superclass = &superclasses[0];
    assert_eq!(
        superclass.classifier,
        crate::types::type_name("kotlin/coroutines/AbstractCoroutineContextElement")
    );
    assert_eq!(superclass.superclass, None);
    let name_of = |identity| {
        classpath
            .external_callable(identity)
            .expect("a dependency member's realization")
            .callable
            .name
            .clone()
    };
    let members = superclass
        .members
        .iter()
        .map(|member| match member {
            crate::fir::ResolvedDependencyMember::Function { callable, .. } => {
                (name_of(*callable), None)
            }
            crate::fir::ResolvedDependencyMember::Property { getter, setter, .. } => {
                (name_of(*getter), Some(*setter))
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(members, vec![("getKey".to_string(), Some(false))]);
    assert!(superclass.function_overrides.is_empty());
    let edges = superclass
        .property_overrides
        .iter()
        .map(|edge| {
            (
                edge.implementation_owner,
                edge.name.to_string(),
                edge.overridden_owner,
                edge.overridden_is_interface,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        edges,
        vec![(
            superclass.classifier,
            "key".to_string(),
            crate::types::type_name("kotlin/coroutines/CoroutineContext").nested_child("Element"),
            true,
        )]
    );
}
