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
    ClassScope, DeclarationContainer, ManglingError, ManglingType, Placement, PropertyShape,
    TypeParameterShape,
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

impl From<ManglingError> for UnreflectableTypeParameters {
    fn from(error: ManglingError) -> Self {
        Self(error.to_string())
    }
}

/// The type parameters of a referenced current-module function.
pub fn module_callable_type_parameters(
    callable: &IrModuleCallable,
) -> Result<ReflectedTypeParameters, UnreflectableTypeParameters> {
    if callable.type_parameters.is_empty() && callable.owner_type_parameters.is_empty() {
        return Ok(ReflectedTypeParameters::default());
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
    let owner = Owner::of(
        callable.source.package,
        callable.owner,
        &callable.owner_type_parameters,
    )?;
    let own = shapes(&callable.type_parameters)?;
    let shape = CallableShape {
        name: &callable.name,
        contexts: contexts.iter().collect(),
        receiver: receiver.as_ref(),
        params: values.iter().collect(),
        vararg: callable.vararg_parameter.and_then(|vararg| {
            // The index among the value parameters, which the contexts and receiver precede.
            let preceding = contexts.len() + usize::from(receiver.is_some());
            vararg.checked_sub(preceding)
        }),
        type_parameters: own.shapes(),
        expect: false,
        placement: placement(callable.placement)?,
    };
    let result = ManglingType::of(callable.result)?;
    let classes = owner.class_scopes();
    let container = DeclarationContainer {
        package: &owner.package,
        classes: &classes,
        native_interop_library: false,
    };
    let container = callable_full_name(container, &shape, &result)?;
    Ok(reflected(
        &callable.type_parameters,
        &container,
        &callable.owner_type_parameters,
        &owner.name,
    ))
}

/// The type parameters of a referenced current-module property: its own are owned by its getter.
pub fn module_property_type_parameters(
    property: &IrModuleProperty,
) -> Result<ReflectedTypeParameters, UnreflectableTypeParameters> {
    if property.type_parameters.is_empty() && property.owner_type_parameters.is_empty() {
        return Ok(ReflectedTypeParameters::default());
    }
    let contexts = property
        .context_parameters
        .iter()
        .map(|context| ManglingType::of(*context))
        .collect::<Result<Vec<_>, _>>()?;
    let receiver = property
        .extension_receiver
        .map(ManglingType::of)
        .transpose()?;
    let owner = Owner::of(
        property.source.package,
        property.owner,
        &property.owner_type_parameters,
    )?;
    let own = shapes(&property.type_parameters)?;
    let shape = PropertyShape {
        name: &property.name,
        contexts: contexts.iter().collect(),
        receiver: receiver.as_ref(),
        type_parameters: own.shapes(),
        expect: false,
        placement: placement(property.placement)?,
    };
    let result = ManglingType::of(property.ty)?;
    let classes = owner.class_scopes();
    let container = DeclarationContainer {
        package: &owner.package,
        classes: &classes,
        native_interop_library: false,
    };
    let container = getter_full_name(container, &shape, &result)?;
    Ok(reflected(
        &property.type_parameters,
        &container,
        &property.owner_type_parameters,
        &owner.name,
    ))
}

/// The declaration's mangler inputs, split by the role each parameter plays.
struct Parts {
    contexts: Vec<ManglingType>,
    receiver: Option<ManglingType>,
    values: Vec<ManglingType>,
}

fn split_parameters(
    types: impl Iterator<Item = Ty>,
    roles: impl Iterator<Item = crate::ir::IrParameterRole>,
) -> Result<Parts, UnreflectableTypeParameters> {
    use crate::ir::IrParameterRole as Role;
    let mut parts = Parts {
        contexts: Vec::new(),
        receiver: None,
        values: Vec::new(),
    };
    let mut roles = roles;
    for ty in types {
        let role = roles.next().ok_or_else(|| {
            UnreflectableTypeParameters(
                "a declaration with fewer parameter roles than types".into(),
            )
        })?;
        let mangled = ManglingType::of(ty)?;
        match role {
            Role::ContextValue
            | Role::AnonymousContextParameter { .. }
            | Role::ContextReceiver { .. } => parts.contexts.push(mangled),
            Role::ExtensionReceiver => parts.receiver = Some(mangled),
            Role::Value => parts.values.push(mangled),
            other => {
                return Err(UnreflectableTypeParameters(format!(
                    "a declaration parameter of role {other:?}"
                )))
            }
        }
    }
    Ok(parts)
}

fn placement(
    placement: crate::ir::IrStaticPlacement,
) -> Result<Placement<'static>, UnreflectableTypeParameters> {
    match placement {
        crate::ir::IrStaticPlacement::Package => Ok(Placement::Ordinary),
        crate::ir::IrStaticPlacement::CompanionBlock { .. } => Err(UnreflectableTypeParameters(
            "a companion block member, whose owner text Kotlin/Native writes differently".into(),
        )),
    }
}

/// A declaration's own parameters with their bounds, in the form the mangler reads.
struct OwnShapes {
    parameters: Vec<(TyParamName, Vec<ManglingType>)>,
}

impl OwnShapes {
    fn shapes(&self) -> Vec<TypeParameterShape<'_, ManglingType>> {
        self.parameters
            .iter()
            .map(|(id, bounds)| TypeParameterShape {
                id: *id,
                bounds: bounds.iter().collect(),
            })
            .collect()
    }
}

fn shapes(
    parameters: &[IrCallableTypeParameter],
) -> Result<OwnShapes, UnreflectableTypeParameters> {
    parameters
        .iter()
        .map(|parameter| {
            let bounds = parameter
                .bounds
                .iter()
                .map(|(bound, _)| ManglingType::of(*bound))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((TyParamName::new(&parameter.semantic_name), bounds))
        })
        .collect::<Result<Vec<_>, UnreflectableTypeParameters>>()
        .map(|parameters| OwnShapes { parameters })
}

/// Where a declaration sits: its package and the names of the classes around it, outermost first.
struct Owner {
    package: Vec<String>,
    classes: Vec<String>,
    /// The declaring class's qualified name, which owns its type parameters; empty at top level.
    name: String,
    /// The declaring class's own type parameters.
    class_parameters: OwnShapes,
}

impl Owner {
    fn of(
        package: TypeName,
        owner: Option<TypeName>,
        owner_parameters: &[IrCallableTypeParameter],
    ) -> Result<Self, UnreflectableTypeParameters> {
        if owner_parameters
            .iter()
            .any(|parameter| parameter.captured_from_enclosing)
        {
            return Err(UnreflectableTypeParameters(
                "a member of an inner class of a generic class, whose enclosing parameters have \
                 their own owner"
                    .into(),
            ));
        }
        let (classes, name) = match owner {
            None => (Vec::new(), String::new()),
            Some(owner) => (
                kotlin_class_path(owner)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                kotlin_qualified_name(owner),
            ),
        };
        Ok(Self {
            package: package
                .render()
                .split('/')
                .filter(|segment| !segment.is_empty())
                .map(str::to_owned)
                .collect(),
            classes,
            name,
            class_parameters: shapes(owner_parameters)?,
        })
    }

    /// The classes around the declaration for the mangler: the innermost declares the parameters.
    fn class_scopes(&self) -> Vec<ClassScope<'_, ManglingType>> {
        let innermost = self.classes.len().saturating_sub(1);
        self.classes
            .iter()
            .enumerate()
            .map(|(depth, name)| ClassScope {
                name,
                type_parameters: if depth == innermost {
                    self.class_parameters.shapes()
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
