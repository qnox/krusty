//! Checked types as kotlinc's IR spells them in a [`TypeIdentity`]. The checker names a hosted
//! plugin's declarations with these, so they sit below the stages that build the plugin IR.

use krusty_plugin_api::ir::{
    ClassName, Classifier, TypeArgument, TypeIdentity, TypeParameterOwner,
};

use crate::libraries::{
    application_arguments_with_star_bounds, has_placeholder_star, SemanticPlatform,
};
use crate::types::{builtin_semantic, type_name_child, Ty, TyKind, TypeName};

/// The type parameters a type may name, by their declared names: a callable's own, in declaration
/// order, plus those of each enclosing class, innermost first, when encoding its member. A module
/// function's body names none.
#[derive(Clone, Copy)]
pub(crate) struct TypeParameters<'a> {
    pub(crate) callable: &'a [crate::types::TyParamName],
    pub(crate) classes: &'a [(TypeName, &'a [String])],
    /// Those of them whose declared bound admits null. A use of one with a non-null bound is
    /// written `T & Any`.
    pub(crate) admitting_null: &'a [String],
}

impl TypeParameters<'_> {
    pub(crate) const NONE: TypeParameters<'static> = TypeParameters {
        callable: &[],
        classes: &[],
        admitting_null: &[],
    };
}

/// A type the source wrote, which is never flexible, as a [`TypeIdentity`], or what it is when the
/// plugin IR cannot spell it yet.
pub(crate) fn identity(ty: Ty, parameters: TypeParameters<'_>) -> Result<TypeIdentity, String> {
    encode(ty, None, parameters)
}

/// [`identity`] of a checked type, which a Java declaration may have left flexible. `platform` says
/// whether a type of unknown nullability also leaves its mutability open.
pub(crate) fn checked_identity(
    ty: Ty,
    platform: &dyn SemanticPlatform,
    parameters: TypeParameters<'_>,
) -> Result<TypeIdentity, String> {
    encode(ty, Some(platform), parameters)
}

fn encode(
    ty: Ty,
    platform: Option<&dyn SemanticPlatform>,
    parameters: TypeParameters<'_>,
) -> Result<TypeIdentity, String> {
    let mut annotations = Vec::new();
    // A Java type of unknown nullability is nullable and marked flexible, as kotlinc keeps it, and
    // so is a collection's unknown mutability.
    let (ty, nullable) = match (ty.kind(), platform) {
        (TyKind::PlatformNullable(inner), Some(platform)) => {
            annotations.push(flexibility("FlexibleNullability"));
            if platform.platform_flexible_upper_bound(inner) != inner {
                annotations.push(flexibility("FlexibleMutability"));
            }
            (inner, true)
        }
        (TyKind::Nullable(inner), _) => (inner, true),
        // The type of the `null` literal is `Nothing?`.
        (TyKind::Null, _) => (Ty::Nothing, true),
        _ => (ty, false),
    };
    let ty = match ty.kind() {
        TyKind::MutabilityFlexible(inner) => {
            annotations.push(flexibility("FlexibleMutability"));
            inner
        }
        _ => ty,
    };
    let classifier = match ty.kind() {
        TyKind::Unit => kotlin_class("Unit"),
        TyKind::Nothing => kotlin_class("Nothing"),
        TyKind::Obj(name, arguments) => Classifier::Class {
            class: class_name(name),
            arguments: arguments
                .iter()
                .map(|argument| type_argument(*argument, platform, parameters))
                .collect::<Result<_, _>>()?,
        },
        TyKind::TyParam(name, bound) => {
            let definitely_non_null = !bound.upper_bound_admits_null()
                && parameters
                    .admitting_null
                    .iter()
                    .any(|formal| formal.as_str() == name.as_str());
            type_parameter(name, parameters, definitely_non_null)?
        }
        TyKind::PlatformNullable(_) | TyKind::MutabilityFlexible(_) => {
            return Err(format!("the unnormalized platform type {ty:?}"))
        }
        TyKind::Fun(signature) => {
            if signature.context_count != 0 {
                return Err("a function type with context parameters".into());
            }
            if signature.has_receiver {
                annotations.push(ClassName {
                    package: "kotlin".into(),
                    classes: vec!["ExtensionFunctionType".into()],
                });
            }
            let name = crate::libraries::function_classifiers::function_classifier_identity(
                signature.params.len(),
                signature.suspend,
            );
            let mut arguments = signature
                .params
                .iter()
                .map(|param| type_argument(*param, platform, parameters))
                .collect::<Result<Vec<_>, _>>()?;
            arguments.push(type_argument(signature.ret, platform, parameters)?);
            Classifier::Class {
                class: class_name(name),
                arguments,
            }
        }
        TyKind::DefinitelyNotNull(inner) => match inner.kind() {
            TyKind::TyParam(name, _) => type_parameter(name, parameters, true)?,
            _ => return Err("a definitely non-null type".into()),
        },
        TyKind::Intersection(_) => return Err("an intersection type".into()),
        TyKind::Captured(..) => return Err("a captured type".into()),
        TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_) => {
            return Err("a projection outside a type argument".into())
        }
        TyKind::RawProjection(_) => return Err("a Java raw type argument".into()),
        TyKind::Null | TyKind::Nullable(_) | TyKind::Error | TyKind::Pending | TyKind::Var(..) => {
            return Err(format!("the unchecked type {ty:?}"))
        }
    };
    Ok(TypeIdentity {
        classifier,
        nullable,
        annotations,
    })
}

