//! The physical value type a compiler plugin gave to a serialized Kotlin property.

use super::{compiled_callback_type, CompiledEntries};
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
    ) -> CompiledPropertyAccessors {
        self.compiled_property(declaration, getter, setter)
            .unwrap_or_default()
    }

    fn compiled_property(
        &self,
        declaration: &KotlinProperty,
        getter: &KlibAccessorIdSignature,
        setter: Option<&KlibAccessorIdSignature>,
    ) -> Option<CompiledPropertyAccessors> {
        let trees = &self.library.as_ref()?.trees;
        let (arena, property) = trees.property_declaring_getter(getter)?;
        let getter = arena.function(property.getter?);
        if !is_accessor_shape(declaration, getter, 0) {
            return None;
        }
        let value_type = compiled_callback_type(&declaration.ty, arena, getter.return_type)?;
        if property
            .backing_field
            .as_ref()
            .is_some_and(|field| KlibIrSignatureType::read(arena, field.ty) != value_type)
        {
            return None;
        }
        let setter = match (setter, property.setter) {
            (None, None) => None,
            (Some(identity), Some(function)) => {
                let function = arena.function(function);
                let [value] = function.regular_parameters.as_slice() else {
                    return None;
                };
                if !is_accessor_shape(declaration, function, 1)
                    || function.base.symbol.signature != KlibIrSignature::Accessor(identity.clone())
                    || KlibIrSignatureType::read(arena, value.ty) != value_type
                {
                    return None;
                }
                Some(Arc::new(
                    KlibCompiledFunctionParameters::from_property_setter(arena, function),
                ))
            }
            _ => return None,
        };
        Some(CompiledPropertyAccessors {
            getter: Some(Arc::new(KlibCompiledFunctionParameters::from_result_only(
                arena, getter, value_type,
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
