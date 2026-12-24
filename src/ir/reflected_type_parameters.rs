//! The declaration that owns a type parameter a referenced declaration's type can name.
//!
//! A callable reference's reflected type (`KCallable.returnType`) is the declaration's own type,
//! not an instantiation, so it may name the declaration's type parameters and those of the class
//! that declares it. Kotlin/Native writes the owner of a `KTypeParameter` as one text: a class
//! owns its parameters by its qualified name, any other declaration by its full mangled name
//! ([`crate::metadata::id_signature::callable_full_name`]). Two parameters are the same exactly
//! when name and owner text agree, so the text is computed here once for every target that
//! realizes `KTypeParameter`.

use super::{IrCallableTypeParameter, IrModuleCallable, IrModuleProperty};
use crate::metadata::id_signature::{
    callable_full_name, getter_full_name, kotlin_class_path, kotlin_qualified_name, CallableShape,
    ClassScope, DeclarationContainer, ManglingError, Placement, PropertyShape, TypeParameterShape,
};
use crate::types::{Ty, TyParamName, TypeName};

/// The owner text of each type parameter in scope of one referenced declaration, by semantic
/// identity: the declaration's own parameters, then those of the declaring class.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReflectedTypeParameters {
    containers: Vec<(String, String)>,
}

impl ReflectedTypeParameters {
    /// The owner text of the parameter a type names by its semantic identity.
    pub fn container(&self, semantic_name: &str) -> Option<&str> {
        self.containers
            .iter()
            .find_map(|(name, container)| (name == semantic_name).then_some(container.as_str()))
    }
}

/// Why a declaration's type parameters cannot be reflected.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnreflectableTypeParameters(pub String);

impl std::fmt::Display for UnreflectableTypeParameters {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<ManglingError> for UnreflectableTypeParameters {
    fn from(error: ManglingError) -> Self {
        Self(error.to_string())
    }
}

/// The type parameters of a referenced current-module function.
pub fn module_callable_type_parameters(
    callable: &IrModuleCallable,
) -> Result<Option<ReflectedTypeParameters>, UnreflectableTypeParameters> {
    if !has_reflected_container(callable.placement, &callable.owner_type_parameters) {
        return Ok(None);
    }
    if callable.type_parameters.is_empty() && callable.owner_type_parameters.is_empty() {
        return Ok(Some(ReflectedTypeParameters::default()));
    }
    let Parts {
        contexts,
        receiver,
        values,
    } = split_parameters(
        callable.parameters.iter().copied(),
        callable
            .parameter_identities
            .iter()
            .map(|identity| identity.role),
    )?;
    // The mangler counts value parameters after the contexts and receiver.
    let preceding = contexts.len() + usize::from(receiver.is_some());
    let vararg = callable
        .vararg_parameter
        .map(|vararg| {
            vararg.checked_sub(preceding).ok_or_else(|| {
                UnreflectableTypeParameters(format!(
                    "vararg parameter {vararg} precedes the value parameters"
                ))
            })
        })
        .transpose()?;
    let owner = Owner::of(
        callable.source.package,
        callable.owner,
        &callable.owner_type_parameters,
    );
    let shape = CallableShape {
        name: &callable.name,
        contexts: contexts.iter().collect(),
        receiver: receiver.as_ref(),
        params: values.iter().collect(),
        vararg,
        type_parameters: type_parameter_shapes(&callable.type_parameters),
        expect: false,
        placement: Placement::Ordinary,
    };
    let classes = owner.class_scopes();
    let container = DeclarationContainer {
        package: &owner.package,
        classes: &classes,
        native_interop_library: false,
    };
    let container = callable_full_name(container, &shape, &callable.result)?;
    Ok(Some(reflected(
        &callable.type_parameters,
        &container,
        &callable.owner_type_parameters,
        &owner.name,
    )))
}

/// The type parameters of a referenced current-module property: its own are owned by its getter.
pub fn module_property_type_parameters(
    property: &IrModuleProperty,
) -> Result<Option<ReflectedTypeParameters>, UnreflectableTypeParameters> {
    if !has_reflected_container(property.placement, &property.owner_type_parameters) {
        return Ok(None);
    }
    if property.type_parameters.is_empty() && property.owner_type_parameters.is_empty() {
        return Ok(Some(ReflectedTypeParameters::default()));
    }
    let owner = Owner::of(
        property.source.package,
        property.owner,
        &property.owner_type_parameters,
    );
    let shape = PropertyShape {
        name: &property.name,
        contexts: property.context_parameters.iter().collect(),
        receiver: property.extension_receiver.as_ref(),
        type_parameters: type_parameter_shapes(&property.type_parameters),
        expect: false,
        placement: Placement::Ordinary,
    };
    let classes = owner.class_scopes();
    let container = DeclarationContainer {
        package: &owner.package,
        classes: &classes,
        native_interop_library: false,
    };
    let container = getter_full_name(container, &shape, &property.ty)?;
    Ok(Some(reflected(
        &property.type_parameters,
        &container,
        &property.owner_type_parameters,
        &owner.name,
    )))
}

/// The declaration's mangler inputs, split by the role each parameter plays.
struct Parts {
    contexts: Vec<Ty>,
    receiver: Option<Ty>,
    values: Vec<Ty>,
}

fn split_parameters(
    types: impl ExactSizeIterator<Item = Ty>,
    roles: impl ExactSizeIterator<Item = crate::ir::IrParameterRole>,
) -> Result<Parts, UnreflectableTypeParameters> {
    use crate::ir::IrParameterRole as Role;
    if types.len() != roles.len() {
        return Err(UnreflectableTypeParameters(format!(
            "a declaration's parameter type count ({}) differs from its role count ({})",
            types.len(),
            roles.len()
        )));
    }
    let mut parts = Parts {
        contexts: Vec::new(),
        receiver: None,
        values: Vec::new(),
    };
    for (ty, role) in types.zip(roles) {
        match role {
            Role::ContextValue
            | Role::AnonymousContextParameter { .. }
            | Role::ContextReceiver { .. } => parts.contexts.push(ty),
            Role::ExtensionReceiver if parts.receiver.is_none() => parts.receiver = Some(ty),
            Role::ExtensionReceiver => {
                return Err(UnreflectableTypeParameters(
                    "a declaration has more than one extension receiver".into(),
                ))
            }
            Role::Value => parts.values.push(ty),
            other => {
                return Err(UnreflectableTypeParameters(format!(
                    "a declaration parameter of role {other:?}"
                )))
            }
        }
    }
    Ok(parts)
}

/// Companion block placement and captured outer type parameters still have no owner text.
fn has_reflected_container(
    placement: crate::ir::IrStaticPlacement,
    owner_parameters: &[IrCallableTypeParameter],
) -> bool {
    matches!(placement, crate::ir::IrStaticPlacement::Package)
        && !owner_parameters
            .iter()
            .any(|parameter| parameter.captured_from_enclosing)
}

fn type_parameter_shapes(
    parameters: &[IrCallableTypeParameter],
) -> Vec<TypeParameterShape<'_, Ty>> {
    parameters
        .iter()
        .map(|parameter| TypeParameterShape {
            id: TyParamName::new(&parameter.semantic_name),
            bounds: parameter.bounds.iter().map(|(bound, _)| bound).collect(),
        })
        .collect()
}

