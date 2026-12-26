//! The declarations a target still has when no stdlib artifact is on its classpath.
//!
//! `Any`, `String`, `Enum`, `Function`, `KProperty` and the handful of callables beside them are
//! defined by the LANGUAGE: source that mentions them is valid with an empty classpath, so one
//! symbol source has to answer for them. This module is that source's contents, kept apart from
//! the library model it publishes into.

use super::*;

/// How a core member function may be written at a call site besides `receiver.name(…)`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Notation {
    Plain,
    Infix,
    Operator,
}

/// Publish the compiler-owned realization attached to each exact core declaration. These names
/// define declarations in this provider; consumers receive the selected callable identity and its
/// typed intrinsic and never classify a later source or JVM spelling.
pub(crate) fn add_core_builtin_declarations(classifier: &mut LibraryType, owner: TypeName) {
    fn member_function(
        classifier: &mut LibraryType,
        owner: TypeName,
        receiver: Ty,
        name: &str,
        params: &[Ty],
        result: Ty,
        semantics: (CompilerIntrinsic, Notation),
    ) {
        let (intrinsic, notation) = semantics;
        let infix = notation == Notation::Infix;
        let operator = notation == Notation::Operator;
        let params = params.to_vec();
        let mut callable =
            LibraryCallable::declared(owner, name, params.clone(), result, result, "");
        callable.compiler_intrinsic = Some(intrinsic);
        let mut declaration = FunctionInfo::plain(FnKind::Member, Some(receiver), callable);
        declaration.call_sig = CallSig::metadata_plain(params.len());
        declaration.flags.infix = infix;
        declaration.flags.operator = operator;

        // A class cannot declare two members with one name and one parameter list, so a decoded
        // declaration with this name and these parameters is the core declaration itself. A core
        // member mentions no type parameter but its owner's, which each provider spells its own
        // way (`Array<T>.set(Int, T)`), so a type parameter matches the provider's type parameter.
        let same_parameter = |declared: &Ty, core: &Ty| {
            declared == core || declared.is_ty_param() && core.is_ty_param()
        };
        if let Some(callables) = classifier.declared_callables.get_mut(name) {
            let (mut functions, properties) = std::mem::take(callables).into_parts();
            if let Some(existing) = functions.overloads.iter_mut().find(|candidate| {
                let declared = candidate.semantic_params();
                candidate.kind == FnKind::Member
                    && declared.len() == params.len()
                    && declared
                        .iter()
                        .zip(&params)
                        .all(|(declared, core)| same_parameter(declared, core))
            }) {
                existing.callable.compiler_intrinsic = Some(intrinsic);
                existing.flags.infix |= infix;
                existing.flags.operator |= operator;
            } else {
                functions.overloads.push(declaration);
            }
            *callables = Callables::from_parts(functions, properties);
        } else {
            classifier.insert_declared_callables(
                name.to_string(),
                Callables::Functions(FunctionSet {
                    overloads: vec![declaration],
                }),
            );
        }
    }

    fn member_property(
        classifier: &mut LibraryType,
        owner: TypeName,
        name: &str,
        ty: Ty,
        intrinsic: CompilerIntrinsic,
        annotations: &[TypeName],
    ) {
        let role = super::builtin_declaration::semantic_call_role(
            super::builtin_declaration::BuiltinMemberDeclaration {
                owner,
                name,
                params: &[],
                ret: ty,
                is_property: true,
                is_operator: false,
                is_infix: false,
                annotations,
            },
        );
        if let Some(callables) = classifier.declared_callables.get_mut(name) {
            let (functions, mut properties) = std::mem::take(callables).into_parts();
            if !properties.overloads.is_empty() {
                for property in &mut properties.overloads {
                    property.getter.compiler_intrinsic = Some(intrinsic);
                    property.getter.semantic_role = role;
                }
                *callables = Callables::from_parts(functions, properties);
                return;
            }
            *callables = Callables::from_parts(functions, properties);
        }
        let mut getter = LibraryCallable::declared(owner, name, Vec::new(), ty, ty, "");
        getter.declaration_owner = Some(crate::types::SemanticCallableOwner::Classifier(owner));
        getter.compiler_intrinsic = Some(intrinsic);
        getter.semantic_role = role;
        getter.annotations = annotations.to_vec();
        let property = PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: name.to_string(),
            kind: PropKind::Member,
            receiver: Some(Ty::obj_name(owner)),
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            ty,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: Visibility::Private,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: false,
            visibility: Visibility::Public,
            owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: PropertyProducer::KotlinAccessor,
            read_stability: PropertyReadStability::Unstable,
        };
        if let Some(callables) = classifier.declared_callables.get_mut(name) {
            let (functions, mut properties) = std::mem::take(callables).into_parts();
            properties.overloads.push(property.clone());
            *callables = Callables::from_parts(functions, properties);
        } else {
            classifier.insert_declared_callables(
                name.to_string(),
                Callables::Properties(PropertySet {
                    overloads: vec![property],
                }),
            );
        }
    }

    for (expected_owner, name, ty, intrinsic) in [
        (
            crate::types::type_name("kotlin/String"),
            "length",
            Ty::Int,
            CompilerIntrinsic::StringLength,
        ),
        (
            crate::types::wk::kotlin_enum(),
            "name",
            Ty::String,
            CompilerIntrinsic::EnumName,
        ),
    ] {
        if owner == expected_owner {
            // These declarations carry the intrinsic property annotation in both release
            // builtins. The standalone provider also publishes it when no metadata is loaded.
            let annotations = [crate::types::wk::intrinsic_const_evaluation()];
            member_property(classifier, owner, name, ty, intrinsic, &annotations);
        }
    }
    // An unsigned array is a value class over its carrier. The `size` its library declares is the
    // class's own member (`UIntArray.getSize-impl` on the JVM), never the carrier's length
    // operation, so it is kept as declared. Only a classifier no library declares gets the core one.
    let array_size = owner.matches("kotlin/Array")
        || crate::types::prim_array_element(owner).is_some_and(|element| {
            !element.is_unsigned() || !classifier.declared_callables.contains_key("size")
        });
    if array_size {
        member_property(
            classifier,
            owner,
            "size",
            Ty::Int,
            CompilerIntrinsic::ArraySize,
            &[],
        );
        // `operator fun get(index: Int): E` and `operator fun set(index: Int, value: E)`, where `E`
        // is `Array<T>`'s formal or the primitive array's element.
        let (receiver, element) = match crate::types::prim_array_element(owner) {
            Some(element) => (Ty::obj_name(owner), element),
            None => {
                let element =
                    Ty::ty_param("T", Ty::nullable(Ty::obj_name(crate::types::wk::any())));
                (Ty::obj_args_name(owner, &[element]), element)
            }
        };
        member_function(
            classifier,
            owner,
            receiver,
            "get",
            &[Ty::Int],
            element,
            (CompilerIntrinsic::ArrayGet, Notation::Operator),
        );
        // `operator fun set(index: Int, value: E)`.
        member_function(
            classifier,
            owner,
            receiver,
            "set",
            &[Ty::Int, element],
            Ty::Unit,
            (CompilerIntrinsic::ArraySet, Notation::Operator),
        );
    }
    if owner == crate::types::wk::string() {
        member_function(
            classifier,
            owner,
            Ty::String,
            "get",
            &[Ty::Int],
            Ty::Char,
            (CompilerIntrinsic::StringGet, Notation::Operator),
        );
    }
    let bit_receiver = if owner.matches("kotlin/Int") {
        Some(Ty::Int)
    } else if owner.matches("kotlin/Long") {
        Some(Ty::Long)
    } else if owner.matches("kotlin/Boolean") {
        Some(Ty::Boolean)
    } else {
        None
    };
    if let Some(receiver) = bit_receiver {
        for (name, intrinsic) in [
            ("and", CompilerIntrinsic::PrimitiveBitAnd),
            ("or", CompilerIntrinsic::PrimitiveBitOr),
            ("xor", CompilerIntrinsic::PrimitiveBitXor),
        ] {
            member_function(
                classifier,
                owner,
                receiver,
                name,
                &[receiver],
                receiver,
                (intrinsic, Notation::Infix),
            );
        }
        member_function(
            classifier,
            owner,
            receiver,
            "inv",
            &[],
            receiver,
            (CompilerIntrinsic::PrimitiveBitNot, Notation::Plain),
        );
        if matches!(receiver, Ty::Int | Ty::Long) {
            for (name, intrinsic) in [
                ("shl", CompilerIntrinsic::PrimitiveShiftLeft),
                ("shr", CompilerIntrinsic::PrimitiveShiftRight),
                ("ushr", CompilerIntrinsic::PrimitiveUnsignedShiftRight),
            ] {
                member_function(
                    classifier,
                    owner,
                    receiver,
                    name,
                    &[Ty::Int],
                    receiver,
                    (intrinsic, Notation::Infix),
                );
            }
        }
    }
}

