//! The first inline phase copies a callee into the caller's serialized IR. The argument
//! container evaluates operands, then the returnable block gives the copy its own exit.

use super::{
    assigned_locals, function_statements, BodyExprId, BodyKind, BodyStatement, BodyVariable,
    CallTarget, Frame, Translation, ValueRef, VariableName,
};
use crate::fx_hash::HashMap;
use crate::ir::FunId;
use crate::types::{InlineExpansionMode, Ty};

#[derive(Clone, Debug)]
pub(in crate::klib) struct InlinedCall {
    pub(in crate::klib) target: CallTarget,
    pub(in crate::klib) file_name: String,
    pub(in crate::klib) return_block: u32,
    pub(in crate::klib) arguments: Vec<BodyStatement>,
    pub(in crate::klib) statements: Vec<BodyStatement>,
}

impl Translation<'_, '_> {
    /// Expand a same-file body whose parameters are materialized by value. Callers with an
    /// unresolved default, a receiver, or a lambda to splice keep the existing call form.
    pub(super) fn inline_local_call(
        &mut self,
        function: FunId,
        target: &CallTarget,
        operands: &[BodyExprId],
        result: Ty,
    ) -> Option<BodyExprId> {
        let file_name = self.scope.inline_file?;
        let ir = self.scope.ir;
        let declaration = ir.functions.get(function as usize)?;
        if !ir.inline_fns.contains(&function)
            || ir.suspend_funs.contains(&function)
            || ir.extension_receiver_fns.contains(&function)
            || declaration.dispatch_receiver.is_some()
            || ir.declared_parameters(function).context_count != 0
            || declaration.params.len() != operands.len()
            || ir
                .function_annotations
                .get(&function)
                .is_some_and(|annotations| {
                    annotations.applications().any(|annotation| {
                        annotation
                            .internal
                            .matches("kotlin/internal/DoNotInlineOnFirstStage")
                    })
                })
        {
            return None;
        }
        let body = declaration.body?;
        let source = function_statements(ir, body)?;
        let names = if operands.is_empty() {
            Vec::new()
        } else {
            let modes = ir.inline_expansion_modes(function)?;
            if modes
                .iter()
                .any(|mode| *mode != InlineExpansionMode::Materialize)
            {
                return None;
            }
            ir.function_parameter_identities(function)?
                .iter()
                .map(|parameter| parameter.source_name.clone())
                .collect::<Option<Vec<_>>>()?
        };
        if names.len() != operands.len() || !self.active_inline_functions.insert(function) {
            return None;
        }

        let checkpoint = self.body.exprs.len();
        let return_block = self.next_inline_block;
        self.next_inline_block += 1;
        let mut arguments = Vec::with_capacity(operands.len());
        let mut statements = Vec::with_capacity(operands.len() + source.len());
        let mut parameters = Vec::with_capacity(operands.len());
        for (index, ((&operand, &ty), name)) in operands
            .iter()
            .zip(&declaration.params)
            .zip(names)
            .enumerate()
        {
            let argument = self.fresh_local();
            let parameter = self.fresh_local();
            let copied = self
                .body
                .push(ty, BodyKind::GetValue(ValueRef::Local(argument)));
            arguments.push(BodyStatement::Variable(BodyVariable {
                local: argument,
                name: VariableName::InlineArgument(index),
                ty,
                mutable: false,
                initializer: Some(operand),
                origin: "IR_TEMPORARY_VARIABLE",
            }));
            statements.push(BodyStatement::Variable(BodyVariable {
                local: parameter,
                name: VariableName::Source(name),
                ty,
                mutable: false,
                initializer: Some(copied),
                origin: "IR_TEMPORARY_VARIABLE_FOR_INLINED_PARAMETER",
            }));
            parameters.push((ValueRef::Local(parameter), ty));
        }
        let enclosing = std::mem::replace(
            &mut self.frame,
            Frame {
                parameters,
                locals: HashMap::default(),
                assigned: assigned_locals(ir, body),
                loops: Vec::new(),
                lambda: None,
                inline_return: Some(return_block),
            },
        );
        let copied = source
            .iter()
            .map(|statement| self.statement(*statement))
            .collect::<Option<Vec<_>>>();
        self.frame = enclosing;
        self.active_inline_functions.remove(&function);
        let Some(copied) = copied else {
            self.body.exprs.truncate(checkpoint);
            return None;
        };
        statements.extend(copied);
        self.push(
            result,
            BodyKind::InlinedCall(Box::new(InlinedCall {
                target: target.clone(),
                file_name: file_name.to_owned(),
                return_block,
                arguments,
                statements,
            })),
        )
    }
}