/// The annotation kotlinc's IR marks a flexible type with.
fn flexibility(name: &str) -> ClassName {
    ClassName {
        package: "kotlin.internal.ir".into(),
        classes: vec![name.into()],
    }
}

/// The declaration `name` refers to among `parameters`.
fn type_parameter(
    name: crate::types::TyParamName,
    parameters: TypeParameters<'_>,
    definitely_non_null: bool,
) -> Result<Classifier, String> {
    let (owner, index) = if let Some(index) = parameters
        .callable
        .iter()
        .position(|formal| *formal == name)
    {
        (TypeParameterOwner::Callable, index)
    } else {
        parameters
            .classes
            .iter()
            .find_map(|(owner, formals)| {
                let index = formals
                    .iter()
                    .position(|formal| formal.as_str() == name.as_str())?;
                Some((TypeParameterOwner::Class(class_name(*owner)), index))
            })
            .ok_or_else(|| format!("the type parameter `{name}` of a class"))?
    };
    Ok(Classifier::TypeParameter {
        owner,
        index: index as u32,
        definitely_non_null,
    })
}

fn type_argument(
    ty: Ty,
    platform: Option<&dyn SemanticPlatform>,
    parameters: TypeParameters<'_>,
) -> Result<TypeArgument, String> {
    Ok(match ty.kind() {
        TyKind::StarProjection(_) => TypeArgument::Star,
        TyKind::InProjection(inner) => TypeArgument::In(encode(inner, platform, parameters)?),
        TyKind::OutProjection(inner) => TypeArgument::Out(encode(inner, platform, parameters)?),
        _ => TypeArgument::Invariant(encode(ty, platform, parameters)?),
    })
}

fn kotlin_class(name: &str) -> Classifier {
    Classifier::Class {
        class: ClassName {
            package: "kotlin".into(),
            classes: vec![name.into()],
        },
        arguments: Vec::new(),
    }
}

/// `name`'s package and its classes from the outermost in, walked through the name tree.
pub(crate) fn class_name(name: TypeName) -> ClassName {
    let mut classes = Vec::new();
    let mut class = name;
    while let Some(owner) = class.nested_owner() {
        classes.push(class.nested_segment_ref().to_string());
        class = owner;
    }
    classes.push(class.segment_ref().to_string());
    classes.reverse();
    ClassName {
        package: package_name(class.namespace()),
        classes,
    }
}

/// `package`'s dot-separated segments interned from [`TypeName::ROOT`] without rendering.
pub(crate) fn package_type_name(package: &str) -> Result<TypeName, String> {
    if package.is_empty() {
        return Ok(TypeName::ROOT);
    }
    let mut current = TypeName::ROOT;
    for segment in package.split('.') {
        if segment.is_empty() || segment.contains('/') {
            return Err(format!("an invalid package name `{package}`"));
        }
        current = type_name_child(current, segment);
    }
    Ok(current)
}

