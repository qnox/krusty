//! Kotlin compiler-provided function classifier declarations.
//!
//! `FunctionN`, `SuspendFunctionN`, and their reflective counterparts are source-language
//! declarations supplied by Kotlin's builtins provider. A target may seed the record with a
//! physical realization, but the classifier family, generic variance, callable shape, and Kotlin
//! supertypes are stated here once. Resolution therefore never derives them from a backend ABI.

use std::sync::Arc;

use crate::libraries::{
    CallSig, Callables, ClassifierInheritance, FnKind, FunctionInfo, FunctionSet, LibraryCallable,
    LibraryMember, LibraryType, TypeKind,
};
use crate::types::{type_name, type_name_child, wk, Ty, TyKind, TypeName, TypeVariance};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FunctionClassKind {
    Function,
    KFunction,
    SuspendFunction,
    KSuspendFunction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionClassifier {
    kind: FunctionClassKind,
    arity: usize,
}

impl FunctionClassifier {
    /// The language declaration that owns this family's invocation, including the invocation
    /// inherited by a reflective function classifier.
    pub(crate) fn invocation_classifier(self) -> Self {
        Self {
            kind: match self.kind {
                FunctionClassKind::KFunction => FunctionClassKind::Function,
                FunctionClassKind::KSuspendFunction => FunctionClassKind::SuspendFunction,
                kind => kind,
            },
            arity: self.arity,
        }
    }

    pub fn arity(self) -> usize {
        self.arity
    }

    pub fn is_suspend(self) -> bool {
        matches!(
            self.kind,
            FunctionClassKind::SuspendFunction | FunctionClassKind::KSuspendFunction
        )
    }

    pub fn is_reflective(self) -> bool {
        matches!(
            self.kind,
            FunctionClassKind::KFunction | FunctionClassKind::KSuspendFunction
        )
    }

    pub(crate) fn identity(self) -> TypeName {
        let (package, name) = self.declaration();
        type_name_child(package, &name)
    }

    fn declaration_name(self) -> crate::types::ClassifierDeclarationName {
        let (package, name) = self.declaration();
        crate::types::ClassifierDeclarationName::TopLevel {
            package,
            name: name.into(),
        }
    }

    fn declaration(self) -> (TypeName, String) {
        let (package, prefix) = match self.kind {
            FunctionClassKind::Function => ("kotlin", "Function"),
            FunctionClassKind::SuspendFunction => ("kotlin/coroutines", "SuspendFunction"),
            FunctionClassKind::KFunction => ("kotlin/reflect", "KFunction"),
            FunctionClassKind::KSuspendFunction => ("kotlin/reflect", "KSuspendFunction"),
        };
        (type_name(package), format!("{prefix}{}", self.arity))
    }
}

/// Recognize a declaration identity owned by Kotlin's function-class builtins provider.
pub fn classifier(internal: TypeName) -> Option<FunctionClassifier> {
    let package = internal.parent()?;
    let (kind, digits) = if package == wk::kotlin_package() {
        (
            FunctionClassKind::Function,
            internal.segment_ref().strip_prefix("Function")?,
        )
    } else if package == wk::kotlin_coroutines_package() {
        (
            FunctionClassKind::SuspendFunction,
            internal.segment_ref().strip_prefix("SuspendFunction")?,
        )
    } else if package == wk::kotlin_reflect_package() {
        if let Some(digits) = internal.segment_ref().strip_prefix("KSuspendFunction") {
            (FunctionClassKind::KSuspendFunction, digits)
        } else {
            (
                FunctionClassKind::KFunction,
                internal.segment_ref().strip_prefix("KFunction")?,
            )
        }
    } else {
        return None;
    };
    let arity = digits.parse().ok()?;
    Some(FunctionClassifier { kind, arity })
}

/// Intern a provider-owned classifier identity only after its complete namespace and numeric family
/// have been recognized. The package is already an interned namespace; the leaf enters the name
/// tree only when it is one of the numeric function families.
pub(crate) fn classifier_name_in(package: TypeName, name: &str) -> Option<TypeName> {
    let digits = if package.matches("kotlin") {
        name.strip_prefix("Function")?
    } else if package.matches("kotlin/coroutines") {
        name.strip_prefix("SuspendFunction")?
    } else if package.matches("kotlin/reflect") {
        match name.strip_prefix("KSuspendFunction") {
            Some(digits) => digits,
            None => name.strip_prefix("KFunction")?,
        }
    } else {
        return None;
    };
    (!digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit())).then_some(())?;
    Some(type_name_child(package, name))
}

