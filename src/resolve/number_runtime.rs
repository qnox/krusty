//! Declarations selected for the read of an erased generic number.

use crate::ir::number_runtime::{IrNumberRuntime, NumberConversion};
use crate::ir::IrRuntimeFunction;
use crate::symbol_source::SymbolSource;
use crate::types::Ty;

/// The `Number` member conversions this compilation's classpath declares.
pub(super) fn selected(source: &dyn SymbolSource) -> IrNumberRuntime {
    IrNumberRuntime {
        conversions: conversions(source),
    }
}

/// The member conversion of each numeric type: the one member function of `kotlin.Number` with
/// that conversion's name, no parameters and the numeric type as its result.
pub(super) fn conversions(source: &dyn SymbolSource) -> Vec<NumberConversion> {
    [
        (Ty::Byte, "toByte"),
        (Ty::Short, "toShort"),
        (Ty::Int, "toInt"),
        (Ty::Long, "toLong"),
        (Ty::Float, "toFloat"),
        (Ty::Double, "toDouble"),
    ]
    .into_iter()
    .filter_map(|(target, name)| {
        Some(NumberConversion {
            target,
            function: conversion(source, target, name)?,
        })
    })
    .collect()
}

fn conversion(source: &dyn SymbolSource, target: Ty, name: &str) -> Option<IrRuntimeFunction> {
    let classifier = source.classifier(crate::types::wk::number())?;
    let declared = classifier.declared_callables.get(name)?;
    let mut candidates = declared.functions().iter().filter(|function| {
        function.kind == crate::libraries::FnKind::Member
            && function.callable.params.is_empty()
            && function.callable.ret == target
    });
    let (Some(selected), None) = (candidates.next(), candidates.next()) else {
        return None;
    };
    Some(IrRuntimeFunction {
        function: selected.callable.external_identity?,
        parameters: Vec::new(),
        result: selected.callable.ret,
    })
}
