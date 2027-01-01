//! Declarations selected for counted-loop and range-membership realization.

use crate::ir::{IrRangeBounds, IrRangeRuntime, IrRuntimeFunction, IrRuntimeProperty};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{type_name, Ty};

/// The orderings range realization may need for this compilation.
pub(super) fn selected(source: &dyn SymbolSource) -> IrRangeRuntime {
    IrRangeRuntime {
        uint_compare: unsigned_compare(source, Ty::UInt),
        ulong_compare: unsigned_compare(source, Ty::ULong),
        comparable_compare_to: comparable_compare_to(source),
        collection_size: int_member_property(
            source,
            crate::types::wk::collection(),
            crate::types::wk::SIZE,
        ),
        char_sequence_length: int_member_property(
            source,
            crate::types::wk::char_sequence(),
            crate::types::wk::CHAR_SEQUENCE_LENGTH,
        ),
        unsigned_array_sizes: [Ty::UByte, Ty::UShort, Ty::UInt, Ty::ULong]
            .into_iter()
            .filter_map(|element| {
                let class = Ty::array(element).obj_internal()?;
                Some((
                    class,
                    int_member_property(source, class, crate::types::wk::SIZE)?,
                ))
            })
            .collect(),
        unsigned_widenings: unsigned_widenings(source),
        range_bounds: range_bounds(source),
    }
}

/// The `first` and `last` members of each stdlib range class, declared by the progression it
/// extends.
pub(super) fn range_bounds(
    source: &dyn SymbolSource,
) -> Vec<(crate::types::TypeName, IrRangeBounds)> {
    [
        (
            "kotlin/ranges/IntRange",
            "kotlin/ranges/IntProgression",
            Ty::Int,
        ),
        (
            "kotlin/ranges/LongRange",
            "kotlin/ranges/LongProgression",
            Ty::Long,
        ),
        (
            "kotlin/ranges/CharRange",
            "kotlin/ranges/CharProgression",
            Ty::Char,
        ),
        (
            "kotlin/ranges/UIntRange",
            "kotlin/ranges/UIntProgression",
            Ty::UInt,
        ),
        (
            "kotlin/ranges/ULongRange",
            "kotlin/ranges/ULongProgression",
            Ty::ULong,
        ),
    ]
    .into_iter()
    .filter_map(|(range, progression, element)| {
        let progression = type_name(progression);
        Some((
            type_name(range),
            IrRangeBounds {
                first: member_property(source, progression, "first", element)?,
                last: member_property(source, progression, "last", element)?,
            },
        ))
    })
    .collect()
}

/// The member conversions a membership widens a narrower unsigned operand with.
pub(crate) fn unsigned_widenings(source: &dyn SymbolSource) -> Vec<crate::ir::UnsignedWidening> {
    [
        (Ty::UByte, Ty::Int),
        (Ty::UByte, Ty::UInt),
        (Ty::UByte, Ty::ULong),
        (Ty::UShort, Ty::Int),
        (Ty::UShort, Ty::UInt),
        (Ty::UShort, Ty::ULong),
        (Ty::UInt, Ty::ULong),
    ]
    .into_iter()
    .filter_map(|(from, to)| {
        Some(crate::ir::UnsignedWidening {
            from,
            to,
            function: unsigned_widening(source, from, to)?,
        })
    })
    .collect()
}

/// The member `from.toInt()`/`from.toUInt()`/`from.toULong()` that converts the unsigned `from` to
/// `to`: the one member function of its class with that name, no parameters and `to` as its result.
fn unsigned_widening(source: &dyn SymbolSource, from: Ty, to: Ty) -> Option<IrRuntimeFunction> {
    let name = match to {
        Ty::Int => "toInt",
        Ty::UInt => "toUInt",
        Ty::ULong => "toULong",
        _ => return None,
    };
    let classifier = source.classifier(from.kotlin_class_internal()?)?;
    let declared = classifier.declared_callables.get(name)?;
    let mut candidates = declared.functions().iter().filter(|function| {
        function.kind == crate::libraries::FnKind::Member
            && function.callable.params.is_empty()
            && function.callable.ret == to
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

/// The member property `class.name: Int` kotlinc's `IndicesHandler` bounds an `indices` range
/// with (`Collection.size`, `CharSequence.length`): the one member property of `class` with that
/// name and an `Int` type.
fn int_member_property(
    source: &dyn SymbolSource,
    class: crate::types::TypeName,
    name: &str,
) -> Option<IrRuntimeProperty> {
    member_property(source, class, name, Ty::Int)
}

fn member_property(
    source: &dyn SymbolSource,
    class: crate::types::TypeName,
    name: &str,
    ty: Ty,
) -> Option<IrRuntimeProperty> {
    let classifier = source.classifier(class)?;
    let declared = classifier.declared_callables.get(name)?;
    let mut candidates = declared.properties().iter().filter(|property| {
        property.kind == crate::libraries::PropKind::Member && property.ty == ty
    });
    let (Some(selected), None) = (candidates.next(), candidates.next()) else {
        return None;
    };
    Some(IrRuntimeProperty {
        property: selected.getter.external_property_identity?,
        ty: selected.ty,
    })
}

/// The member `kotlin.Comparable.compareTo(other: T): Int` kotlinc's `RangeContainsLowering`
/// calls for a `ComparableRangeInfo` header: the one member function of `Comparable` with that
/// name, one value parameter and an `Int` result.
pub(crate) fn comparable_compare_to(source: &dyn SymbolSource) -> Option<IrRuntimeFunction> {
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
        parameters: selected.callable.params.to_vec(),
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
        function.callable.params == vec![carrier, carrier] && function.callable.ret == Ty::Int
    });
    let (Some(selected), None) = (candidates.next(), candidates.next()) else {
        return None;
    };
    Some(IrRuntimeFunction {
        function: selected.callable.external_identity?,
        parameters: selected.callable.params.to_vec(),
        result: selected.callable.ret,
    })
}