/// A supertype as a classifier: a function type (`class C : suspend (A) -> R`) stands for the
/// function classifier it is an instance of, applied to its parameters and result
/// (`kotlin/coroutines/SuspendFunction1<A, R>`), which declares the `invoke` a class declaring
/// that supertype overrides.
pub fn supertype_classifier(supertype: Ty) -> Ty {
    let TyKind::Fun(signature) = supertype.kind() else {
        return supertype;
    };
    let classifier = function_classifier_identity(signature.params.len(), signature.suspend);
    let mut arguments = signature.params.clone();
    arguments.push(signature.ret);
    Ty::obj_args_name(classifier, &arguments)
}

/// The classifier a class literal (`T::class`) names for `ty`: a function type stands for the
/// function classifier of its arity (`(A) -> R` → `kotlin/Function1<A, R>`), while every other
/// type keeps its own identity.
pub fn class_literal_classifier(ty: Ty) -> Ty {
    if ty.non_null().is_fun() {
        supertype_classifier(ty.non_null())
    } else {
        ty
    }
}

/// The function classifier a function type of `arity` parameters (an extension receiver and context
/// parameters included) is an instance of: `kotlin/FunctionN` or `kotlin/coroutines/SuspendFunctionN`.
pub fn function_classifier_identity(arity: usize, suspend: bool) -> TypeName {
    FunctionClassifier {
        kind: if suspend {
            FunctionClassKind::SuspendFunction
        } else {
            FunctionClassKind::Function
        },
        arity,
    }
    .identity()
}

pub fn is_reflective_function_classifier(internal: TypeName) -> bool {
    classifier(internal).is_some_and(FunctionClassifier::is_reflective)
}

pub(crate) fn function_type(arity: usize) -> Ty {
    Ty::obj_name(
        FunctionClassifier {
            kind: FunctionClassKind::Function,
            arity,
        }
        .identity(),
    )
}

pub(crate) fn property_reference_type(arity: usize, mutable: bool, args: &[Ty]) -> Option<Ty> {
    let prefix = if mutable {
        "KMutableProperty"
    } else {
        "KProperty"
    };
    if arity > 2 || args.len() != arity + 1 || args.contains(&Ty::Error) {
        return None;
    }
    let classifier = type_name_child(type_name("kotlin/reflect"), &format!("{prefix}{arity}"));
    Some(Ty::obj_args_name(classifier, args))
}

/// Select the reflective classifier from an already-resolved function signature. Direction matters:
/// consumers never parse a reflective classifier spelling to reconstruct callable semantics.
pub(crate) fn function_reference_type(function: Ty) -> Option<Ty> {
    let TyKind::Fun(signature) = function.kind() else {
        return None;
    };
    if signature.context_count != 0 {
        return None;
    }
    let mut arguments = signature.params.to_vec();
    arguments.push(signature.ret);
    let classifier =
        reflective_function_classifier_identity(signature.params.len(), signature.suspend);
    Some(Ty::obj_args_name(classifier, &arguments))
}

/// The builtin reflective function interface for the given arity and suspension family.
pub fn reflective_function_classifier_identity(arity: usize, suspend: bool) -> TypeName {
    FunctionClassifier {
        kind: if suspend {
            FunctionClassKind::KSuspendFunction
        } else {
            FunctionClassKind::KFunction
        },
        arity,
    }
    .identity()
}

fn type_parameters(arity: usize) -> (Vec<String>, Vec<Ty>, Vec<Vec<Ty>>, Vec<TypeVariance>) {
    let mut names = (1..=arity)
        .map(|index| format!("P{index}"))
        .collect::<Vec<_>>();
    names.push("R".to_string());
    let upper = Ty::nullable(Ty::obj("kotlin/Any"));
    let arguments = names
        .iter()
        .map(|formal| Ty::ty_param(formal, upper))
        .collect::<Vec<_>>();
    let bounds = vec![vec![upper]; arguments.len()];
    let mut variances = vec![TypeVariance::In; arity];
    variances.push(TypeVariance::Out);
    (names, arguments, bounds, variances)
}

/// The call shape of a synthesized `invoke`, whose parameters kotlinc's function class descriptor
/// names `p1` to `pN`: an override's bridge carries those names.
fn synthesized_invoke_call_sig(arity: usize) -> CallSig {
    let mut call_sig = CallSig::metadata_plain(arity);
    call_sig.parameter_identities = (1..=arity)
        .map(|ordinal| crate::fir::ResolvedParameterIdentity::Source(format!("p{ordinal}").into()))
        .collect();
    call_sig
}

