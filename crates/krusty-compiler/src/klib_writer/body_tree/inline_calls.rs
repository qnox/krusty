//! The first inline phase copies a callee into the caller's serialized IR. The argument
//! container evaluates operands, then the returnable block gives the copy its own exit.

use super::{
    assigned_locals, function_statements, BodyExprId, BodyKind, BodyScope, BodyStatement,
    BodyVariable, CallTarget, Frame, Translation, TypeOperator, ValueRef, VariableName,
};
use crate::fir::ExternalCallableId;
use crate::fx_hash::HashMap;
use crate::ir::{FunId, IrParameterRole};
use crate::metadata::klib_ir::tree::KlibIrFileEntry;
use crate::types::{InlineExpansionMode, Ty};

#[derive(Clone, Debug)]
pub(in crate::klib_writer) struct InlinedCall {
    pub(in crate::klib_writer) target: CallTarget,
    pub(in crate::klib_writer) file: KlibIrFileEntry,
    pub(in crate::klib_writer) return_block: u32,
    pub(in crate::klib_writer) arguments: Vec<BodyStatement>,
    pub(in crate::klib_writer) statements: Vec<BodyStatement>,
}

impl Translation<'_> {
    /// Expand a same-file body whose parameters are materialized by value. Callers with an
    /// unresolved default, a dispatch receiver, or a lambda to splice keep the existing call form.
    pub(super) fn inline_local_call(
        &mut self,
        function: FunId,
        target: &CallTarget,
        operands: &[BodyExprId],
        result: Ty,
    ) -> Option<BodyExprId> {
        let file = KlibIrFileEntry {
            name: self.scope.inline_file?.to_owned(),
            line_start_offsets: Vec::new(),
            first_relevant_line_index: 0,
        };
        self.inline_call(function, target, operands, result, file)
    }

    /// Use the exact dependency identity selected at the call site. A second IR arena keeps the
    /// producer's local IDs separate from the caller's, while the serialized nodes share a frame.
    pub(super) fn inline_dependency_call(
        &mut self,
        identity: ExternalCallableId,
        target: &CallTarget,
        operands: &[BodyExprId],
        result: Ty,
    ) -> Option<BodyExprId> {
        let dependencies = self.scope.dependency_inline_bodies?;
        let body = dependencies.checked.templates.get(&identity)?;
        let source = KlibIrFileEntry {
            name: body.source_name.clone(),
            line_start_offsets: body.line_start_offsets.clone(),
            first_relevant_line_index: body.first_relevant_line_index,
        };
        let enclosing = self.scope;
        self.scope = BodyScope {
            ir: &dependencies.checked.ir,
            declarations: &dependencies.declarations,
            callables: &dependencies.checked.callables,
            exports: &dependencies.exports,
            inline_file: None,
            parameters: &[],
            type_parameters: &[],
            ..enclosing
        };
        let expansion = self.inline_call(body.function, target, operands, result, source);
        self.scope = enclosing;
        expansion
    }

    fn inline_call(
        &mut self,
        function: FunId,
        target: &CallTarget,
        operands: &[BodyExprId],
        result: Ty,
        source_file: KlibIrFileEntry,
    ) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        let declaration = ir.functions.get(function as usize)?;
        if !ir.inline_fns.contains(&function)
            || ir.suspend_funs.contains(&function)
            || ir
                .signatures
                .get(&function)
                .is_some_and(|signature| !signature.type_params.is_empty())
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
            ir.function_parameter_identities(function)?
                .iter()
                .zip(ir.inline_expansion_modes(function)?)
                .map(|(parameter, mode)| match (parameter.role, mode) {
                    (IrParameterRole::ExtensionReceiver, InlineExpansionMode::Receiver) => {
                        Some("this".to_owned())
                    }
                    (_, InlineExpansionMode::Materialize) => parameter.source_name.clone(),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?
        };
        let identity = (self.scope.inline_file.is_none(), function);
        if names.len() != operands.len() || !self.active_inline_functions.insert(identity) {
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
            let operand_type = self.ty(operand);
            let operand =
                if operand_type == ty || (ty.is_nullable() && operand_type == ty.non_null()) {
                    operand
                } else {
                    self.body.push(
                        ty,
                        BodyKind::TypeOperator {
                            operator: TypeOperator::ImplicitCast,
                            operand: ty,
                            argument: operand,
                        },
                    )
                };
            let argument = self.fresh_local();
            let parameter = self.fresh_local();
            let copied = self
                .body
                .push(ty, BodyKind::GetValue(ValueRef::Local(argument)));
            arguments.push(BodyStatement::Variable(BodyVariable {
                local: argument,
                // The inliner's argument and parameter copies each consume a temporary ordinal.
                name: VariableName::InlineArgument(index * 2),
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
                extra_values: HashMap::default(),
                assigned: assigned_locals(ir, body),
                loops: Vec::new(),
                lambda: None,
                inline_return: Some(return_block),
            },
        );
        let copied = self.statements(source);
        self.frame = enclosing;
        self.active_inline_functions.remove(&identity);
        let Some(copied) = copied else {
            self.body.exprs.truncate(checkpoint);
            return None;
        };
        statements.extend(copied);
        self.push(
            result,
            BodyKind::InlinedCall(Box::new(InlinedCall {
                target: target.clone(),
                file: source_file,
                return_block,
                arguments,
                statements,
            })),
        )
    }
}
