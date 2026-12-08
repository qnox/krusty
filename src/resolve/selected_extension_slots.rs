//! The argument types a selected library extension is realized against.

use crate::ast::ExprId;
use crate::symbol_resolver::FunctionInfo;
use crate::types::Ty;

use super::{Checker, CheckerScope};

impl Checker<'_> {
    /// The type each declaration slot of the selected extension call `call` receives, and whether
    /// its vararg slot holds a spread or named whole array rather than one element.
    ///
    /// A selected SAM conversion changes the value passed across the call boundary: realization
    /// sees the constructed interface, not the source lambda's `FunctionN` type. This matters when
    /// the target carries nested projections that the callable provider must match exactly
    /// (`Comparator<in A<out T>>`).
    pub(super) fn selected_extension_slots(
        &self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        selected: &FunctionInfo,
        parameters: &[Ty],
    ) -> (Vec<Option<Ty>>, bool) {
        let slots = self
            .resolved_call_arg_slots
            .get(&call)
            .expect("selected call arguments were recorded");
        let types = slots
            .iter()
            .enumerate()
            .map(|(parameter, slot)| {
                slot.map(|argument| {
                    let nominal = self.expr_types[argument.0 as usize];
                    parameters
                        .get(parameter)
                        .copied()
                        .map_or(nominal, |expected| {
                            if self.resolved_sam_conversions.contains_key(&argument) {
                                expected
                            } else {
                                self.argument_type_for_expected(scope, argument, nominal, expected)
                            }
                        })
                })
            })
            .collect();
        let whole_array_vararg = selected
            .call_sig
            .vararg_index
            .and_then(|vararg| slots.get(vararg).copied().flatten())
            .is_some_and(|argument| {
                self.file.is_spread_arg(argument)
                    || self.resolved_whole_array_vararg_args.contains(&argument)
            });
        (types, whole_array_vararg)
    }
}