fn ensure_invoke(
    shape: &mut LibraryType,
    identity: TypeName,
    parameters: &[Ty],
    result: Ty,
    suspend: bool,
) {
    let role = Some(crate::types::SemanticCallRole::KotlinFunctionInvoke);
    let suspend_declared_ret = suspend.then_some(result);
    let already_declared = shape
        .declared_callables
        .get("invoke")
        .is_some_and(|callables| {
            let (functions, _) = callables.clone().into_parts();
            functions.overloads.iter().any(|candidate| {
                candidate.semantic_params().as_ref() == parameters
                    && candidate.callable.ret.canonical_semantic() == result
            })
        });
    if !already_declared {
        let mut callable = LibraryCallable::library(
            identity,
            "invoke",
            parameters.to_vec(),
            result,
            result,
            String::new(),
        );
        callable.owner_is_interface = true;
        callable.suspend = suspend;
        callable.semantic_role = role;
        callable.declared_params = Some(parameters.to_vec().into_boxed_slice());
        callable.declared_ret = suspend_declared_ret;
        let mut declaration =
            FunctionInfo::plain(FnKind::Member, Some(Ty::obj_name(identity)), callable);
        declaration.call_sig = synthesized_invoke_call_sig(parameters.len());
        declaration.flags.operator = true;
        declaration.flags.is_abstract = true;
        declaration.flags.suspend = suspend;
        // The seed's own `invoke` has the physical shape (a suspend function's runtime interface
        // takes the continuation as one more parameter); the classifier declares only this one.
        shape.members.retain(|member| member.name != "invoke");
        shape.insert_declared_callables(
            "invoke".to_string(),
            Callables::Functions(FunctionSet {
                overloads: vec![declaration],
            }),
        );
    }
    if let Some(callables) = shape.declared_callables.get_mut("invoke") {
        let (mut functions, properties) = std::mem::take(callables).into_parts();
        for candidate in &mut functions.overloads {
            if candidate.semantic_params().as_ref() == parameters
                && candidate.callable.ret.canonical_semantic() == result
            {
                candidate.callable.semantic_role = role;
                candidate.callable.declared_params = candidate
                    .callable
                    .declared_params
                    .take()
                    .or_else(|| Some(parameters.to_vec().into_boxed_slice()));
                candidate.callable.declared_ret =
                    candidate.callable.declared_ret.or(suspend_declared_ret);
            }
        }
        *callables = Callables::from_parts(functions, properties);
    }
    if !shape.members.iter().any(|member| {
        member.name == "invoke" && member.params == parameters && member.ret == result
    }) {
        let mut member = LibraryMember::new(
            "invoke".to_string(),
            parameters.to_vec(),
            result,
            String::new(),
        );
        member.owner = Some(identity);
        member.set_is_abstract(true);
        member.set_is_interface(true);
        member.set_is_operator(true);
        member.set_suspend(suspend);
        member.semantic_role = role;
        // The selected declaration's own parameters (the class's type parameters) are the
        // representation boundary of every argument, as at any dependency member.
        member.declared_params = Some(parameters.to_vec().into_boxed_slice());
        // kotlinc synthesizes these classifiers inside the standard library's must-use scope, and
        // an override inherits the status of the declaration it overrides.
        member.return_value_status = Some(crate::types::ReturnValueStatus::MustUse);
        if suspend {
            // A suspend member publishes its CPS continuation as its final physical parameter;
            // `FunctionN.invoke` takes it as an `Object`.
            member.physical_params.push(Ty::obj("kotlin/Any"));
            member.physical_ret = Ty::obj("kotlin/Any");
            member.physical_parameter_plan = Some(
                crate::libraries::physical_parameter_plan::parameter_plan(
                    member.params.len(),
                    member.physical_params.len(),
                    false,
                    true,
                )
                .expect("a suspend invoke is its source parameters then the continuation"),
            );
        }
        member.call_sig = synthesized_invoke_call_sig(parameters.len());
        shape.members.push(member);
    }
    for member in &mut shape.members {
        if member.name == "invoke" && member.params == parameters && member.ret == result {
            member.semantic_role = role;
            if suspend {
                // The applied result can have a different carrier. An overriding dependency
                // still inherits the synthetic member's own generic declared result.
                member.declared_ret = Some(result);
            }
        }
    }
}