impl EmptySymbolSource {
    /// The core declarations of `(namespace, name)` before this provider identifies them. A
    /// provider that federates them into its own declarations assigns its own identities.
    pub(crate) fn declarations(
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<ResolvedSymbols> {
        let crate::symbol_source::SymbolNamespace::Package(package) = namespace else {
            return std::sync::Arc::new(ResolvedSymbols::default());
        };
        if let Some(function) = super::function_classifiers::classifier_name_in(package, name)
            .and_then(super::function_classifiers::classifier)
        {
            let internal = function.identity();
            return std::sync::Arc::new(ResolvedSymbols {
                classifier_name: Some(internal),
                classifier_declaration: Some(ClassifierDeclaration::Ordinary(internal)),
                classifier: Some(super::function_classifiers::synthetic(function)),
                ..ResolvedSymbols::default()
            });
        }
        if package.matches("kotlin/text") {
            return std::sync::Arc::new(ResolvedSymbols {
                callables: Self::builtin_text_callables(name),
                ..ResolvedSymbols::default()
            });
        }
        if package.matches("kotlin/io") {
            return std::sync::Arc::new(ResolvedSymbols {
                callables: Self::builtin_console_callables(name),
                ..ResolvedSymbols::default()
            });
        }
        if package.matches("kotlin/coroutines/intrinsics") {
            return std::sync::Arc::new(ResolvedSymbols {
                callables: Self::builtin_coroutine_intrinsic_callables(name),
                ..ResolvedSymbols::default()
            });
        }
        if package.matches("kotlin/reflect") {
            // Reference base classifiers are language declarations. KProperty participates in the
            // delegated-property convention; KFunction is the common supertype of compiler-minted
            // KFunctionN declarations. Only their identity and result parameter are synthesized;
            // an artifact may enrich the records with ordinary members.
            let Some(internal) = matches!(name, "KProperty" | "KFunction")
                .then(|| crate::types::type_name(&format!("kotlin/reflect/{name}")))
            else {
                return std::sync::Arc::new(ResolvedSymbols::default());
            };
            let mut classifier = LibraryType::declaration_header();
            classifier.declaration_name = Some(crate::types::ClassifierDeclarationName::TopLevel {
                package,
                name: name.into(),
            });
            classifier.kind = TypeKind::Interface;
            classifier.type_parameters =
                TypeParameters::invariant(vec!["R".to_string()], vec![Vec::new()]);
            classifier.own_type_parameter_count = classifier.type_params().len();
            return std::sync::Arc::new(ResolvedSymbols {
                classifier_name: Some(internal),
                classifier_declaration: Some(ClassifierDeclaration::Ordinary(internal)),
                classifier: Some(std::sync::Arc::new(classifier)),
                ..ResolvedSymbols::default()
            });
        }
        if !package.matches("kotlin") {
            return std::sync::Arc::new(ResolvedSymbols::default());
        }
        let callables = Self::builtin_kotlin_callables(name);
        // The provider publishes the identity of each classifier it declares. Asking whether the
        // name was already interned would make a declaration's existence depend on what else this
        // process had seen: `IntArray.size` resolved only after another compilation named it.
        if !Self::declares_classifier(name) {
            return std::sync::Arc::new(ResolvedSymbols {
                callables,
                ..ResolvedSymbols::default()
            });
        }
        let internal = crate::types::type_name_child(package, name);
        let mut classifier = Self::builtin_classifier(name, internal);
        classifier.declaration_name = Some(crate::types::ClassifierDeclarationName::TopLevel {
            package,
            name: name.into(),
        });
        std::sync::Arc::new(ResolvedSymbols {
            builtin_classifier: false,
            classifier_name: Some(internal),
            classifier_declaration: Some(ClassifierDeclaration::Ordinary(internal)),
            classifier: Some(std::sync::Arc::new(classifier)),
            callables,
            companion_extensions: crate::libraries::Callables::None,
            importable_declaration: false,
        })
    }

    /// Whether the core provider declares a classifier `kotlin.<name>`: the scalar and string
    /// types, the specialized arrays, and the language declarations below. This inventory is the
    /// provider's own, so it also owns those identities instead of finding them already interned.
    fn declares_classifier(name: &str) -> bool {
        Ty::from_name(name).is_some()
            || Ty::primitive_array_element(name).is_some()
            || matches!(
                name,
                "Array" | "Enum" | "Function" | "EqualityBound" | "Suppress"
            )
    }

    /// The core declaration of `kotlin.<name>`, a name [`Self::declares_classifier`] accepts.
    fn builtin_classifier(name: &str, internal: TypeName) -> LibraryType {
        debug_assert!(
            Self::declares_classifier(name),
            "kotlin.{name} is not a core classifier"
        );

        let mut classifier = LibraryType::declaration_header();
        if name == "Function" {
            classifier.kind = TypeKind::Interface;
            classifier.type_parameters =
                TypeParameters::invariant(vec!["R".to_string()], vec![Vec::new()]);
        }
        if name == "Array" {
            // `class Array<T>`: a runtime test or subtype proof against `Array<*>` projects the
            // symbolic application `Array<T>`, never a raw `Array`.
            classifier.type_parameters =
                TypeParameters::invariant(vec!["T".to_string()], vec![Vec::new()]);
        }
        if name == "Enum" {
            // `enum class E` has the implicit semantic supertype `Enum<E>` even with an empty
            // target classpath. Publish the corresponding core declaration through the same symbol
            // provider as the other language builtins, so checked IR never needs an emitter-only
            // classifier exception merely to format that already-recorded type.
            classifier.type_parameters =
                TypeParameters::invariant(vec!["E".to_string()], vec![Vec::new()]);
        }
        if matches!(name, "EqualityBound" | "Suppress") {
            classifier.kind = TypeKind::Annotation;
        }
        if name == "EqualityBound" {
            classifier.named_parameter_lists.push(ParamList {
                visibility: Visibility::Public,
                names: vec!["bound".to_string()],
                defaults: vec![false].into(),
                types: vec![Ty::obj_args(
                    "kotlin/reflect/KClass",
                    &[Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
                )],
                recv_fun: vec![false].into(),
                vararg: None,
                annotation: None,
            });
            classifier.retention = Some("SOURCE".to_string());
        }
        if name == "Suppress" {
            // `kotlin.Suppress` is a language builtin: parsing and visibility diagnostics must work
            // even for a standalone frontend with no stdlib artifact. Publish its real Kotlin
            // declaration shape at the provider boundary instead of teaching annotation checking a
            // name-based exception.
            classifier.named_parameter_lists.push(ParamList {
                visibility: Visibility::Public,
                names: vec!["names".to_string()],
                defaults: vec![false].into(),
                types: vec![Ty::obj_args("kotlin/Array", &[Ty::String])],
                recv_fun: vec![false].into(),
                vararg: Some(0),
                annotation: None,
            });
            classifier.retention = Some("SOURCE".to_string());
        }
        if name == "Unit" {
            classifier.kind = TypeKind::Object;
        }
        if name != "Any" && name != "Nothing" {
            classifier.supertypes.push_name(crate::types::wk::any());
            classifier
                .supertype_templates
                .push(Ty::obj_name(crate::types::wk::any()));
        }
        if name == "Nothing" {
            // `Nothing` has no instances, but its expressions have every non-null type as a
            // supertype; `Any` is the only declaration owner needed for member lookup here.
            classifier.supertypes.push_name(crate::types::wk::any());
            classifier
                .supertype_templates
                .push(Ty::obj_name(crate::types::wk::any()));
        }
        if name == "Any" {
            classifier.constructors.push(LibraryMember::new(
                "<init>".to_string(),
                Vec::new(),
                Ty::Unit,
                "()V".to_string(),
            ));
            let declarations = [
                (
                    "equals",
                    vec![Ty::nullable(Ty::obj_name(internal))],
                    Ty::Boolean,
                ),
                ("hashCode", Vec::new(), Ty::Int),
                ("toString", Vec::new(), Ty::String),
            ];
            for (name, params, ret) in declarations {
                let mut callable =
                    LibraryCallable::library(internal, name, params.clone(), ret, ret, "");
                callable.semantic_role = super::builtin_declaration::semantic_call_role(
                    super::builtin_declaration::BuiltinMemberDeclaration {
                        owner: internal,
                        name,
                        params: &params,
                        ret,
                        is_property: false,
                        is_operator: false,
                        is_infix: false,
                        annotations: &[],
                    },
                );
                if name == "toString" {
                    // The target-free core provider has no dependency registry from which it could
                    // allocate an `ExternalCallableId`. Preserve the selected declaration as the
                    // backend-neutral Kotlin string-conversion operation instead. Target providers
                    // that publish a concrete `Any.toString` declaration keep ordinary dispatch.
                    callable.member_realization =
                        MemberRealization::Intrinsic(CompilerIntrinsic::NullableAnyToString);
                }
                classifier.insert_declared_callables(
                    name.to_string(),
                    Callables::Functions(FunctionSet {
                        overloads: vec![FunctionInfo::plain(FnKind::Member, None, callable)],
                    }),
                );
            }
        }
        // These are top-level language declarations: every formal belongs to this classifier,
        // and none is captured from an enclosing declaration.
        classifier.own_type_parameter_count = classifier.type_params().len();
        add_core_builtin_declarations(&mut classifier, internal);
        classifier
    }

    fn builtin_kotlin_callables(name: &str) -> Callables {
        let mut functions = FunctionSet::default();
        let mut properties = PropertySet::default();
        match name {
            "plus" => {
                let receiver = Ty::nullable(Ty::String);
                let callable = LibraryCallable::library(
                    crate::types::type_name("kotlin"),
                    "plus",
                    vec![receiver, Ty::nullable(Ty::obj("kotlin/Any"))],
                    Ty::String,
                    Ty::String,
                    "",
                );
                let mut function = FunctionInfo::plain(FnKind::Extension, Some(receiver), callable);
                function.call_sig = CallSig::metadata_plain(1);
                function.flags.operator = true;
                super::builtin_top_level_realization::attach_function_realization(
                    crate::types::type_name("kotlin"),
                    name,
                    &mut function,
                );
                functions.overloads.push(function);
            }
            "toString" => {
                let receiver = Ty::nullable(Ty::obj("kotlin/Any"));
                let callable = LibraryCallable::library(
                    crate::types::type_name("kotlin"),
                    "toString",
                    vec![receiver],
                    Ty::String,
                    Ty::String,
                    "",
                );
                let mut function = FunctionInfo::plain(FnKind::Extension, Some(receiver), callable);
                function.call_sig = CallSig::metadata_plain(0);
                super::builtin_top_level_realization::attach_function_realization(
                    crate::types::type_name("kotlin"),
                    name,
                    &mut function,
                );
                functions.overloads.push(function);
            }
            "code" => {
                let owner = crate::types::type_name("kotlin/CharKt");
                let mut getter = LibraryCallable::library(
                    owner,
                    "getCode",
                    vec![Ty::Char],
                    Ty::Int,
                    Ty::Int,
                    "",
                );
                getter.declaration_owner = Some(crate::types::SemanticCallableOwner::Package(
                    crate::types::type_name("kotlin"),
                ));
                let mut property = PropertyInfo {
                    stores_backing_field: false,
                    return_value_status: None,
                    name: name.to_string(),
                    kind: PropKind::Extension,
                    receiver: Some(Ty::Char),
                    associated_classifier: None,
                    associated_access_owner: None,
                    companion_associated: false,
                    formals: Vec::new(),
                    formal_bounds: Vec::new(),
                    ty: Ty::Int,
                    context_count: 0,
                    context_param_names: Vec::new(),
                    context_parameter_identities: Vec::new(),
                    getter,
                    setter: None,
                    setter_visibility: Visibility::Private,
                    setter_parameter_name: None,
                    is_const: false,
                    implicit_integer_coercion: false,
                    compile_time_constant: None,
                    metadata_constant_read: false,
                    deprecated_hidden: false,
                    accessor_availability: Default::default(),
                    is_final: false,
                    visibility: Visibility::Public,
                    owner,
                    receiver_rank: 0,
                    source_key: None,
                    stable_declaration: None,
                    source_visible: true,
                    getter_declaration: None,
                    setter_declaration: None,
                    source_member: None,
                    producer: crate::libraries::PropertyProducer::KotlinAccessor,
                    read_stability: PropertyReadStability::Unstable,
                };
                property.getter.compiler_intrinsic =
                    super::builtin_top_level_realization::normalized_property_realization(
                        crate::types::type_name("kotlin"),
                        name,
                        &property,
                    );
                properties.overloads.push(property);
            }
            _ => {}
        }
        Callables::from_parts(functions, properties)
    }

    fn builtin_text_callables(name: &str) -> Callables {
        let signatures: &[(&[Ty], Ty)] = match name {
            "substring" => &[(&[Ty::Int], Ty::String), (&[Ty::Int, Ty::Int], Ty::String)],
            "indexOf" => &[(&[Ty::String], Ty::Int)],
            "trimIndent" => &[(&[], Ty::String)],
            "trimMargin" => &[(&[Ty::String], Ty::String)],
            _ => return Callables::None,
        };
        let receiver = Ty::String;
        let owner = crate::types::type_name("kotlin/text/StringsKt");
        let overloads = signatures
            .iter()
            .map(|(params, ret)| {
                let callable = LibraryCallable::library(
                    owner,
                    name,
                    std::iter::once(receiver)
                        .chain(params.iter().copied())
                        .collect(),
                    *ret,
                    *ret,
                    "",
                );
                let mut function = FunctionInfo::plain(FnKind::Extension, Some(receiver), callable);
                if name == "trimMargin" {
                    function.call_sig = CallSig::metadata_member(
                        1,
                        vec!["marginPrefix".to_string()],
                        vec![true],
                        None,
                    );
                }
                super::builtin_top_level_realization::attach_function_realization(
                    crate::types::type_name("kotlin/text"),
                    name,
                    &mut function,
                );
                function
            })
            .collect();
        Callables::Functions(FunctionSet { overloads })
    }

    fn builtin_console_callables(name: &str) -> Callables {
        let arities: &[usize] = match name {
            "print" => &[1],
            "println" => &[0, 1],
            _ => return Callables::None,
        };
        let owner = crate::types::type_name("kotlin/io/ConsoleKt");
        let message = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let overloads = arities
            .iter()
            .map(|arity| {
                let params = if *arity == 0 {
                    Vec::new()
                } else {
                    vec![message]
                };
                let callable =
                    LibraryCallable::library(owner, name, params, Ty::Unit, Ty::Unit, "");
                let mut function = FunctionInfo::plain(FnKind::TopLevel, None, callable);
                super::builtin_top_level_realization::attach_function_realization(
                    crate::types::type_name("kotlin/io"),
                    name,
                    &mut function,
                );
                function
            })
            .collect();
        Callables::Functions(FunctionSet { overloads })
    }

    fn builtin_coroutine_intrinsic_callables(name: &str) -> Callables {
        if name != "COROUTINE_SUSPENDED" {
            return Callables::None;
        }
        let ty = Ty::obj_name(crate::types::wk::any());
        let getter = LibraryCallable::library(
            crate::types::type_name("kotlin/coroutines/intrinsics/IntrinsicsKt"),
            "getCOROUTINE_SUSPENDED",
            Vec::new(),
            ty,
            ty,
            "()Ljava/lang/Object;",
        );
        let mut property = PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: name.to_string(),
            kind: PropKind::TopLevel,
            receiver: None,
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            ty,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: Visibility::Private,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: false,
            visibility: Visibility::Public,
            owner: crate::types::type_name("kotlin/coroutines/intrinsics/IntrinsicsKt"),
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: crate::libraries::PropertyProducer::KotlinAccessor,
            read_stability: PropertyReadStability::Unstable,
        };
        property.getter.compiler_intrinsic =
            super::builtin_top_level_realization::normalized_property_realization(
                crate::types::type_name("kotlin/coroutines/intrinsics"),
                name,
                &property,
            );
        Callables::Properties(PropertySet {
            overloads: vec![property],
        })
    }
}

impl crate::symbol_source::SymbolSource for EmptySymbolSource {
    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        let crate::libraries::ClassifierDeclarationKey::Ordinary(identity) = declaration else {
            return None;
        };
        let record = self.symbols(
            crate::symbol_source::SymbolNamespace::Package(identity.namespace()),
            identity.segment_ref(),
        );
        (record.classifier_name == Some(identity)).then(|| {
            record
                .classifier
                .as_ref()
                .and_then(|shape| shape.declaration_name.clone())
        })
    }

