//! The SYMBOL rendering of a dependency declaration that a deprecation diagnostic names
//! (`FirDiagnosticRenderers.SYMBOL`): the declaration's short header in source terms, as
//! `fun <T : B> R.name(p: P = ...): Ret`, `var name: Type`, `constructor<T>(p: P): Owner<T>`,
//! `class Name<out T> : Super`, and for a Java declaration `static fun`, `field` and
//! `static field`. Every provider renders through here.

use std::sync::Arc;

use super::{CallSig, GenericSig, LibraryMember, PropKind, PropertyInfo, TypeKind};
use crate::types::{
    type_parameter_source_name, DeprecatedDeclaration, Deprecation, InlineParameterModifier, Ty,
    TypeName, TypeVariance,
};

/// The classifier facts a dependency classifier's rendering names.
pub(crate) struct ClassifierShape<'a> {
    pub name: TypeName,
    pub kind: TypeKind,
    pub is_fun_interface: bool,
    pub is_companion: bool,
    pub type_parameters: &'a [String],
    pub type_parameter_bounds: &'a [Vec<Ty>],
    pub type_parameter_variances: &'a [TypeVariance],
    pub supertypes: &'a [Ty],
}

/// How a dependency property is declared, which its rendering names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropertyDeclaration {
    /// A Kotlin property: `val` or `var`.
    Kotlin,
    /// A Java field, static or not.
    JavaField { is_static: bool },
}

/// Publish a property's deprecations in effect on its accessors. The property's own covers both;
/// an accessor's covers its own uses. Both render the property.
pub(crate) fn publish_property(
    property: &mut PropertyInfo,
    own: Option<Deprecation>,
    getter: Option<Deprecation>,
    setter: Option<Deprecation>,
    declaration: PropertyDeclaration,
) {
    let getter = getter.or_else(|| own.clone());
    let setter = setter.or(own);
    if getter.is_none() && setter.is_none() {
        return;
    }
    let symbol = property_symbol(property, declaration);
    property.getter.deprecation = getter.map(|deprecation| published(deprecation, symbol.clone()));
    if let Some(accessor) = property.setter.as_mut() {
        accessor.deprecation = setter.map(|deprecation| published(deprecation, symbol));
    }
}

/// The deprecation a constructor call reports: the more severe of the constructor's own and its
/// classifier's.
pub(crate) fn constructor_deprecation(
    own: Option<Deprecation>,
    classifier: Option<Deprecation>,
) -> Option<Deprecation> {
    match (own, classifier) {
        (Some(own), Some(class)) if class.level > own.level => Some(class),
        (Some(own), _) => Some(own),
        (None, class) => class,
    }
}

pub(crate) fn published(deprecation: Deprecation, symbol: String) -> Arc<DeprecatedDeclaration> {
    Arc::new(DeprecatedDeclaration {
        deprecation,
        symbol: symbol.into_boxed_str(),
    })
}

/// The facts of one dependency function its rendering names. The declared signature, when the
/// provider has one, is preferred over the call-site shape.
pub(crate) struct FunctionSymbol<'a> {
    pub(crate) name: &'a str,
    pub(crate) generic_sig: Option<&'a GenericSig>,
    pub(crate) receiver: Option<Ty>,
    pub(crate) params: &'a [Ty],
    pub(crate) ret: Ty,
    pub(crate) call_sig: &'a CallSig,
    pub(crate) context_count: usize,
    pub(crate) suspend: bool,
    pub(crate) java_static: bool,
}

impl FunctionSymbol<'_> {
    pub(crate) fn render(&self) -> String {
        let (receiver, params, ret) = match self.generic_sig {
            Some(signature) => (
                signature.receiver,
                signature.params.as_slice(),
                signature.ret,
            ),
            None => (self.receiver, self.params, self.ret),
        };
        let parameters = value_parameters(params, self.call_sig, 0);
        let context_count = self.context_count.min(parameters.len());
        let context = if context_count == 0 {
            String::new()
        } else {
            format!("context({}) ", parameters[..context_count].join(", "))
        };
        let type_parameters = self.generic_sig.map_or_else(String::new, |signature| {
            type_parameters_display(
                &signature.formals,
                &signature.formal_bounds,
                None,
                &self.call_sig.reified_type_parameter_ordinals,
            )
        });
        let type_parameters = if type_parameters.is_empty() {
            type_parameters
        } else {
            format!("{type_parameters} ")
        };
        format!(
            "{}{context}{}fun {type_parameters}{}{}({}): {}",
            if self.java_static { "static " } else { "" },
            if self.suspend { "suspend " } else { "" },
            receiver
                .map(|receiver| format!("{}.", receiver.source_name()))
                .unwrap_or_default(),
            self.name,
            parameters[context_count..].join(", "),
            ret.source_name()
        )
    }
}