/// Normalize a provider-selected seed into the common semantic declaration for this function
/// classifier. The seed may retain opaque physical callable handles; every source-visible fact is
/// overwritten here from the compiler-owned family definition.
pub(crate) fn normalize(function: FunctionClassifier, mut shape: LibraryType) -> LibraryType {
    let (names, arguments, bounds, variances) = type_parameters(function.arity);
    let result = *arguments.last().expect("function result parameter");
    let callable = Ty::fun_with_shape(
        arguments[..function.arity].to_vec(),
        result,
        0,
        false,
        function.is_suspend(),
    );
    shape.is_kotlin = true;
    shape.declaration_name = Some(function.declaration_name());
    shape.kind = TypeKind::Interface;
    shape.inheritance = ClassifierInheritance {
        is_abstract: true,
        is_extensible: true,
        has_no_arg_constructor: false,
    };
    shape.type_parameters = crate::types::TypeParameters::new(names, bounds, variances);
    shape.own_type_parameter_count = function.arity + 1;
    shape.callable_signature = Some(callable);
    shape.callable_signatures = vec![callable];
    if function.is_reflective() {
        let callable_classifier = FunctionClassifier {
            kind: if function.is_suspend() {
                FunctionClassKind::SuspendFunction
            } else {
                FunctionClassKind::Function
            },
            arity: function.arity,
        }
        .identity();
        shape.supertypes = vec![
            type_name(crate::types::KFUNCTION_INTERNAL),
            callable_classifier,
        ]
        .into();
        shape.supertype_templates = vec![
            Ty::obj_args(crate::types::KFUNCTION_INTERNAL, &[result]),
            Ty::obj_args_name(callable_classifier, &arguments),
        ];
    } else {
        shape.supertypes = vec![type_name("kotlin/Function")].into();
        shape.supertype_templates = vec![Ty::obj_args("kotlin/Function", &[result])];
        ensure_invoke(
            &mut shape,
            function.identity(),
            &arguments[..function.arity],
            result,
            function.is_suspend(),
        );
    }
    shape
}

