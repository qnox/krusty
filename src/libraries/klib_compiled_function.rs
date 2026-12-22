//! A provider's authenticated parameter list for one compiled KLIB function.

use crate::fir::ResolvedParameterIdentity;
use crate::metadata::klib_ir::signature_type::KlibIrSignatureType;
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrFunction, KlibIrParameter};
use crate::metadata::klib_ir::KlibIrSymbolKind;

/// Types and generated parameter identities frozen while pairing source metadata with compiled IR.
/// These describe the compiled declaration, while overload selection continues to use source types.
#[derive(Debug, Eq, PartialEq)]
pub struct KlibCompiledFunctionParameters {
    types: Box<[KlibIrSignatureType]>,
    appended_names: Box<[String]>,
}

impl KlibCompiledFunctionParameters {
    pub(crate) fn from_paired_entry(
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        first_appended: usize,
    ) -> Self {
        let types = function
            .context_parameters
            .iter()
            .chain(&function.extension_receiver)
            .chain(&function.regular_parameters)
            .map(|parameter| KlibIrSignatureType::read(arena, parameter.ty))
            .collect();
        let appended_names = function.regular_parameters[first_appended..]
            .iter()
            .map(|parameter| parameter.name.clone())
            .collect();
        Self {
            types,
            appended_names,
        }
    }

    pub(crate) fn authenticates<'a>(
        &self,
        arena: &KlibIrArena,
        parameters: impl ExactSizeIterator<Item = &'a KlibIrParameter>,
    ) -> bool {
        if self.types.len() != parameters.len() {
            return false;
        }
        let declared_count = self.declared_count();
        parameters
            .zip(&self.types)
            .enumerate()
            .all(|(index, (parameter, ty))| {
                KlibIrSignatureType::read(arena, parameter.ty) == *ty
                    && (index < declared_count
                        || (parameter.base.symbol.kind == KlibIrSymbolKind::ValueParameter
                            && parameter.name == self.appended_names[index - declared_count]))
            })
    }

    pub(crate) fn declared_count(&self) -> usize {
        self.types.len() - self.appended_names.len()
    }

    pub(crate) fn appended_count(&self) -> usize {
        self.appended_names.len()
    }

    pub(crate) fn appended_identities(
        &self,
    ) -> impl Iterator<Item = ResolvedParameterIdentity> + '_ {
        self.appended_names
            .iter()
            .map(|name| ResolvedParameterIdentity::ProducerValue(name.as_str().into()))
    }
}
