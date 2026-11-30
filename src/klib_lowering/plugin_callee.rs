//! The public KLIB signature of a classpath function a plugin's returned IR calls.
//!
//! The plugin names the declaration by its owner and parameter types, as kotlinc's IR spells them.
//! The signature is the one kotlinc mangles for that declaration, so it links to the declaration's
//! own serialized signature by identity alone. What the identity does not carry (type parameters
//! and their bounds, `expect`) is refused by what it is, never guessed.

use std::borrow::Cow;

use krusty_plugin_api::ir::{
    CallableIdentity, CallableKind, ClassName, Classifier, TypeArgument, TypeIdentity,
};

use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, KlibPublicIdSignature,
    ManglingError, Placement, SignatureType, TypeView,
};

/// A plugin type, in the form the signature mangler reads.
enum MangledType {
    Class {
        fq_name: String,
        arguments: Vec<MangledType>,
        nullable: bool,
    },
    In(Box<MangledType>),
    Out(Box<MangledType>),
    Star,
}

impl SignatureType for MangledType {
    /// No type parameter reaches the mangler: a type that names one is refused first.
    type ParameterId = u32;

    fn view(&self) -> Result<TypeView<'_, Self>, ManglingError> {
        Ok(match self {
            MangledType::Class {
                fq_name,
                arguments,
                nullable,
            } => TypeView::Class {
                fq_name: Cow::Borrowed(fq_name),
                arguments: arguments.iter().collect(),
                nullable: *nullable,
            },
            MangledType::In(inner) => TypeView::In(inner),
            MangledType::Out(inner) => TypeView::Out(inner),
            MangledType::Star => TypeView::Star,
        })
    }
}

fn mangled_type(identity: &TypeIdentity) -> Result<MangledType, String> {
    if !identity.annotations.is_empty() {
        return Err("a callee parameter type with annotations".to_string());
    }
    let Classifier::Class { class, arguments } = &identity.classifier else {
        return Err("a callee parameter that is a type parameter".to_string());
    };
    let ClassName { package, classes } = class;
    let mut fq_name = package.clone();
    for name in classes {
        if !fq_name.is_empty() {
            fq_name.push('.');
        }
        fq_name.push_str(name);
    }
    let arguments = arguments
        .iter()
        .map(|argument| {
            Ok(match argument {
                TypeArgument::Star => MangledType::Star,
                TypeArgument::Invariant(ty) => mangled_type(ty)?,
                TypeArgument::In(ty) => MangledType::In(Box::new(mangled_type(ty)?)),
                TypeArgument::Out(ty) => MangledType::Out(Box::new(mangled_type(ty)?)),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(MangledType::Class {
        fq_name,
        arguments,
        nullable: identity.nullable,
    })
}

/// The public signature `callee` has in a KLIB, or what the identity cannot say of it.
pub(super) fn callee_signature(callee: &CallableIdentity) -> Result<KlibPublicIdSignature, String> {
    let CallableKind::Function { name } = &callee.kind else {
        return Err("a call to a classpath property or constructor".to_string());
    };
    if callee.type_parameters != 0 {
        return Err("a call to a generic classpath function".to_string());
    }
    let package: Vec<String> = callee
        .package
        .split('.')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    let classes: Vec<ClassScope<'_, MangledType>> = callee
        .classes
        .iter()
        .map(|name| ClassScope {
            name,
            type_parameters: Vec::new(),
            expect: false,
        })
        .collect();
    let container = DeclarationContainer {
        package: &package,
        classes: &classes,
        native_interop_library: false,
    };
    let contexts = callee
        .context_parameters
        .iter()
        .map(mangled_type)
        .collect::<Result<Vec<_>, _>>()?;
    let receiver = callee
        .extension_receiver
        .as_ref()
        .map(mangled_type)
        .transpose()?;
    let parameters = callee
        .value_parameters
        .iter()
        .map(mangled_type)
        .collect::<Result<Vec<_>, _>>()?;
    let shape = CallableShape {
        name,
        contexts: contexts.iter().collect(),
        receiver: receiver.as_ref(),
        params: parameters.iter().collect(),
        vararg: None,
        type_parameters: Vec::new(),
        expect: false,
        placement: Placement::Ordinary,
    };
    callable_signature(container, &shape).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(package: &str, name: &str) -> TypeIdentity {
        TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: package.to_string(),
                    classes: vec![name.to_string()],
                },
                arguments: Vec::new(),
            },
            nullable: false,
            annotations: Vec::new(),
        }
    }

    fn function(name: &str, package: &str, parameters: Vec<TypeIdentity>) -> CallableIdentity {
        CallableIdentity {
            kind: CallableKind::Function {
                name: name.to_string(),
            },
            package: package.to_string(),
            classes: Vec::new(),
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: parameters,
        }
    }

    #[test]
    fn a_top_level_function_has_the_signature_kotlinc_mangles_for_it() {
        // `kotlin.assert(Boolean)`; the mangled form is `assert(kotlin.Boolean){}`.
        let signature = callee_signature(&function(
            "assert",
            "kotlin",
            vec![class("kotlin", "Boolean")],
        ))
        .unwrap();
        assert_eq!(signature.declaration().segments(), ["assert"]);
        assert_eq!(signature.package().segments(), ["kotlin"]);
        assert_eq!(
            signature.member_id(),
            Some(crate::metadata::id_signature::mangled_id(
                "assert(kotlin.Boolean){}"
            ))
        );
    }

    #[test]
    fn a_member_is_named_under_its_classes_and_the_root_package_has_no_segments() {
        let mut callee = function("get", "", vec![class("kotlin", "Int")]);
        callee.classes = vec!["Outer".to_string(), "Inner".to_string()];
        let signature = callee_signature(&callee).unwrap();
        assert_eq!(
            signature.declaration().segments(),
            ["Outer", "Inner", "get"]
        );
        assert!(signature.package().segments().is_empty());
    }

    #[test]
    fn what_the_identity_cannot_say_is_refused_by_what_it_is() {
        let mut generic = function("f", "p", Vec::new());
        generic.type_parameters = 1;
        assert_eq!(
            callee_signature(&generic).unwrap_err(),
            "a call to a generic classpath function"
        );
        let mut constructor = function("f", "p", Vec::new());
        constructor.kind = CallableKind::Constructor;
        assert_eq!(
            callee_signature(&constructor).unwrap_err(),
            "a call to a classpath property or constructor"
        );
    }
}
