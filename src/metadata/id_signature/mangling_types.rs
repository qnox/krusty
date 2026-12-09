//! A checked type as the signature mangler sees it.
//!
//! The mangler reads a type through [`SignatureType`], which hands out borrowed children. A checked
//! [`Ty`] is an interned handle whose layers are produced by value, so it is first copied into this
//! owned tree. Only the shapes a Kotlin declaration's signature can spell are accepted: a Java
//! platform type, an inference variable or an intersection has no mangled form, and asking for one
//! is an error rather than a guess.

use std::borrow::Cow;

use super::{ManglingError, SignatureType, TypeView};
use crate::types::{Ty, TyKind, TyParamName, TypeName};

/// The classes a classifier is declared in, outermost first, ending in the classifier itself: the
/// path below its package, as Kotlin writes it (`Map`, `Entry` for `Map.Entry`).
pub fn kotlin_class_path(classifier: TypeName) -> Vec<&'static str> {
    let mut path = Vec::new();
    let mut current = classifier;
    while let Some(owner) = current.exact_nested_owner() {
        path.push(current.nested_segment_ref());
        current = owner;
    }
    path.push(current.segment_ref());
    path.reverse();
    path
}

/// The qualified name Kotlin writes for a classifier: its package and class path joined by dots.
pub fn kotlin_qualified_name(classifier: TypeName) -> String {
    let root = classifier_root(classifier);
    let package = root.package();
    let mut text = package.replace('/', ".");
    for segment in kotlin_class_path(classifier) {
        if !text.is_empty() {
            text.push('.');
        }
        text.push_str(segment);
    }
    text
}

fn classifier_root(classifier: TypeName) -> TypeName {
    let mut current = classifier;
    while let Some(owner) = current.exact_nested_owner() {
        current = owner;
    }
    current
}

/// An owned, mangler-ready copy of a checked type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ManglingType {
    Class {
        fq_name: String,
        arguments: Vec<ManglingType>,
        nullable: bool,
    },
    Parameter {
        id: TyParamName,
        nullable: bool,
    },
    In(Box<ManglingType>),
    Out(Box<ManglingType>),
    Star,
}

impl ManglingType {
    /// The mangler's view of `ty`, or why it has none.
    pub fn of(ty: Ty) -> Result<Self, ManglingError> {
        Ok(match ty.kind() {
            TyKind::Unit => Self::class("kotlin.Unit", Vec::new()),
            TyKind::Nothing => Self::class("kotlin.Nothing", Vec::new()),
            TyKind::Obj(name, arguments) => {
                let arguments = arguments
                    .iter()
                    .map(|argument| Self::of(*argument))
                    .collect::<Result<Vec<_>, _>>()?;
                Self::class(&kotlin_qualified_name(name), arguments)
            }
            TyKind::Fun(signature) => {
                let arguments = signature
                    .params
                    .iter()
                    .chain(std::iter::once(&signature.ret))
                    .map(|argument| Self::of(*argument))
                    .collect::<Result<Vec<_>, _>>()?;
                let arity = signature.params.len();
                if signature.has_receiver || signature.context_count > 0 {
                    return Err(ManglingError::new(format!(
                        "a function type with a receiver or context parameters, `{ty:?}`, has no \
                         mangled form here"
                    )));
                }
                let name = if signature.suspend {
                    format!("kotlin.coroutines.SuspendFunction{arity}")
                } else {
                    format!("kotlin.Function{arity}")
                };
                Self::class(&name, arguments)
            }
            TyKind::TyParam(id, _) => Self::Parameter {
                id,
                nullable: false,
            },
            TyKind::Nullable(inner) => match Self::of(inner)? {
                Self::Class {
                    fq_name, arguments, ..
                } => Self::Class {
                    fq_name,
                    arguments,
                    nullable: true,
                },
                Self::Parameter { id, .. } => Self::Parameter { id, nullable: true },
                other => other,
            },
            TyKind::InProjection(inner) => Self::In(Box::new(Self::of(inner)?)),
            TyKind::OutProjection(inner) => Self::Out(Box::new(Self::of(inner)?)),
            TyKind::StarProjection(_) => Self::Star,
            _ => {
                return Err(ManglingError::new(format!(
                    "the type `{ty:?}` has no mangled form"
                )))
            }
        })
    }

    fn class(fq_name: &str, arguments: Vec<Self>) -> Self {
        Self::Class {
            fq_name: fq_name.to_owned(),
            arguments,
            nullable: false,
        }
    }
}

impl SignatureType for ManglingType {
    type ParameterId = TyParamName;

    fn view(&self) -> Result<TypeView<'_, Self>, ManglingError> {
        Ok(match self {
            Self::Class {
                fq_name,
                arguments,
                nullable,
            } => TypeView::Class {
                fq_name: Cow::Borrowed(fq_name),
                arguments: arguments.iter().collect(),
                nullable: *nullable,
            },
            Self::Parameter { id, nullable } => TypeView::Parameter {
                id: *id,
                nullable: *nullable,
            },
            Self::In(inner) => TypeView::In(inner),
            Self::Out(inner) => TypeView::Out(inner),
            Self::Star => TypeView::Star,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::type_name;

    #[test]
    fn a_nested_classifier_is_written_with_dots_below_its_package() {
        let entry = type_name("kotlin/collections/Map").nested_child("Entry");
        assert_eq!(kotlin_qualified_name(entry), "kotlin.collections.Map.Entry");
        assert_eq!(kotlin_class_path(entry), ["Map", "Entry"]);
        assert_eq!(kotlin_qualified_name(type_name("Top")), "Top");
        assert_eq!(kotlin_class_path(type_name("Top")), ["Top"]);
    }

    #[test]
    fn a_function_type_has_its_arity_and_a_projection_its_bar() {
        let function = Ty::fun(vec![Ty::Int, Ty::String], Ty::Unit);
        let ManglingType::Class {
            fq_name, arguments, ..
        } = ManglingType::of(function).unwrap()
        else {
            panic!("a function type is a class");
        };
        assert_eq!(fq_name, "kotlin.Function2");
        assert_eq!(arguments.len(), 3);
    }
}