/// Each value parameter as `[noinline |crossinline ][vararg ][name: ]Type[ = ...]`, numbering from
/// `first`. A `vararg` parameter shows its element type. A declaration without a recorded source
/// parameter identity renders only the type; a diagnostic must not invent a reflection name.
fn value_parameters(params: &[Ty], call_sig: &CallSig, first: usize) -> Vec<String> {
    params
        .iter()
        .enumerate()
        .map(|(offset, &ty)| {
            let index = first + offset;
            let vararg = call_sig.vararg_index == Some(index);
            let modifier = match call_sig.inline_modifiers.get(index) {
                Some(InlineParameterModifier::Noinline) => "noinline ",
                Some(InlineParameterModifier::Crossinline) => "crossinline ",
                _ => "",
            };
            let name = match call_sig.parameter_identities.get(index) {
                Some(crate::fir::ResolvedParameterIdentity::Source(name))
                | Some(crate::fir::ResolvedParameterIdentity::ContextValue {
                    source_name: name,
                    ..
                }) => format!("{name}: "),
                _ => String::new(),
            };
            let ty = if vararg {
                ty.non_null().array_read_elem().unwrap_or(ty)
            } else {
                ty
            };
            format!(
                "{modifier}{}{name}{}{}",
                if vararg { "vararg " } else { "" },
                ty.source_name(),
                if call_sig.param_defaults.get(index).copied().unwrap_or(false) {
                    " = ..."
                } else {
                    ""
                }
            )
        })
        .collect()
}

/// `<reified T : Bound, in U>`, or empty. A bound is shown unless it is the implicit `Any?`; a
/// variance only when `variances` is given (a classifier's own parameters).
fn type_parameters_display<F: std::ops::Deref<Target = str>>(
    formals: &[F],
    bounds: &[Vec<Ty>],
    variances: Option<&[TypeVariance]>,
    reified: &[u32],
) -> String {
    if formals.is_empty() {
        return String::new();
    }
    let parameters = formals
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let variance = match variances.and_then(|variances| variances.get(index)) {
                Some(TypeVariance::In) => "in ",
                Some(TypeVariance::Out) => "out ",
                _ => "",
            };
            let reified = if reified
                .iter()
                .any(|&ordinal| usize::try_from(ordinal).is_ok_and(|ordinal| ordinal == index))
            {
                "reified "
            } else {
                ""
            };
            let bound = bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .filter(|bound| **bound != Ty::nullable(Ty::obj("kotlin/Any")))
                .map(|bound| format!(" : {}", bound.source_name()))
                .unwrap_or_default();
            format!(
                "{variance}{reified}{}{bound}",
                type_parameter_source_name(name)
            )
        })
        .collect::<Vec<_>>();
    format!("<{}>", parameters.join(", "))
}

/// A constructor of `classifier`, nested in `outer` when it is a nested classifier.
pub(crate) fn constructor_symbol(
    constructor: &LibraryMember,
    classifier: &ClassifierShape<'_>,
    outer: Option<TypeName>,
) -> String {
    let outer = outer
        .map(|outer| format!("{}.", Ty::obj_name(outer).source_name()))
        .unwrap_or_default();
    let type_parameters = type_parameters_display(
        classifier.type_parameters,
        classifier.type_parameter_bounds,
        Some(classifier.type_parameter_variances),
        &[],
    );
    let owner = Ty::obj_args_name(
        classifier.name,
        &classifier
            .type_parameters
            .iter()
            .map(|formal| Ty::ty_param(formal, Ty::obj("kotlin/Any")))
            .collect::<Vec<_>>(),
    );
    format!(
        "{outer}constructor{type_parameters}({}): {}",
        value_parameters(&constructor.params, &constructor.call_sig, 0).join(", "),
        owner.source_name()
    )
}

fn property_symbol(property: &PropertyInfo, declaration: PropertyDeclaration) -> String {
    let keyword = match declaration {
        PropertyDeclaration::JavaField { is_static: true } => "static field",
        PropertyDeclaration::JavaField { is_static: false } => "field",
        PropertyDeclaration::Kotlin if property.setter.is_some() => "var",
        PropertyDeclaration::Kotlin => "val",
    };
    let type_parameters = if property.formals.is_empty() {
        String::new()
    } else {
        let names = property
            .formals
            .iter()
            .map(|formal| type_parameter_source_name(formal))
            .collect::<Vec<_>>();
        format!("<{}> ", names.join(", "))
    };
    format!(
        "{keyword} {type_parameters}{}{}: {}",
        // kotlinc names only an extension receiver; a member's dispatch receiver is implicit.
        property
            .receiver
            .filter(|_| matches!(
                property.kind,
                PropKind::Extension | PropKind::MemberExtension
            ))
            .map(|receiver| format!("{}.", receiver.source_name()))
            .unwrap_or_default(),
        property.name,
        property.ty.source_name()
    )
}

pub(crate) fn classifier_symbol(classifier: &ClassifierShape<'_>) -> String {
    let kind = match classifier.kind {
        TypeKind::Annotation => "annotation class",
        TypeKind::Interface if classifier.is_fun_interface => "fun interface",
        TypeKind::Interface => "interface",
        TypeKind::Enum => "enum class",
        TypeKind::Object if classifier.is_companion => "companion object",
        TypeKind::Object => "object",
        TypeKind::Class => "class",
    };
    let supertypes = if classifier.supertypes.is_empty() {
        "Any".to_string()
    } else {
        classifier
            .supertypes
            .iter()
            .map(|supertype| supertype.source_name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "{kind} {}{} : {supertypes}",
        classifier.name.nested_segment_ref(),
        type_parameters_display(
            classifier.type_parameters,
            classifier.type_parameter_bounds,
            Some(classifier.type_parameter_variances),
            &[],
        )
    )
}