    fn external_callable(
        &self,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::ExternalCallableRealization> {
        super::core_identities::external_callable(identity)
    }

    fn external_property(
        &self,
        identity: crate::fir::ExternalPropertyId,
    ) -> Option<crate::libraries::ExternalPropertyRealization> {
        super::core_identities::external_property(identity)
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        (parent == TypeName::ROOT && name == "kotlin")
            || (parent.matches("kotlin")
                && matches!(name, "coroutines" | "io" | "reflect" | "text"))
            || (parent.matches("kotlin/coroutines") && name == "intrinsics")
    }

    /// Each declaration this provider publishes carries the identity it assigned.
    fn symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<ResolvedSymbols> {
        let mut symbols = (*Self::declarations(namespace, name)).clone();
        if let Some(classifier) = &mut symbols.classifier {
            if let Some(internal) = symbols.classifier_name {
                super::core_identities::register_classifier(
                    std::sync::Arc::make_mut(classifier),
                    internal,
                );
            }
        }
        if let crate::symbol_source::SymbolNamespace::Package(package) = namespace {
            symbols.callables = super::core_identities::register_package_callables(
                package,
                std::mem::take(&mut symbols.callables),
            );
        }
        std::sync::Arc::new(symbols)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbol_source::SymbolSource;

    /// Set only in the child process that [`core_classifiers_are_declared_before_anything_names_them`]
    /// starts, so the probe runs once, with nothing else interned before it.
    const FRESH_INTERNER_PROBE: &str = "KRUSTY_CORE_CLASSIFIER_IDENTITY_PROBE";

    #[test]
    fn core_classifiers_are_declared_before_anything_names_them() {
        if std::env::var_os(FRESH_INTERNER_PROBE).is_some() {
            return;
        }
        // Type names are interned once per process, and earlier tests in this one have named
        // these classifiers. A child process gives the probe an interner that has not.
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "libraries::core_builtins::tests::core_classifier_identity_probe",
                "--nocapture",
            ])
            .env(FRESH_INTERNER_PROBE, "1")
            .output()
            .expect("run the core classifier identity probe");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "core classifier identity probe failed: {}\n{stdout}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn core_classifier_identity_probe() {
        if std::env::var_os(FRESH_INTERNER_PROBE).is_none() {
            return;
        }
        let kotlin = crate::types::type_name("kotlin");
        for name in ["IntArray", "EqualityBound", "Suppress"] {
            assert_eq!(
                crate::types::existing_type_name_child(kotlin, name),
                None,
                "nothing in this process has named kotlin.{name} yet"
            );
            let symbols = EmptySymbolSource
                .symbols(crate::symbol_source::SymbolNamespace::Package(kotlin), name);
            assert_eq!(
                symbols.classifier_name,
                Some(crate::types::type_name(&format!("kotlin/{name}"))),
                "kotlin.{name}"
            );
            let classifier = symbols.classifier.as_ref().expect("core declaration");
            if name == "IntArray" {
                let [size] = classifier.declared_callables["size"].properties() else {
                    panic!("IntArray declares one size property");
                };
                assert_eq!(
                    size.getter.compiler_intrinsic,
                    Some(CompilerIntrinsic::ArraySize)
                );
            }
        }
    }

