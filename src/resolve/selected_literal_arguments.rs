//! The argument types a selected call applies its declaration to.
//!
//! An integer literal the selection adapted to its parameter (`500` as the `Long` that another
//! parameter's bound gives `A`) has that parameter's type, not its natural `Int`. The declared
//! result is then specialized from the same evidence the selection used.

use crate::fir::{DeclarationId, ResolvedSigCallArgument};
use crate::libraries::FunctionInfo;
use crate::symbol_resolver::CallArgKind;
use crate::types::Ty;

/// `slots` paired with the selected declaration's mapped argument types under separate mappings
/// (or `fallback`), retyped for any adapted integer literals.
pub(crate) fn separate_with_slots(
    slots: Box<[Option<u32>]>,
    separate_types: Option<Vec<Vec<Ty>>>,
    candidates: &[FunctionInfo],
    selected: Option<DeclarationId>,
    fallback: &[Ty],
    arguments: &[ResolvedSigCallArgument<'_>],
    parameters: &[Ty],
) -> (Box<[Option<u32>]>, Vec<Ty>) {
    let types = separate_types
        .and_then(|separate| {
            candidates
                .iter()
                .zip(separate)
                .find(|(candidate, _)| candidate.stable_declaration == selected)
                .map(|(_, types)| types)
        })
        .unwrap_or_else(|| fallback.to_vec());
    with_slots(slots, types, arguments, parameters)
}

/// `slots` paired with `types` retyped to the selected parameters they adapt to.
pub(crate) fn with_slots(
    slots: Box<[Option<u32>]>,
    types: Vec<Ty>,
    arguments: &[ResolvedSigCallArgument<'_>],
    parameters: &[Ty],
) -> (Box<[Option<u32>]>, Vec<Ty>) {
    let types = as_selected(types, arguments, &slots, parameters);
    (slots, types)
}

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

/// Positional `kinds` with each literal argument carrying the type the selection adapted it to.
pub(crate) fn adapt_positional_kinds(
    kinds: &[CallArgKind],
    arguments: &[ResolvedSigCallArgument<'_>],
    types: &[Ty],
    trailing_lambda: bool,
) -> Option<Vec<CallArgKind>> {
    (!trailing_lambda && arguments.iter().all(|argument| argument.name.is_none())).then(|| {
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
    })
}