/// `class`'s classifier identity interned via package and nested-class steps without rendering.
pub(crate) fn classifier_type_name(class: &ClassName) -> Result<TypeName, String> {
    let package = package_type_name(&class.package)?;
    let Some((outer, nested)) = class.classes.split_first() else {
        return Err("a classifier identity without a class name".into());
    };
    if outer.is_empty() || outer.contains('/') {
        return Err(format!("an invalid class name `{outer}`"));
    }
    let mut current = type_name_child(package, outer);
    for segment in nested {
        if segment.is_empty() || segment.contains('/') {
            return Err(format!("an invalid nested class name `{segment}`"));
        }
        current = current.nested_child(segment);
    }
    Ok(current)
}

/// Decodes `identity` back into a semantic [`Ty`], refusing annotations other than the flexibility
/// ones [`checked_identity`] writes, and unresolved type parameters. Star projections use the target parameter's declared bound from `platform` when
/// its classifier is known.
pub(crate) fn ty_from_identity(
    identity: &TypeIdentity,
    platform: &dyn SemanticPlatform,
) -> Result<Ty, String> {
    let (mut flexible_nullability, mut flexible_mutability) = (false, false);
    for annotation in &identity.annotations {
        if *annotation == flexibility("FlexibleNullability") {
            flexible_nullability = true;
        } else if *annotation == flexibility("FlexibleMutability") {
            flexible_mutability = true;
        } else {
            return Err("an annotated type".into());
        }
    }
    let base = match &identity.classifier {
        Classifier::Class { class, arguments } => {
            let name = classifier_type_name(class)?;
            if let Some(function_classifier) =
                crate::libraries::function_classifiers::classifier(name)
            {
                if !function_classifier.is_reflective()
                    && arguments.len() == function_classifier.arity() + 1
                {
                    let mut decoded = Vec::with_capacity(arguments.len());
                    for argument in arguments {
                        match argument {
                            TypeArgument::Invariant(inner) => {
                                decoded.push(ty_from_identity(inner, platform)?)
                            }
                            _ => return Err("a projected function type argument".into()),
                        }
                    }
                    let ret = decoded.pop().expect("arity + 1 elements");
                    Ty::fun_with_shape(decoded, ret, 0, false, function_classifier.is_suspend())
                } else {
                    return Err("an unsupported function classifier shape".into());
                }
            } else if let Some(builtin) = builtin_semantic(name) {
                if !arguments.is_empty() {
                    return Err("a type argument on a non-generic builtin class".into());
                }
                builtin
            } else {
                let mut decoded = arguments
                    .iter()
                    .map(|argument| type_argument_from_identity(argument, platform))
                    .collect::<Result<Vec<_>, _>>()?;
                if has_placeholder_star(&decoded) {
                    if let Some(classifier) = platform.classifier(name) {
                        decoded = application_arguments_with_star_bounds(
                            &classifier.type_parameters,
                            &decoded,
                        );
                    }
                }
                Ty::obj_args_name(name, &decoded)
            }
        }
        Classifier::TypeParameter { .. } => {
            return Err("a type parameter in a non-generic function body".into())
        }
    };
    // A type of unknown nullability already leaves a platform's mutable collection open.
    let implied = flexible_nullability && platform.platform_flexible_upper_bound(base) != base;
    let base = if flexible_mutability && !implied {
        Ty::mutability_flexible(base)
    } else {
        base
    };
    Ok(if flexible_nullability {
        Ty::platform_nullable(base)
    } else if identity.nullable {
        Ty::nullable(base)
    } else {
        base
    })
}

fn type_argument_from_identity(
    argument: &TypeArgument,
    platform: &dyn SemanticPlatform,
) -> Result<Ty, String> {
    Ok(match argument {
        TypeArgument::Star => Ty::star_projection(Ty::nullable(Ty::obj_name(type_name_child(
            type_name_child(TypeName::ROOT, "kotlin"),
            "Any",
        )))),
        TypeArgument::In(inner) => Ty::in_projection(ty_from_identity(inner, platform)?),
        TypeArgument::Out(inner) => Ty::out_projection(ty_from_identity(inner, platform)?),
        TypeArgument::Invariant(inner) => ty_from_identity(inner, platform)?,
    })
}

/// A package's dot-separated name, empty for the root package.
pub(crate) fn package_name(package: TypeName) -> String {
    let mut segments = Vec::new();
    let mut current = package;
    while current != TypeName::ROOT {
        segments.push(current.segment_ref());
        current = current.namespace();
    }
    segments.reverse();
    segments.join(".")
}