/// Build the declaration without a target realization. Providers that have no physical function
/// interface use this record directly; target adapters may instead pass a seed carrying opaque emit
/// identities to [`normalize`].
pub(crate) fn synthetic(function: FunctionClassifier) -> Arc<LibraryType> {
    Arc::new(normalize(function, LibraryType::declaration_header()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_declaration_names_follow_each_function_family_and_seed() {
        use crate::types::ClassifierDeclarationName;

        for (kind, package, prefix) in [
            (FunctionClassKind::Function, "kotlin", "Function"),
            (
                FunctionClassKind::SuspendFunction,
                "kotlin/coroutines",
                "SuspendFunction",
            ),
            (FunctionClassKind::KFunction, "kotlin/reflect", "KFunction"),
            (
                FunctionClassKind::KSuspendFunction,
                "kotlin/reflect",
                "KSuspendFunction",
            ),
        ] {
            for arity in [0, 30] {
                let function = FunctionClassifier { kind, arity };
                let expected = ClassifierDeclarationName::TopLevel {
                    package: type_name(package),
                    name: format!("{prefix}{arity}").into(),
                };
                assert_eq!(synthetic(function).declaration_name, Some(expected.clone()));
                let mut seed = LibraryType::declaration_header();
                seed.declaration_name = Some(ClassifierDeclarationName::TopLevel {
                    package: type_name("physical_function"),
                    name: "Carrier".into(),
                });
                assert_eq!(normalize(function, seed).declaration_name, Some(expected));
            }
        }
    }

    #[test]
    fn classifier_name_in_recognizes_numeric_families_without_a_rendered_path() {
        let function = classifier_name_in(type_name("kotlin"), "Function2").expect("Function2");
        assert!(function.matches("kotlin/Function2"));
        let reflective =
            classifier_name_in(type_name("kotlin/reflect"), "KFunction1").expect("KFunction1");
        assert!(reflective.matches("kotlin/reflect/KFunction1"));
        assert!(classifier_name_in(type_name("kotlin"), "println").is_none());
        assert!(classifier_name_in(type_name("demo"), "Function1").is_none());
    }

    #[test]
    fn recognizes_only_the_builtin_classifier_namespaces() {
        assert!(classifier(type_name("kotlin/reflect/KFunction23")).is_some());
        assert!(classifier(type_name("kotlin/coroutines/SuspendFunction1")).is_some());
        assert!(classifier(type_name("kotlin/reflect/KSuspendFunction1")).is_some());
        assert!(classifier(type_name("kotlin/reflect/KFunction")).is_none());
        assert!(classifier(type_name("kotlin/coroutines/SuspendFunction")).is_none());
        assert!(classifier(type_name("other/KFunction1")).is_none());
        assert!(classifier(type_name("kotlin/reflect/KFunctionX")).is_none());
    }

    #[test]
    fn synthetic_function_has_complete_common_shape() {
        let function = classifier(type_name("kotlin/Function30")).expect("Function30 identity");
        let shape = synthetic(function);
        let TyKind::Fun(signature) = shape.callable_signature.expect("callable shape").kind()
        else {
            panic!("Function30 callable signature is not a function")
        };
        assert_eq!(shape.type_params().len(), 31);
        assert_eq!(signature.params.len(), 30);
        assert!(shape.represents_function_type());
        assert!(shape.declared_callables.contains_key("invoke"));
        let (functions, _) = shape
            .declared_callables
            .get("invoke")
            .expect("invoke declaration")
            .clone()
            .into_parts();
        assert_eq!(functions.overloads.len(), 1);
        assert_eq!(
            functions.overloads[0].callable.semantic_role,
            Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
        );
        assert_eq!(
            shape
                .members
                .iter()
                .find(|member| member.name == "invoke")
                .expect("invoke member")
                .semantic_role,
            Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
        );
    }

    #[test]
    fn synthetic_suspend_invoke_preserves_the_declared_result_type() {
        let function = classifier(type_name("kotlin/coroutines/SuspendFunction1")).unwrap();
        let shape = synthetic(function);
        let invoke = shape
            .members
            .iter()
            .find(|member| member.name == "invoke")
            .expect("suspend invoke member");
        assert!(invoke.ret.is_ty_param());
        assert_eq!(invoke.declared_ret, Some(invoke.ret));
        assert_eq!(invoke.physical_ret, Ty::obj("kotlin/Any"));
    }

    #[test]
    fn normalization_attaches_the_role_to_an_existing_invoke_declaration() {
        let function = classifier(type_name("kotlin/Function1")).expect("Function1 identity");
        let mut seed = (*synthetic(function)).clone();
        let callables = seed
            .declared_callables
            .get_mut("invoke")
            .expect("invoke declaration");
        let (mut functions, properties) = std::mem::take(callables).into_parts();
        functions.overloads[0].callable.semantic_role = None;
        *callables = Callables::from_parts(functions, properties);
        seed.members
            .iter_mut()
            .find(|member| member.name == "invoke")
            .expect("invoke member")
            .semantic_role = None;

        let normalized = normalize(function, seed);
        assert_eq!(
            normalized.declared_callables["invoke"].functions()[0]
                .callable
                .semantic_role,
            Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
        );
        assert_eq!(
            normalized
                .members
                .iter()
                .find(|member| member.name == "invoke")
                .expect("invoke member")
                .semantic_role,
            Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
        );
    }

    #[test]
    fn references_are_selected_from_the_resolved_signature() {
        let function = Ty::fun_with_shape(vec![Ty::Int], Ty::String, 0, false, true);
        assert_eq!(
            function_reference_type(function),
            Some(Ty::obj_args(
                "kotlin/reflect/KSuspendFunction1",
                &[Ty::Int, Ty::String]
            ))
        );
        assert_eq!(
            property_reference_type(1, false, &[Ty::String, Ty::Int]),
            Some(Ty::obj_args(
                "kotlin/reflect/KProperty1",
                &[Ty::String, Ty::Int]
            ))
        );
    }

    #[test]
    fn suspend_invoke_records_declared_ret_and_parameters() {
        let function =
            classifier(type_name("kotlin/coroutines/SuspendFunction1")).expect("SuspendFunction1");
        let shape = synthetic(function);
        let (_, arguments, _, _) = type_parameters(1);
        let param = arguments[0];
        let result = arguments[1];
        let invoke_callable = &shape.declared_callables["invoke"].functions()[0].callable;
        assert_eq!(invoke_callable.declared_ret, Some(result));
        assert_eq!(
            invoke_callable.declared_params.as_deref(),
            Some([param].as_slice())
        );
        let invoke_member = shape
            .members
            .iter()
            .find(|member| member.name == "invoke")
            .expect("invoke member");
        assert_eq!(invoke_member.declared_ret, Some(result));
        assert_eq!(
            invoke_member.declared_params.as_deref(),
            Some([param].as_slice())
        );
    }
}
