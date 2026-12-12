//! A type the signature mangler reads, owned independently of the representation it came from.
//!
//! A declaration a compiler plugin transformed before its library serialized it is mangled from a
//! type list no single representation holds: the source types of its metadata, widened where the
//! plugin widened them, followed by the parameters it appended. This tree is that list's type.

use std::borrow::Cow;

use super::mangling::{ManglingError, SignatureType, TypeView};

/// A type, as the mangler sees one level at a time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignatureTree<I> {
    Class {
        /// Package and class names joined with `.`.
        fq_name: String,
        arguments: Vec<SignatureTree<I>>,
        nullable: bool,
    },
    Parameter {
        id: I,
        nullable: bool,
    },
    Dynamic,
    In(Box<SignatureTree<I>>),
    Out(Box<SignatureTree<I>>),
    Star,
}

impl<I: Copy + Eq + std::fmt::Debug> SignatureTree<I> {
    /// `ty` as the mangler sees it, level by level.
    pub fn of<T: SignatureType<ParameterId = I>>(ty: &T) -> Result<Self, ManglingError> {
        Ok(match ty.view()? {
            TypeView::Class {
                fq_name,
                arguments,
                nullable,
            } => Self::Class {
                fq_name: fq_name.into_owned(),
                arguments: arguments
                    .into_iter()
                    .map(Self::of)
                    .collect::<Result<_, _>>()?,
                nullable,
            },
            TypeView::Parameter { id, nullable } => Self::Parameter { id, nullable },
            TypeView::Dynamic => Self::Dynamic,
            TypeView::In(inner) => Self::In(Box::new(Self::of(inner)?)),
            TypeView::Out(inner) => Self::Out(Box::new(Self::of(inner)?)),
            TypeView::Star => Self::Star,
        })
    }
}

impl<I: Copy + Eq + std::fmt::Debug> SignatureType for SignatureTree<I> {
    type ParameterId = I;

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
            Self::Dynamic => TypeView::Dynamic,
            Self::In(inner) => TypeView::In(inner),
            Self::Out(inner) => TypeView::Out(inner),
            Self::Star => TypeView::Star,
        })
    }
}
