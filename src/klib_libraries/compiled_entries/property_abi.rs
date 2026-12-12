//! The physical value type a compiler plugin gave to a serialized Kotlin property.

use super::{compiled_callback_type, has_callback_type_annotations, CompiledEntries};
use crate::libraries::KlibCompiledFunctionParameters;
use crate::metadata::id_signature::KlibAccessorIdSignature;
use crate::metadata::klib_ir::signature_type::KlibIrSignatureType;
use crate::metadata::klib_ir::tree::KlibIrFunction;
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::metadata::semantic::KotlinProperty;
use std::sync::Arc;

#[derive(Clone, Default)]
pub(in crate::klib_libraries) struct CompiledPropertyAccessors {
    pub(in crate::klib_libraries) getter: Option<Arc<KlibCompiledFunctionParameters>>,
    pub(in crate::klib_libraries) setter: Option<Arc<KlibCompiledFunctionParameters>>,
}

impl CompiledEntries {
    pub(in crate::klib_libraries) fn pair_property(
        &self,
        declaration: &KotlinProperty,
        getter: &KlibAccessorIdSignature,
        setter: Option<&KlibAccessorIdSignature>,
    ) -> Result<CompiledPropertyAccessors, &'static str> {
        if !has_callback_type_annotations(&declaration.ty) {
            return Ok(CompiledPropertyAccessors::default());
        }
        let Some(library) = &self.library else {
            return Ok(CompiledPropertyAccessors::default());
        };
        let getter_signature = KlibIrSignature::Accessor(getter.clone());
        let Some((arena, function)) = library.trees.function(&getter_signature) else {
            return Ok(CompiledPropertyAccessors::default());
        };
        let Some(value_type) = compiled_callback_type(&declaration.ty, arena, function.return_type)
        else {
            return Ok(CompiledPropertyAccessors::default());
        };
        let (property_arena, property) = library
            .trees
            .property_declaring_getter(getter)
            .ok_or("the transformed getter has no exact serialized property group")?;
        if !std::ptr::eq(arena, property_arena) || !is_accessor_shape(declaration, function, 0) {
            return Err("the transformed getter disagrees with its declared property shape");
        }
        if property
            .backing_field
            .as_ref()
            .is_some_and(|field| KlibIrSignatureType::read(arena, field.ty) != value_type)
        {
            return Err("the transformed property backing field has a different type from its getter result");
        }
        let setter = match (setter, property.setter) {
            (None, None) => None,
            (Some(identity), Some(function)) => {
                let function = arena.function(function);
                let [value] = function.regular_parameters.as_slice() else {
                    return Err("the transformed property setter does not take one value");
                };
                if !is_accessor_shape(declaration, function, 1)
                    || function.base.symbol.signature != KlibIrSignature::Accessor(identity.clone())
                {
                    return Err("the transformed property setter disagrees with its declared identity or shape");
                }
                if KlibIrSignatureType::read(arena, value.ty) != value_type {
                    return Err("the transformed property setter has a different value type from its getter result");
                }
                Some(Arc::new(
                    KlibCompiledFunctionParameters::from_property_setter(arena, function),
                ))
            }
            _ => {
                return Err(
                    "the transformed property's serialized and declared setter slots disagree",
                )
            }
        };
        Ok(CompiledPropertyAccessors {
            getter: Some(Arc::new(KlibCompiledFunctionParameters::from_result_only(
                arena, function, value_type,
            ))),
            setter,
        })
    }
}

fn is_accessor_shape(declared: &KotlinProperty, accessor: &KlibIrFunction, values: usize) -> bool {
    accessor.base.symbol.kind == KlibIrSymbolKind::Function
        && !accessor.constructor
        && accessor.context_parameters.len() == declared.context_count
        && accessor.extension_receiver.is_some() == declared.receiver.is_some()
        && accessor.regular_parameters.len() == values
}

#[cfg(test)]
mod tests;
