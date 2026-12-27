//! Serialized type shapes independent of the file's arena indices.

use super::tree::{
    KlibIrAnnotation, KlibIrArena, KlibIrNullability, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
    KlibIrVariance,
};
use super::KlibIrSymbol;

/// A type in a compiled declaration's signature. Classifier and annotation constructor
/// identities survive re-decoding the declaration into a different arena.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct KlibIrSignatureType(Type);

#[derive(Clone, Debug, Eq, PartialEq)]
enum Type {
    Simple {
        classifier: KlibIrSymbol,
        nullability: KlibIrNullability,
        arguments: Box<[Argument]>,
        annotations: Box<[KlibIrSymbol]>,
    },
    DefinitelyNotNull(Box<KlibIrSignatureType>),
    Dynamic(Box<[KlibIrSymbol]>),
    Error(Box<[KlibIrSymbol]>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Argument {
    Star,
    Type(KlibIrVariance, KlibIrSignatureType),
}

impl KlibIrSignatureType {
    pub(crate) fn read(arena: &KlibIrArena, id: KlibIrTypeId) -> Self {
        Self(match arena.ty(id) {
            KlibIrType::Simple {
                classifier,
                nullability,
                arguments,
                annotations,
                ..
            } => Type::Simple {
                classifier: classifier.clone(),
                nullability: *nullability,
                arguments: arguments
                    .iter()
                    .map(|argument| match argument {
                        KlibIrTypeArgument::Star => Argument::Star,
                        KlibIrTypeArgument::Type { variance, ty } => {
                            Argument::Type(*variance, Self::read(arena, *ty))
                        }
                    })
                    .collect(),
                annotations: annotation_symbols(annotations),
            },
            KlibIrType::DefinitelyNotNull(ty) => {
                Type::DefinitelyNotNull(Box::new(Self::read(arena, *ty)))
            }
            KlibIrType::Dynamic { annotations } => Type::Dynamic(annotation_symbols(annotations)),
            KlibIrType::Error { annotations } => Type::Error(annotation_symbols(annotations)),
        })
    }
}

fn annotation_symbols(annotations: &[KlibIrAnnotation]) -> Box<[KlibIrSymbol]> {
    annotations
        .iter()
        .map(|annotation| annotation.access.symbol.clone())
        .collect()
}
