//! The argument types a selected call applies its declaration to.
//!
//! An integer literal the selection adapted to its parameter (`500` as the `Long` that another
//! parameter's bound gives `A`) has that parameter's type, not its natural `Int`. The declared
//! result is then specialized from the same evidence the selection used.

use crate::fir::ResolvedSigCallArgument;
use crate::symbol_resolver::CallArgKind;
use crate::types::Ty;

/// `types` with each literal argument retyped to the selected parameter it adapts to. `slots`
/// holds each argument's parameter and `parameters` the selected call's instantiated parameters.
pub(crate) fn as_selected(
    mut types: Vec<Ty>,
    arguments: &[ResolvedSigCallArgument<'_>],
    slots: &[Option<u32>],
    parameters: &[Ty],
) -> Vec<Ty> {
    for ((ty, literal), slot) in types.iter_mut().zip(arguments).zip(slots) {
        let target = slot.and_then(|slot| parameters.get(slot as usize));
        let Some((constant, &target)) = literal.integer_literal.zip(target) else {
            continue;
        };
        if CallArgKind::integer_constant(*ty, constant).adapts_integer_literal_to(target.non_null())
        {
            *ty = target.non_null();
        }
    }
    types
}

/// `kinds` with each literal argument carrying the type the selection adapted it to.
pub(crate) fn kinds_as_selected(
    kinds: &[CallArgKind],
    arguments: &[ResolvedSigCallArgument<'_>],
    types: &[Ty],
) -> Vec<CallArgKind> {
    kinds
        .iter()
        .zip(arguments)
        .zip(types)
        .map(|((kind, argument), &ty)| match argument.integer_literal {
            Some(constant) if kind.is_integer_literal() => {
                CallArgKind::integer_constant(ty, constant)
            }
            _ => kind.clone(),
        })
        .collect()
}
