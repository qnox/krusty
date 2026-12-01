//! Declarations selected for counted-loop and range-membership realization.

use crate::ir::{IrRangeRuntime, IrRuntimeFunction};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{type_name, Ty};

/// The orderings range realization may need for this compilation.
pub(super) fn selected(source: &dyn SymbolSource) -> IrRangeRuntime {
    IrRangeRuntime {
        uint_compare: unsigned_compare(source, Ty::UInt),
        ulong_compare: unsigned_compare(source, Ty::ULong),
        comparable_compare_to: comparable_compare_to(source),
    }
}

/// The member `kotlin.Comparable.compareTo(other: T): Int` kotlinc's `RangeContainsLowering`
/// calls for a `ComparableRangeInfo` header: the one member function of `Comparable` with that
/// name, one value parameter and an `Int` result.
pub(super) fn comparable_compare_to(source: &dyn SymbolSource) -> Option<IrRuntimeFunction> {
    let comparable = source.classifier(crate::types::wk::comparable())?;
    let declared = comparable.declared_callables.get("compareTo")?;
    let mut candidates = declared.functions().iter().filter(|function| {
        function.kind == crate::libraries::FnKind::Member
            && function.callable.params.len() == 1
            && function.callable.ret == Ty::Int
    });
    let (Some(selected), None) = (candidates.next(), candidates.next()) else {
        return None;
    };
    Some(IrRuntimeFunction {
        function: selected.callable.external_identity?,
        parameters: selected.callable.params.clone(),
        result: selected.callable.ret,
    })
}

/// The stdlib's `kotlin.uintCompare(Int, Int): Int` or `kotlin.ulongCompare(Long, Long): Int`,
/// which orders two values of the unsigned `element` by the carrier its value class declares. The
/// one selection counted loops and range membership both call, by the declaration's exact
/// signature; a second declaration with that signature leaves it unselected rather than letting
/// candidate order decide.
pub(super) fn unsigned_compare(
    source: &dyn SymbolSource,
    element: Ty,
) -> Option<IrRuntimeFunction> {
    let name = match element {
        Ty::UInt => "uintCompare",
        Ty::ULong => "ulongCompare",
        _ => return None,
    };
    let carrier = source
        .classifier(element.kotlin_class_internal()?)?
        .value_underlying?;
    let symbols = source.symbols(SymbolNamespace::Package(type_name("kotlin")), name);
    let mut candidates = symbols.callables.functions().iter().filter(|function| {
        function.callable.params == [carrier, carrier] && function.callable.ret == Ty::Int
    });
    let (Some(selected), None) = (candidates.next(), candidates.next()) else {
        return None;
    };
    Some(IrRuntimeFunction {
        function: selected.callable.external_identity?,
        parameters: selected.callable.params.clone(),
        result: selected.callable.ret,
    })
}
