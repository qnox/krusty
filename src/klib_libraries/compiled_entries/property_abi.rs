//! The physical value type a compiler plugin gave to a serialized Kotlin property.

use super::{
    compiled_callback_type, has_callback_type_annotations, CompiledEntries, DeclaredFormals,
};
use crate::libraries::KlibCompiledFunctionParameters;
use crate::metadata::id_signature::{
    compiled_property_setter_signature, KlibAccessorIdSignature, MetadataContainer,
};
use crate::metadata::klib_ir::signature_type::KlibIrSignatureType;
use crate::metadata::klib_ir::tree::KlibIrFunction;
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::metadata::semantic::KotlinProperty;
use std::sync::Arc;

pub(in super::super) struct CompiledPropertyAccessors {
    pub(in super::super) getter: Arc<KlibCompiledFunctionParameters>,
    pub(in super::super) setter: Option<CompiledPropertySetter>,
}

pub(in super::super) struct CompiledPropertySetter {
    pub(in super::super) signature: KlibAccessorIdSignature,
    pub(in super::super) parameters: Arc<KlibCompiledFunctionParameters>,
}

impl CompiledEntries {
    pub(in super::super) fn pair_property(
        &self,
        container: MetadataContainer<'_>,
        declaration: &KotlinProperty,
        getter: &KlibAccessorIdSignature,
    ) -> Result<Option<CompiledPropertyAccessors>, &'static str> {
        if !has_callback_type_annotations(&declaration.ty) {
            return Ok(None);
        }
        let Some(library) = &self.library else {
            return Ok(None);
        };
        let getter_signature = KlibIrSignature::Accessor(getter.clone());
        let Some((arena, function)) = library.trees.function(&getter_signature) else {
            return Ok(None);
        };
        let Some(value_type) = compiled_callback_type(
            &declaration.ty,
            arena,
            function.return_type,
            &DeclaredFormals::of_class_member(container),
        ) else {
            return Ok(None);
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
            .is_some_and(|field| KlibIrSignatureType::read(arena, field.ty) != value_type.raw)
        {
            return Err("the transformed property backing field has a different type from its getter result");
        }
        let setter = match (declaration.is_var, property.setter) {
            (false, None) => None,
            (true, Some(function)) => {
                let function = arena.function(function);
                let [value] = function.regular_parameters.as_slice() else {
                    return Err("the transformed property setter does not take one value");
                };
                if !is_accessor_shape(declaration, function, 1) {
                    return Err(
                        "the transformed property setter disagrees with its declared shape",
                    );
                }
                if KlibIrSignatureType::read(arena, value.ty) != value_type.raw {
                    return Err("the transformed property setter has a different value type from its getter result");
                }
                let signature =
                    compiled_property_setter_signature(container, declaration, &value_type.mangled)
                        .map_err(|_| "the transformed property setter cannot be signed")?;
                if function.base.symbol.signature != KlibIrSignature::Accessor(signature.clone()) {
                    return Err(
                        "the transformed property setter disagrees with its compiled identity",
                    );
                }
                Some(CompiledPropertySetter {
                    signature,
                    parameters: Arc::new(KlibCompiledFunctionParameters::from_property_setter(
                        arena, function,
                    )),
                })
            }
            _ => {
                return Err(
                    "the transformed property's serialized and declared setter slots disagree",
                )
            }
        };
        Ok(Some(CompiledPropertyAccessors {
            getter: Arc::new(KlibCompiledFunctionParameters::from_result_only(
                arena,
                function,
                value_type.raw,
            )),
            setter,
        }))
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
