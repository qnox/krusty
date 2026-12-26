//! The identity KLIB IR gives a function a compiler plugin rewrote.
//!
//! A plugin such as Compose appends parameters to a function after the frontend has described it,
//! so metadata keeps the declared shape while the IR declaration, and every call of it, is signed
//! from the longer parameter list. This module signs those functions from the physical parameters
//! the plugin left on the checked declaration, through the same mangler that signs a metadata
//! function.

use super::inline_ir::DeclarationSignatures;
use crate::ir::{FunId, IrFile};
use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, KlibPublicIdSignature,
    ManglingError, Placement, TypeParameterShape,
};
use crate::types::{Ty, TyKind, TypeName};

/// The identity of the function `function` of `package`, signed from its physical parameters:
/// its context parameters, extension receiver and value parameters, with whatever a plugin
/// appended after them. A member is declared in `owner`, a package function in none.
pub(super) fn physical_signature(
    ir: &IrFile,
    declarations: &DeclarationSignatures,
    package: &[String],
    owner: Option<TypeName>,
    function: FunId,
) -> Result<KlibPublicIdSignature, ManglingError> {
    let declaration = &ir.functions[function as usize];
    // The classes around the member, innermost first, with the type parameters each declares and
    // the bounds beyond `Any` it states for them.
    let mut enclosing_classes = Vec::new();
    let mut enclosing = owner;
    while let Some(class) = enclosing {
        let declared = ir
            .class_id_by_name(class)
            .and_then(|class| ir.classes.get(class as usize))
            .ok_or_else(|| {
                ManglingError::new(format!(
                    "function {} is declared in an unknown class",
                    declaration.name
                ))
            })?;
        enclosing_classes.push((class, declared));
        enclosing = class.exact_nested_owner();
    }
    enclosing_classes.reverse();
    // The identity a member's parameter types name each class type parameter by is the one the
    // class's own declared self type applies; the class lists only their source spellings.
    let parameters = enclosing_classes
        .iter()
        .map(|(class_name, class)| {
            let arguments = ir
                .declared_class_self_type(*class_name)
                .map_or(&[][..], |self_type| self_type.type_args());
            if arguments.len() != class.type_params.len() {
                return Err(ManglingError::new(format!(
                    "function {} is declared in a class whose type parameters are not applied",
                    declaration.name
                )));
            }
            class
                .type_params
                .iter()
                .zip(arguments)
                .map(|(name, argument)| {
                    let TyKind::TyParam(id, _) = argument.kind() else {
                        return Err(ManglingError::new(format!(
                            "class type parameter {name} is not a type parameter"
                        )));
                    };
                    let bounds = class
                        .type_param_bounds
                        .iter()
                        .filter(|(bounded, _)| bounded == name)
                        .map(|(_, bound)| *bound)
                        .collect::<Vec<_>>();
                    Ok((id, bounds))
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    // The class names are the ones the metadata declares them under, which keep a literal `$`.
    let names = match owner {
        Some(owner) => declarations.class_scope_names(owner).ok_or_else(|| {
            ManglingError::new(format!(
                "function {} is declared in a class with no metadata scope",
                declaration.name
            ))
        })?,
        None => &[],
    };
    if names.len() != enclosing_classes.len() {
        return Err(ManglingError::new(format!(
            "function {} is declared in a class whose metadata scope differs from its nesting",
            declaration.name
        )));
    }
    let scopes = names
        .iter()
        .zip(&parameters)
        .map(|(name, parameters)| ClassScope::<Ty> {
            name,
            type_parameters: parameters
                .iter()
                .map(|(id, bounds)| TypeParameterShape {
                    id: *id,
                    bounds: bounds.iter().collect(),
                })
                .collect(),
            expect: false,
        })
        .collect::<Vec<_>>();
    if ir
        .signatures
        .get(&function)
        .is_some_and(|generic| !generic.type_params.is_empty())
    {
        return Err(ManglingError::new(format!(
            "generic function {} was rewritten by a compiler plugin",
            declaration.name
        )));
    }
    let declared = ir.declared_parameters(function);
    let contexts = declared.context_count;
    let receiver = usize::from(ir.extension_receiver_fns.contains(&function));
    let (leading, values) = declaration
        .params
        .split_at_checked(contexts + receiver)
        .ok_or_else(|| {
            ManglingError::new(format!(
                "function {} has fewer physical parameters than receivers",
                declaration.name
            ))
        })?;
    let vararg = declared
        .vararg
        .as_ref()
        .map(|vararg| {
            vararg.index.checked_sub(contexts).ok_or_else(|| {
                ManglingError::new(format!(
                    "function {} declares a context parameter as its vararg",
                    declaration.name
                ))
            })
        })
        .transpose()?;
    let shape = CallableShape {
        name: &declaration.name,
        contexts: leading[..contexts].iter().collect(),
        receiver: leading.get(contexts),
        params: values.iter().collect(),
        vararg,
        type_parameters: Vec::new(),
        expect: false,
        placement: Placement::Ordinary,
    };
    callable_signature(
        DeclarationContainer {
            package,
            classes: &scopes,
            native_interop_library: false,
        },
        &shape,
    )
}
