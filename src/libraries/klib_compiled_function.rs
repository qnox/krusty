//! A provider's authenticated runtime signature for one compiled KLIB callable.

use crate::fir::ResolvedParameterIdentity;
use crate::metadata::klib_ir::signature_type::KlibIrSignatureType;
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrFunction, KlibIrParameter};
use crate::metadata::klib_ir::KlibIrSymbolKind;

/// Types and generated parameter identities frozen while pairing source metadata with compiled IR.
/// These describe the compiled declaration, including a proven rewritten result. Overload
/// selection continues to use source types.
#[derive(Debug, Eq, PartialEq)]
pub struct KlibCompiledFunctionParameters {
    types: Box<[KlibIrSignatureType]>,
    appended_names: Box<[String]>,
    rewritten_parameters: RewrittenParameters,
    result: Option<KlibIrSignatureType>,
}

#[derive(Debug, Eq, PartialEq)]
enum RewrittenParameters {
    None,
    SetterValue,
    Declaration,
}

impl KlibCompiledFunctionParameters {
    pub(crate) fn from_paired_entry(
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        first_appended: usize,
    ) -> Self {
        Self::from_paired_header(
            arena,
            function,
            first_appended,
            RewrittenParameters::Declaration,
            None,
        )
    }

    /// The exact entry gives proof for its result as well as its mangled parameters.
    pub(crate) fn with_result(mut self, result: KlibIrSignatureType) -> Self {
        self.result = Some(result);
        self
    }

    pub(crate) fn from_result_only(
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        result: KlibIrSignatureType,
    ) -> Self {
        Self::from_paired_header(
            arena,
            function,
            function.regular_parameters.len(),
            RewrittenParameters::None,
            Some(result),
        )
    }

    pub(crate) fn from_property_setter(arena: &KlibIrArena, function: &KlibIrFunction) -> Self {
        Self::from_paired_header(
            arena,
            function,
            function.regular_parameters.len(),
            RewrittenParameters::SetterValue,
            None,
        )
    }

    fn from_paired_header(
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        first_appended: usize,
        rewritten_parameters: RewrittenParameters,
        result: Option<KlibIrSignatureType>,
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
            rewritten_parameters,
            result,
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

    pub(crate) fn rewrites_parameter(&self, index: usize) -> bool {
        match self.rewritten_parameters {
            RewrittenParameters::None => false,
            RewrittenParameters::SetterValue => index.checked_add(1) == Some(self.declared_count()),
            RewrittenParameters::Declaration => true,
        }
    }

    pub(crate) fn rewrites_result(&self) -> bool {
        self.result.is_some()
    }

    pub(crate) fn authenticates_result(
        &self,
        arena: &KlibIrArena,
        function: &KlibIrFunction,
    ) -> bool {
        self.result
            .as_ref()
            .is_none_or(|result| *result == KlibIrSignatureType::read(arena, function.return_type))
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
