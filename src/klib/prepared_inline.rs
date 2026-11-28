//! The shape of a prepared inline copy, as Kotlin 2.4 serializes one into
//! `default/ir_inlinable_functions/`: a private package-level copy of the inline function whose
//! dispatch receiver is its first regular parameter, `<this>`, and whose non-reified type
//! parameters are erased wherever a value's type names them, each to the erasure the frontend
//! recorded on it. The copy's own identity is signed from the very types it writes; the
//! declaration table still keys it by the original declaration's identity.

use std::borrow::Cow;

use crate::fx_hash::HashMap;
use crate::ir::{FunId, IrFile, IrTypeParameter};
use crate::metadata::id_signature::{
    callable_signature, CallableShape, DeclarationContainer, KlibPublicIdSignature, ManglingError,
    Placement, SignatureType, TypeParameterShape, TypeView,
};
use crate::types::{Ty, TyKind, TyParamName};

/// The types a prepared copy writes for the type parameters `parameters` of a function's checked
/// signature: each non-reified one, by name, as its recorded erasure
/// ([`IrTypeParameter::erased_upper_bound`]). `None` when one has no class erasure.
pub(super) fn erasures(parameters: &[IrTypeParameter]) -> Option<Vec<(String, Ty)>> {
    parameters
        .iter()
        .filter(|parameter| !parameter.reified)
        .map(|parameter| {
            Some((
                parameter.semantic_name.clone(),
                parameter.erased_upper_bound?,
            ))
        })
        .collect()
}

/// `ty` as a prepared copy writes it, given `erasures`: an erased type parameter's occurrence is
/// its bound, nullable where the occurrence is. Other types are written as they are; the type
/// table erases their arguments as it writes each one.
pub(super) fn erase(ty: Ty, erasures: &[(String, Ty)]) -> Ty {
    let (inner, nullable) = match ty.kind() {
        TyKind::Nullable(inner) => (inner, true),
        _ => (ty, false),
    };
    let TyKind::TyParam(name, _) = inner.kind() else {
        return ty;
    };
    match erasures
        .iter()
        .find(|(parameter, _)| parameter == name.as_str())
    {
        Some((_, bound)) if nullable => Ty::nullable(*bound),
        Some((_, bound)) => *bound,
        None => ty,
    }
}

/// The identity of the prepared copy of the inline function `function` of `package`, a member of
/// the class `dispatch` when that is given, whose metadata declares its vararg at `vararg` among
/// its value parameters. The copy is a package-level function whose every parameter is a regular
/// one, in Kotlin IR's order: the dispatch receiver, the context parameters, the extension
/// receiver, then the value parameters, each typed as the copy writes it. `None` when a type
/// parameter has no class erasure: the body writer declines such a function, so it has no copy.
pub(super) fn prepared_signature(
    ir: &IrFile,
    package: &[String],
    function: FunId,
    dispatch: Option<Ty>,
    vararg: Option<usize>,
) -> Option<Result<KlibPublicIdSignature, ManglingError>> {
    let declaration = ir.functions.get(function as usize)?;
    let (type_parameters, params) = match ir.signatures.get(&function) {
        Some(signature) => (
            signature.declared_type_parameters().collect::<Vec<_>>(),
            signature.params.as_slice(),
        ),
        None => (Vec::new(), declaration.params.as_slice()),
    };
    let erasures = erasures(
        ir.signatures
            .get(&function)
            .map_or(&[][..], |signature| signature.type_params.as_slice()),
    )?
    .into_iter()
    .collect::<HashMap<_, _>>();
    let params = dispatch
        .into_iter()
        .chain(
            params
                .iter()
                .map(|&param| crate::types::ty_subst(param, &erasures)),
        )
        .collect::<Vec<_>>();
    let leading = usize::from(dispatch.is_some())
        + usize::from(ir.extension_receiver_fns.contains(&function));
    let names = type_parameters
        .iter()
        .map(|parameter| TyParamName::from(parameter.semantic_name.as_str()))
        .collect::<Vec<_>>();
    let bounds = type_parameters
        .iter()
        .map(|parameter| {
            parameter
                .bounds
                .iter()
                .map(|(bound, _)| *bound)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let shape = CallableShape {
        name: &declaration.name,
        contexts: Vec::new(),
        receiver: None,
        params: params.iter().collect(),
        vararg: vararg.map(|index| index + leading),
        type_parameters: names
            .iter()
            .zip(&bounds)
            .map(|(&id, bounds)| TypeParameterShape {
                id,
                bounds: bounds.iter().collect(),
            })
            .collect(),
        expect: false,
        placement: Placement::Ordinary,
    };
    let container = DeclarationContainer {
        package,
        classes: &[],
        native_interop_library: false,
    };
    Some(callable_signature(container, &shape))
}

/// A checked type as the signature mangler reads it: the type Kotlin IR writes for it.
impl SignatureType for Ty {
    type ParameterId = TyParamName;

    fn view(&self) -> Result<TypeView<'_, Self>, ManglingError> {
        let (inner, nullable) = match self.kind() {
            TyKind::Nullable(inner) => (inner, true),
            _ => (*self, false),
        };
        let class = |name: &str, arguments: &'static [Ty]| TypeView::Class {
            fq_name: Cow::Owned(name.replace('/', ".")),
            arguments: arguments.iter().collect(),
            nullable,
        };
        Ok(match inner.kind() {
            TyKind::Unit => class("kotlin/Unit", &[]),
            TyKind::Nothing => class("kotlin/Nothing", &[]),
            TyKind::BOOLEAN => class("kotlin/Boolean", &[]),
            // The signature is serialized text: the name is rendered at that boundary.
            TyKind::Obj(classifier, arguments) => class(&classifier.render(), arguments.as_slice()),
            // A signature spells a function type by its class over every parameter, contexts and
            // receiver included: `suspend (A) -> R` is `SuspendFunction1<A, R>`.
            TyKind::Fun(shape) => {
                let class_name = match shape.suspend {
                    true => format!("kotlin.coroutines.SuspendFunction{}", shape.params.len()),
                    false => format!("kotlin.Function{}", shape.params.len()),
                };
                TypeView::Class {
                    fq_name: Cow::Owned(class_name),
                    arguments: shape.params.iter().chain([&shape.ret]).collect(),
                    nullable,
                }
            }
            TyKind::TyParam(name, _) => TypeView::Parameter { id: name, nullable },
            TyKind::InProjection(_) | TyKind::OutProjection(_) => match inner.interned_kind() {
                TyKind::InProjection(projected) => TypeView::In(projected),
                TyKind::OutProjection(projected) => TypeView::Out(projected),
                _ => unreachable!("the kind was matched as a projection"),
            },
            TyKind::StarProjection(_) => TypeView::Star,
            _ => return Err(ManglingError::new(format!("unsigned type {self:?}"))),
        })
    }
}