    #[test]
    fn builtin_declaration_names_belong_to_admitted_core_packages() {
        use crate::symbol_source::SymbolNamespace;
        use crate::types::ClassifierDeclarationName;

        for (package, name) in [
            ("kotlin", "Int"),
            ("kotlin", "Array"),
            ("kotlin", "EqualityBound"),
            ("kotlin/reflect", "KProperty"),
            ("kotlin/reflect", "KFunction"),
        ] {
            let package = crate::types::type_name(package);
            let identity = crate::types::type_name_child(package, name);
            let symbols = EmptySymbolSource.symbols(SymbolNamespace::Package(package), name);
            assert_eq!(symbols.classifier_name, Some(identity));
            assert_eq!(
                symbols.classifier.as_ref().unwrap().declaration_name,
                Some(ClassifierDeclarationName::TopLevel {
                    package,
                    name: name.into(),
                })
            );
            assert!(EmptySymbolSource
                .symbols(SymbolNamespace::Classifier(identity), name)
                .classifier
                .is_none());
            assert!(EmptySymbolSource
                .symbols(
                    SymbolNamespace::Package(crate::types::type_name("other_core")),
                    name
                )
                .classifier
                .is_none());
        }
    }

    #[test]
    fn top_level_core_classifier_formals_never_capture_an_enclosing_declaration() {
        let source = EmptySymbolSource;
        for (owner, parameter) in [
            ("kotlin/Array", "T"),
            ("kotlin/Enum", "E"),
            ("kotlin/Function", "R"),
            ("kotlin/reflect/KProperty", "R"),
            ("kotlin/reflect/KFunction", "R"),
        ] {
            let identity = crate::types::type_name(owner);
            let declaration = source.classifier(identity).expect("core declaration");
            assert_eq!(
                declaration.type_params(),
                &[parameter.to_owned()],
                "{owner}"
            );
            assert_eq!(declaration.own_type_parameter_count, 1, "{owner}");
            assert_eq!(
                &declaration.type_params()[declaration.own_type_parameter_count..],
                &[] as &[String],
                "a top-level declaration has no captured classifier formals: {owner}"
            );
            assert_eq!(
                declaration.type_param_bounds().len(),
                declaration.type_params().len(),
                "{owner}"
            );
        }
    }

