//! The public KLIB signature of a function the plugin's module declares.
//!
//! A module function is a declaration of the module being compiled, so no classpath metadata
//! describes it: its signature is the one kotlinc mangles from the declaration the plugin returns,
//! which the shared body lowering joins to the module's own provider declaration by identity.

use std::borrow::Cow;

use krusty_plugin_api::ir::{
    ClassName, Classifier, FunctionIr, TypeArgument, TypeIdentity, Visibility,
};

use crate::metadata::id_signature::{
    callable_signature, CallableShape, DeclarationContainer, KlibPublicIdSignature, ManglingError,
    Placement, SignatureType, TypeView,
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
    /// No type parameter reaches the mangler: a module function declares none.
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
    // A type's annotations are not part of a mangled signature: kotlinc's mangler ignores them.
    let Classifier::Class { class, arguments } = &identity.classifier else {
        return Err("a parameter that is a type parameter".to_string());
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

/// The public signature the top-level function `function` of `package` has as a KLIB declaration.
/// The plugin IR declares no type parameter, context or extension receiver for a module function.
/// A private function has none: two files may each declare one of the same name, so it is a
/// file-local declaration its caller numbers.
pub fn module_function_signature(
    package: &str,
    function: &FunctionIr,
) -> Result<KlibPublicIdSignature, String> {
    if function.visibility == Visibility::Private {
        return Err(format!(
            "the private function {}, which is file-local and has no public signature",
            function.name
        ));
    }
    let package: Vec<String> = package
        .split('.')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    let parameters = function
        .parameters
        .iter()
        .map(|parameter| mangled_type(&parameter.ty))
        .collect::<Result<Vec<_>, _>>()?;
    let shape = CallableShape {
        name: &function.name,
        contexts: Vec::new(),
        receiver: None,
        params: parameters.iter().collect(),
        vararg: None,
        type_parameters: Vec::new(),
        expect: false,
        placement: Placement::Ordinary,
    };
    let container = DeclarationContainer {
        package: &package,
        classes: &[],
        native_interop_library: false,
    };
    callable_signature(container, &shape).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty_plugin_api::ir::{BodyIr, Modality, ParameterIr, Span};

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

    #[test]
    fn a_module_function_has_the_signature_kotlinc_mangles_for_the_same_source_declaration() {
        let span = Span { start: 0, end: 1 };
        let function = FunctionIr {
            span,
            name: "check".to_string(),
            visibility: Visibility::Public,
            modality: Modality::Final,
            is_operator: false,
            is_infix: false,
            generated_by: None,
            parameters: vec![ParameterIr {
                span,
                name: "ok".to_string(),
                ty: class("kotlin", "Boolean"),
                annotations: Vec::new(),
                default: None,
            }],
            return_type: class("kotlin", "Unit"),
            annotations: Vec::new(),
            body: Some(BodyIr {
                span,
                statements: Vec::new(),
            }),
        };
        let signature = module_function_signature("app.core", &function).unwrap();
        assert_eq!(signature.package().segments(), ["app", "core"]);
        assert_eq!(signature.declaration().segments(), ["check"]);
        assert_eq!(
            signature.member_id(),
            Some(crate::metadata::id_signature::mangled_id(
                "check(kotlin.Boolean){}"
            ))
        );
    }

    #[test]
    fn a_private_function_has_no_public_signature() {
        let span = Span { start: 0, end: 1 };
        let function = FunctionIr {
            span,
            name: "helper".to_string(),
            visibility: Visibility::Private,
            modality: Modality::Final,
            is_operator: false,
            is_infix: false,
            generated_by: None,
            parameters: Vec::new(),
            return_type: class("kotlin", "Unit"),
            annotations: Vec::new(),
            body: Some(BodyIr {
                span,
                statements: Vec::new(),
            }),
        };
        assert_eq!(
            module_function_signature("app.core", &function).unwrap_err(),
            "the private function helper, which is file-local and has no public signature"
        );
    }

    #[test]
    fn an_annotated_parameter_type_is_mangled_without_its_annotations() {
        let span = Span { start: 0, end: 1 };
        let mut annotated = class("kotlin", "String");
        annotated.annotations = vec![ClassName {
            package: "app".to_string(),
            classes: vec!["Tagged".to_string()],
        }];
        let function = FunctionIr {
            span,
            name: "take".to_string(),
            visibility: Visibility::Public,
            modality: Modality::Final,
            is_operator: false,
            is_infix: false,
            generated_by: None,
            parameters: vec![ParameterIr {
                span,
                name: "text".to_string(),
                ty: annotated,
                annotations: Vec::new(),
                default: None,
            }],
            return_type: class("kotlin", "Unit"),
            annotations: Vec::new(),
            body: Some(BodyIr {
                span,
                statements: Vec::new(),
            }),
        };
        assert_eq!(
            module_function_signature("app.core", &function)
                .unwrap()
                .member_id(),
            Some(crate::metadata::id_signature::mangled_id(
                "take(kotlin.String){}"
            ))
        );
    }
}