/// Where a declaration sits: its package and the names of the classes around it, outermost first.
struct Owner<'a> {
    package: Vec<String>,
    classes: Vec<&'static str>,
    /// The declaring class's qualified name, which owns its type parameters; empty at top level.
    name: String,
    /// The declaring class's own type parameters.
    class_parameters: &'a [IrCallableTypeParameter],
}

impl<'a> Owner<'a> {
    fn of(
        package: TypeName,
        owner: Option<TypeName>,
        owner_parameters: &'a [IrCallableTypeParameter],
    ) -> Self {
        let (classes, name) = match owner {
            None => (Vec::new(), String::new()),
            Some(owner) => (kotlin_class_path(owner), kotlin_qualified_name(owner)),
        };
        let mut package = std::iter::successors(Some(package), |segment| segment.parent())
            .filter(|segment| *segment != TypeName::ROOT)
            .map(|segment| segment.segment_ref().to_owned())
            .collect::<Vec<_>>();
        package.reverse();
        Self {
            package,
            classes,
            name,
            class_parameters: owner_parameters,
        }
    }

    /// The classes around the declaration for the mangler: the innermost declares the parameters.
    fn class_scopes(&self) -> Vec<ClassScope<'_, Ty>> {
        let innermost = self.classes.len().saturating_sub(1);
        self.classes
            .iter()
            .enumerate()
            .map(|(depth, &name)| ClassScope {
                name,
                type_parameters: if depth == innermost {
                    type_parameter_shapes(self.class_parameters)
                } else {
                    Vec::new()
                },
                expect: false,
            })
            .collect()
    }
}

fn reflected(
    own: &[IrCallableTypeParameter],
    own_container: &str,
    owner: &[IrCallableTypeParameter],
    owner_container: &str,
) -> ReflectedTypeParameters {
    let containers = |parameters: &[IrCallableTypeParameter], container: &str| {
        parameters
            .iter()
            .map(|parameter| (parameter.semantic_name.clone(), container.to_owned()))
            .collect::<Vec<_>>()
    };
    ReflectedTypeParameters {
        containers: containers(own, own_container)
            .into_iter()
            .chain(containers(owner, owner_container))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrParameterRole;

    #[test]
    fn reflected_callable_requires_one_role_per_parameter() {
        for (types, roles, message) in [
            (
                vec![Ty::Int],
                vec![],
                "a declaration's parameter type count (1) differs from its role count (0)",
            ),
            (
                vec![],
                vec![IrParameterRole::Value],
                "a declaration's parameter type count (0) differs from its role count (1)",
            ),
        ] {
            assert_eq!(
                split_parameters(types.into_iter(), roles.into_iter()).err(),
                Some(UnreflectableTypeParameters(message.to_owned()))
            );
        }
    }

    #[test]
    fn reflected_callable_distinguishes_unavailable_containers() {
        use crate::ir::IrStaticPlacement;

        let captured = IrCallableTypeParameter {
            name: "T".into(),
            semantic_name: "fixture/Outer#T".into(),
            bounds: Box::default(),
            variance: crate::types::TypeVariance::Invariant,
            reified: false,
            captured_from_enclosing: true,
        };
        assert!(has_reflected_container(IrStaticPlacement::Package, &[]));
        assert!(!has_reflected_container(
            IrStaticPlacement::Package,
            &[captured]
        ));
        assert!(!has_reflected_container(
            IrStaticPlacement::CompanionBlock {
                declaring_class: crate::types::type_name("fixture/Owner"),
            },
            &[]
        ));
    }
}