    #[test]
    fn core_any_declarations_publish_their_semantic_roles() {
        let classifier = EmptySymbolSource::builtin_classifier("Any", crate::types::wk::any());
        let expected = [
            ("equals", SemanticCallRole::KotlinAnyEquals),
            ("hashCode", SemanticCallRole::KotlinAnyHashCode),
            ("toString", SemanticCallRole::KotlinAnyToString),
        ];
        for (name, role) in expected {
            let [declaration] = classifier.declared_callables[name].functions() else {
                panic!("core Any.{name} declaration");
            };
            assert_eq!(declaration.callable.semantic_role, Some(role));
        }
    }

    #[test]
    fn enum_name_intrinsic_belongs_to_the_exact_core_declaration() {
        let mut kotlin_enum = LibraryType::declaration_header();
        add_core_builtin_declarations(&mut kotlin_enum, crate::types::wk::kotlin_enum());
        let [name] = kotlin_enum.declared_callables["name"].properties() else {
            panic!("core kotlin.Enum publishes one name property");
        };
        assert_eq!(
            name.getter.compiler_intrinsic,
            Some(CompilerIntrinsic::EnumName)
        );

        let mut same_spelling = LibraryType::declaration_header();
        add_core_builtin_declarations(&mut same_spelling, crate::types::type_name("sample/Enum"));
        assert!(!same_spelling.declared_callables.contains_key("name"));
    }

