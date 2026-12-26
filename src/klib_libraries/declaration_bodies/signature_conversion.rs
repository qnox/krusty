//! Converting between the two spellings of a declaration signature: the serialized one and the
//! library inventory's.

use crate::libraries::KlibDeclarationSignature;
use crate::metadata::klib_ir::KlibIrSignature;

pub(in crate::klib_libraries) fn ir_signature(
    declaration: &KlibDeclarationSignature,
) -> KlibIrSignature {
    match declaration {
        KlibDeclarationSignature::Public(signature) => KlibIrSignature::Public(signature.clone()),
        KlibDeclarationSignature::Accessor(signature) => {
            KlibIrSignature::Accessor(signature.clone())
        }
        &KlibDeclarationSignature::FileLocal { file, slot } => {
            KlibIrSignature::FileLocal { file, slot }
        }
    }
}

pub(super) fn declaration_signature(
    signature: &KlibIrSignature,
) -> Option<KlibDeclarationSignature> {
    match signature {
        KlibIrSignature::Public(signature) => {
            Some(KlibDeclarationSignature::Public(signature.clone()))
        }
        KlibIrSignature::Accessor(signature) => {
            Some(KlibDeclarationSignature::Accessor(signature.clone()))
        }
        &KlibIrSignature::FileLocal { file, slot } => {
            Some(KlibDeclarationSignature::FileLocal { file, slot })
        }
        KlibIrSignature::TypeParameter { .. } => None,
    }
}
