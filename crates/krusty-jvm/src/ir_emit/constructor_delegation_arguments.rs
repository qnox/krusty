//! Operands of a constructor's `super(…)` or `this(…)` delegation.
//!
//! A delegation is not an IR call node, so its arguments are adapted here against the selected
//! target constructor's declared parameters, exactly as a construction's arguments are: a
//! substituted scalar passed to an erased generic parameter is boxed, while an erased generic
//! call result consumed by that same reference parameter is not narrowed first.

use super::*;

impl Emitter<'_> {
    /// Push `this`, the forwarded owner prefix (an enum's `name, ordinal`), and the adapted
    /// delegation arguments, those on `operand_line` when one is given. Only operands that cannot
    /// carry a stack prefix (a handler, a suspension, or a loop transfer) are first spilled to
    /// temporaries; handler-free inline calls rely on FixStack around `this` and earlier args.
    pub(super) fn emit_constructor_delegation_arguments(
        &mut self,
        arguments: &[krusty::ir::ExprId],
        declared: &[Ty],
        forwarded_prefix: &[Ty],
        operand_line: Option<u32>,
        code: &mut CodeBuilder,
    ) {
        if arguments.len() != declared.len() {
            self.run.set_emit_error(format!(
                "constructor delegation passes {} arguments to {} parameters",
                arguments.len(),
                declared.len()
            ));
            return;
        }
        self.in_callable_body_scope(|emitter| {
            emitter.push_delegation_operands(
                arguments,
                declared,
                forwarded_prefix,
                operand_line,
                code,
            )
        });
    }

    fn push_delegation_operands(
        &mut self,
        arguments: &[krusty::ir::ExprId],
        declared: &[Ty],
        forwarded_prefix: &[Ty],
        operand_line: Option<u32>,
        code: &mut CodeBuilder,
    ) {
        let physical = jvm_tys(declared);
        let spilled = arguments
            .iter()
            .any(|&argument| self.must_spill_across(argument))
            .then(|| {
                arguments
                    .iter()
                    .map(|&argument| {
                        let source = self.emit_consumed_operand(argument, code);
                        self.spill_operand(argument, source, code)
                    })
                    .collect::<Vec<_>>()
            });
        code.aload(0);
        let mut slot = 1;
        for &ty in forwarded_prefix {
            load(ty, slot, code);
            slot += slot_words(ty);
        }
        if let Some(line) = operand_line {
            code.mark_line(line);
        }
        for (index, &argument) in arguments.iter().enumerate() {
            let source = match &spilled {
                Some(temps) => {
                    let (slot, source, _) = temps[index];
                    load(source, slot, code);
                    source
                }
                None => self.emit_consumed_operand(argument, code),
            };
            let semantic = self.ir.logical_type(argument).unwrap_or(source);
            self.adapt_physical_operand(
                source,
                semantic,
                Some(declared[index]),
                physical[index],
                code,
            );
        }
        if let Some(temps) = spilled {
            self.release_operand_spills(&temps);
        }
    }
}