    #[test]
    fn array_size_intrinsic_belongs_to_the_exact_array_classifiers() {
        let size_intrinsic = |classifier: &LibraryType| {
            let [size] = classifier.declared_callables["size"].properties() else {
                panic!("one size property");
            };
            size.getter.compiler_intrinsic
        };
        for owner in [
            "kotlin/Array",
            "kotlin/IntArray",
            "kotlin/BooleanArray",
            "kotlin/UIntArray",
        ] {
            let mut array = LibraryType::declaration_header();
            add_core_builtin_declarations(&mut array, crate::types::type_name(owner));
            assert_eq!(
                size_intrinsic(&array),
                Some(CompilerIntrinsic::ArraySize),
                "{owner}"
            );
        }
        // The `size` a library declares on an unsigned array stays its value class's member.
        let declared = |owner: &str| {
            let mut classifier = LibraryType::declaration_header();
            add_core_builtin_declarations(
                &mut classifier,
                crate::types::type_name("kotlin/IntArray"),
            );
            let mut declared = LibraryType::declaration_header();
            let mut size = classifier.declared_callables["size"].clone();
            let (functions, mut properties) = std::mem::take(&mut size).into_parts();
            for property in &mut properties.overloads {
                property.getter.compiler_intrinsic = None;
            }
            declared.insert_declared_callables(
                "size".to_string(),
                Callables::from_parts(functions, properties),
            );
            add_core_builtin_declarations(&mut declared, crate::types::type_name(owner));
            size_intrinsic(&declared)
        };
        assert_eq!(declared("kotlin/UByteArray"), None);
        assert_eq!(
            declared("kotlin/ShortArray"),
            Some(CompilerIntrinsic::ArraySize)
        );
        let mut user = LibraryType::declaration_header();
        add_core_builtin_declarations(&mut user, crate::types::type_name("sample/IntArray"));
        assert!(!user.declared_callables.contains_key("size"));
    }
}
