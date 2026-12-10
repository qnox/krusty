//! The value parameter a positional call argument fills, where a vararg takes a run of them, and
//! the inference constraints the arguments of a call place on its declaration's parameters.

use super::CallArgKind;
use crate::libraries::GenericSig;
use crate::symbol_source::SymbolSource;
use crate::types::Ty;

/// The value parameter (context parameters excluded) that positional argument `argument_index` of
/// `argument_count` fills in a declaration of `value_count` value parameters whose vararg is
/// `vararg`. The arguments after the vararg's elements fill the parameters declared after it
/// (`vararg keys, calculation`), counted from the end; the rest of the run are its elements.
/// `None` when the argument fills no parameter.
pub(crate) fn value_parameter_of_argument(
    vararg: Option<usize>,
    value_count: usize,
    argument_count: usize,
    argument_index: usize,
) -> Option<usize> {
    match vararg {
        Some(vararg) if argument_index >= vararg => {
            let from_end = argument_count.saturating_sub(argument_index);
            let trailing = value_count.saturating_sub(vararg + 1);
            Some(if from_end <= trailing {
                value_count - from_end
            } else {
                vararg
            })
        }
        _ => (argument_index < value_count).then_some(argument_index),
    }
}

/// The `(parameter, actual type, spread)` constraints that the arguments of a call place on
/// `generic`, a declaration with `context_count` leading context parameters and the given
/// `vararg` parameter. Every argument maps through [`value_parameter_of_argument`].
pub(crate) fn argument_constraints(
    source: &dyn SymbolSource,
    (context_count, vararg): (usize, Option<usize>),
    generic: &GenericSig,
    arguments: &[Ty],
    argument_kinds: Option<&[CallArgKind]>,
) -> Vec<(usize, Ty, bool)> {
    let context_count = context_count.min(generic.params.len());
    let visible_vararg = vararg.and_then(|index| index.checked_sub(context_count));
    let mut actuals = Vec::new();
    for (argument_index, argument) in arguments.iter().enumerate() {
        if *argument == Ty::Error {
            continue;
        }
        let Some(visible_parameter) = value_parameter_of_argument(
            visible_vararg,
            generic.params.len() - context_count,
            arguments.len(),
            argument_index,
        ) else {
            continue;
        };
        let parameter_index = context_count + visible_parameter;
        let Some(declared) = generic.params.get(parameter_index).copied() else {
            continue;
        };
        let kind = argument_kinds.and_then(|kinds| kinds.get(argument_index));
        if kind.is_some_and(CallArgKind::is_omitted_default) {
            continue;
        }
        let spread = kind.is_some_and(CallArgKind::is_spread);
        let is_vararg = vararg == Some(parameter_index);
        let actual = if spread {
            // Spread arguments are already the element type. The spread kind still carries the
            // source array, which would bind the element variable to that array.
            *argument
        } else if let Some(kind) = kind {
            let shape = if is_vararg {
                declared.array_elem().unwrap_or(declared)
            } else {
                declared
            };
            kind.inference_type(source, shape)
        } else {
            *argument
        };
        if actual == Ty::Error {
            continue;
        }
        // The compact signature graph already maps every vararg input to the element slot.
        // In particular, a positional array value is one element (`T = Array<String>`), while a
        // spread's recorded `argument` is already its element type. Reclassifying either from the
        // runtime array shape would lose that source mapping.
        actuals.push((parameter_index, actual, false));
    }
    actuals
}

#[cfg(test)]
mod tests {
    use super::value_parameter_of_argument as parameter;

    #[test]
    fn a_trailing_argument_fills_the_parameter_after_the_vararg() {
        // fun f(vararg m: Int, c: () -> Unit) called as f(1, 2) { }
        let mapped = (0..3).map(|index| parameter(Some(0), 2, 3, index));
        assert_eq!(mapped.collect::<Vec<_>>(), [Some(0), Some(0), Some(1)]);
    }

    #[test]
    fn a_vararg_run_without_a_trailing_parameter_takes_every_remaining_argument() {
        let mapped = (0..4).map(|index| parameter(Some(1), 2, 4, index));
        assert_eq!(
            mapped.collect::<Vec<_>>(),
            [Some(0), Some(1), Some(1), Some(1)]
        );
    }

    #[test]
    fn arguments_before_the_vararg_and_without_one_map_positionally() {
        assert_eq!(parameter(Some(2), 4, 3, 1), Some(1));
        assert_eq!(parameter(None, 2, 3, 1), Some(1));
        assert_eq!(parameter(None, 2, 3, 2), None);
    }
}
