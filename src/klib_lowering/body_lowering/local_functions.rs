//! Local functions a body declares as its statements.
//!
//! kotlinc lifts a local function to a private static function of its container that takes the
//! values it captures as parameters, after its own context parameters and extension receiver and
//! before its value parameters. Each call of it, in the declaring body or in a closure, local
//! function or local class member nested in it, passes those values from the caller's frame.

use super::super::function_lowering::{
    declare_function, local_function_header, sign_type_parameters,
};
use super::{unsupported, BodyLowering, KlibBodyDeclineReason, Lowered, LoweredFunction};
use crate::ir::{ExprId, FunId, IrCapturingCallable, IrExpr};
use crate::metadata::klib_ir::tree::{KlibIrBody, KlibIrFunctionId};
use crate::metadata::klib_ir::KlibIrSymbol;
use crate::types::Ty;

/// A lifted local function: what a call of it passes and the shape it is called at.
#[derive(Clone)]
pub(super) struct LocalFunction {
    pub(super) fun: FunId,
    /// The values it captures, in parameter order, each with its type and whether it is the
    /// shared cell of a captured `var`.
    captures: Vec<(KlibIrSymbol, Ty, bool)>,
    /// The position of the first capture among its parameters.
    pub(super) capture_start: usize,
    /// Its parameters as a call supplies them: context parameters, extension receiver, value
    /// parameters.
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
    pub(super) context_count: usize,
    /// Its own type parameters, in declaration order.
    pub(super) formals: Vec<crate::types::TyParamName>,
}

impl LocalFunction {
    /// The enclosing values each call passes.
    pub(super) fn captured_symbols(&self) -> impl Iterator<Item = &KlibIrSymbol> {
        self.captures.iter().map(|(symbol, _, _)| symbol)
    }
}

impl<'a> BodyLowering<'a> {
    /// The local function `id` declared as a statement: lifted with the values it captures, and
    /// recorded before its body is lowered so the body, and later statements, call it.
    pub(super) fn local_function_statement(&mut self, id: KlibIrFunctionId) -> Lowered<ExprId> {
        let arena = self.arena;
        let function = arena.function(id);
        let parameters = function
            .context_parameters
            .iter()
            .chain(&function.extension_receiver)
            .chain(&function.regular_parameters);
        for parameter in parameters {
            if parameter.default_value.is_some() {
                return unsupported("a local function parameter with a default value");
            }
            if parameter.vararg_element_type.is_some() {
                return unsupported("a local function `vararg` parameter");
            }
        }
        let statements = match &function.body {
            Some(KlibIrBody::Block(statements)) => statements,
            Some(KlibIrBody::Synthetic(_)) => return Err(KlibBodyDeclineReason::SyntheticBody),
            None => return Err(KlibBodyDeclineReason::NoBody),
        };
        let inputs = self.closure_inputs(function, IrCapturingCallable::LocalFunction)?;
        // Its parameters and result may name a class private to the body's library, as the
        // body's own expressions do.
        let mut types = self.header.type_parameters().clone();
        super::super::private_signature_classes::bind_with(
            &mut types,
            arena,
            function,
            &|signature| self.linker.local_class(signature),
        )?;
        // Its own type parameters are formals no provider records: it binds fresh ones with its
        // declared bounds, over the enclosing body's.
        if !function.type_parameters.is_empty() {
            types = super::super::function_lowering::own_type_parameters(
                function,
                arena,
                types,
                &|signature| self.linker.local_class(signature),
            )?;
        }
        let header = local_function_header(arena, function, types, &inputs.captures)?;
        let capture_start =
            function.context_parameters.len() + usize::from(function.extension_receiver.is_some());
        let capture_count = inputs.captures.len();
        let implementation = declare_function(self.ir, &header);
        self.ir
            .set_method_visibility(implementation, crate::types::Visibility::Private);
        sign_type_parameters(
            self.ir,
            implementation,
            function,
            &header,
            None,
            &mut |name| self.linker.is_interface(name),
        )?;
        let formals = header
            .own_formals(function)
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>();
        if formals.len() != function.type_parameters.len() {
            return Err(super::mismatch(
                "a local function's type parameter binds no formal",
            ));
        }
        let mut params = header.params().to_vec();
        params.drain(capture_start..capture_start + capture_count);
        let captures = inputs
            .captures
            .iter()
            .zip(&inputs.cells)
            .map(|(capture, cell)| (capture.symbol.clone(), capture.ty, cell.is_some()))
            .collect();
        self.publish_capture_facts(implementation, inputs, capture_start);
        self.local_functions.insert(
            function.base.symbol.signature.clone(),
            LocalFunction {
                fun: implementation,
                captures,
                capture_start,
                params,
                ret: header.result(),
                context_count: function.context_parameters.len(),
                formals,
            },
        );
        // A local function's `return` leaves only the local function itself.
        let body = self.lower_nested_body(
            LoweredFunction {
                symbol: &function.base.symbol,
                function: implementation,
            },
            &header,
            statements,
            Vec::new(),
            Vec::new(),
        )?;
        self.ir.functions[implementation as usize].body = Some(body);
        Ok(self.ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        }))
    }

    /// The operands of the values `local` captures, read where it is called, in its parameter
    /// order.
    pub(super) fn local_function_captures(
        &mut self,
        local: &LocalFunction,
    ) -> Lowered<Vec<ExprId>> {
        local
            .captures
            .iter()
            .map(|(symbol, ty, cell)| self.capture_operand(symbol, *cell, *ty))
            .collect()
    }
}
