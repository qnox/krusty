//! Rewrites each configured call of a file: the condition's values are kept in locals in the order
//! the program evaluates them, and the call passes the diagram of them as its message.
//!
//! A condition form this does not cover yet is rejected, never compiled without its diagram.

use crate::ir::{
    ExprId, IrBinOp, IrBuiltinCallKind, IrCheckedOperation, IrConst, IrExpr, IrFile, IrTypeOp,
    IrWhenOrigin,
};
use crate::parser::comment_binding::skip_trivia;
use crate::plugins::PluginSourceView;
use crate::types::Ty;

use super::diagram::{self, Mark, Piece};

/// One condition being taken apart: the statements that evaluate it and the values drawn.
pub(super) struct Extraction<'a, 'b> {
    pub ir: &'a mut IrFile,
    pub source: &'a PluginSourceView<'b>,
    /// The next free local.
    pub next: u32,
    /// The call being rewritten.
    pub call: ExprId,
    /// How many temporaries the call has declared.
    pub temporaries: u32,
    /// Whether the condition has more than one path.
    pub branched: bool,
    pub statements: Vec<ExprId>,
    pub marks: Vec<Mark>,
    /// The locals the drawn values are kept in, with their types and names, by the number a mark
    /// holds.
    pub values: Vec<(u32, Ty, String)>,
}

/// How a constant is written in source.
enum WrittenConstant {
    /// As itself (`false`, `-1`, `"a"`): kotlinc draws no value for it.
    Literal,
    /// By the name of a `const val`.
    Named,
}

/// Classify `text`, the source of a constant; `None` when it is neither a literal nor a name.
fn written_constant(text: &str) -> Option<WrittenConstant> {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let quoted = |quote: char| {
        let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        else {
            return false;
        };
        let mut escaped = false;
        inner.chars().all(|c| {
            let ends = c == quote && !escaped;
            escaped = c == '\\' && !escaped;
            !ends
        })
    };
    let number = text.strip_prefix('-').unwrap_or(text);
    if matches!(text, "true" | "false" | "null")
        || (number.starts_with(|c: char| c.is_ascii_digit()) && number.chars().all(word))
        || quoted('"')
        || quoted('\'')
    {
        Some(WrittenConstant::Literal)
    } else {
        (!text.is_empty() && text.chars().all(|c| word(c) || c == '`'))
            .then_some(WrittenConstant::Named)
    }
}

/// The parts of a written `x in c`.
struct Containment {
    container: ExprId,
    element: ExprId,
    operator: u32,
    negated: bool,
}

/// What a node contributes to the diagram.
enum Draw {
    /// Nothing, and it can be evaluated where it is used.
    Nothing,
    /// Nothing, but it can fail, so it is evaluated in its place in the order.
    Ordered,
    /// Its value, under this offset.
    At(u32),
}

/// What the condition's value leads to once a path through it has been evaluated.
pub(super) type Finish<'f, 'a, 'b> =
    dyn FnMut(&mut Extraction<'a, 'b>, ExprId) -> Result<ExprId, &'static str> + 'f;

impl<'a, 'b> Extraction<'a, 'b> {
    /// Evaluate `condition` and run `finish` on its value, once on every path through its `&&` and
    /// `||`: each path draws only what it evaluated, as kotlinc's duplicated calls do. The result is
    /// the statements that do so.
    pub fn paths(
        &mut self,
        condition: ExprId,
        finish: &mut Finish<'_, 'a, 'b>,
    ) -> Result<ExprId, &'static str> {
        let evaluated = self.statements.len();
        let drawn = (self.marks.len(), self.values.len());
        let value = match self.branches(condition) {
            // kotlinc's plugin makes the call in every branch of an `if` or `when`, and reads
            // `a && b` as `when { a -> b; true -> false }` and `a || b` as
            // `when { a -> true; true -> b }`.
            Some(branches) => {
                self.branched = true;
                self.fork(&branches, finish)?
            }
            None => {
                // Every path evaluates its own copy of what it reaches.
                let condition = if self.branched {
                    crate::ir::clone_expression_with_own_lambdas(self.ir, condition)
                } else {
                    condition
                };
                self.extract(condition)?;
                finish(self, condition)?
            }
        };
        let stmts = self.statements.split_off(evaluated);
        self.forget(drawn);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts,
            value: Some(value),
        });
        self.ir.set_logical_type(block, Ty::Unit);
        Ok(block)
    }

    /// Evaluate the first condition of `branches` and take the path its value selects.
    fn fork(
        &mut self,
        branches: &[(Option<ExprId>, ExprId)],
        finish: &mut Finish<'_, 'a, 'b>,
    ) -> Result<ExprId, &'static str> {
        let [(Some(condition), then), ref rest @ ..] = *branches else {
            return Err("this condition");
        };
        let mut branch = |extraction: &mut Extraction<'a, 'b>, value: ExprId| {
            let holds = extraction.again(value)?;
            let drawn = (extraction.marks.len(), extraction.values.len());
            let then = extraction.branch_path(None, then, finish)?;
            extraction.forget(drawn);
            let otherwise = match *rest {
                [(None, otherwise)] => extraction.branch_path(Some(true), otherwise, finish)?,
                // Each later condition is evaluated on the path where the earlier ones failed.
                _ => extraction.chained_path(rest, finish)?,
            };
            let fork = extraction.ir.add_expr(IrExpr::When {
                branches: vec![(Some(holds), then), (None, otherwise)],
                origin: IrWhenOrigin::Synthesized,
            });
            extraction.ir.set_logical_type(fork, Ty::Unit);
            Ok(fork)
        };
        self.paths(condition, &mut branch)
    }

    /// The path through a branch whose value is `result`.
    fn branch_path(
        &mut self,
        guard: Option<bool>,
        result: ExprId,
        finish: &mut Finish<'_, 'a, 'b>,
    ) -> Result<ExprId, &'static str> {
        match self.ir.exprs[result as usize] {
            // A `const val` is a value the branch read, so it is drawn like any condition.
            IrExpr::Const(IrConst::Boolean(value))
                if !matches!(self.constant_as_written(result), Ok(WrittenConstant::Named)) =>
            {
                self.constant_path(guard, value, result, finish)
            }
            _ => self.nested_path(guard, result, finish),
        }
    }

    /// The path through a branch of an `&&` or `||` that evaluates `condition`, after storing
    /// the branch's own `guard` condition.
    fn nested_path(
        &mut self,
        guard: Option<bool>,
        condition: ExprId,
        finish: &mut Finish<'_, 'a, 'b>,
    ) -> Result<ExprId, &'static str> {
        let outer = std::mem::take(&mut self.statements);
        if let Some(guard) = guard {
            self.constant_temporary(guard, condition);
        }
        // The guard and the condition's temporaries share one scope, as in kotlinc's plugin.
        let path = self.paths(condition, finish);
        let value = path.map(|path| self.spliced(path));
        self.branch_block(outer, value)
    }

    /// The path through the conditions of `branches` that follow a failed one.
    fn chained_path(
        &mut self,
        branches: &[(Option<ExprId>, ExprId)],
        finish: &mut Finish<'_, 'a, 'b>,
    ) -> Result<ExprId, &'static str> {
        let outer = std::mem::take(&mut self.statements);
        let path = self.fork(branches, finish);
        let value = path.map(|path| self.spliced(path));
        self.branch_block(outer, value)
    }

    /// Continue the current scope with the statements of `path`, answering its value.
    fn spliced(&mut self, path: ExprId) -> ExprId {
        match &self.ir.exprs[path as usize] {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => {
                let value = *value;
                self.statements.extend_from_slice(stmts);
                value
            }
            _ => path,
        }
    }

    /// The path through a branch whose value is the constant `result`.
    fn constant_path(
        &mut self,
        guard: Option<bool>,
        result: bool,
        written: ExprId,
        finish: &mut Finish<'_, 'a, 'b>,
    ) -> Result<ExprId, &'static str> {
        let outer = std::mem::take(&mut self.statements);
        if let Some(guard) = guard {
            self.constant_temporary(guard, written);
        }
        // kotlinc passes the branch's result on as a read of its temporary.
        let local = self.constant_temporary(result, written);
        let read = self.ir.add_expr(IrExpr::GetValue(local));
        self.ir.copy_position(self.call, read);
        let value = finish(self, read);
        self.branch_block(outer, value)
    }

    /// The statements of one branch followed by `value`, restoring the statements around it.
    fn branch_block(
        &mut self,
        outer: Vec<ExprId>,
        value: Result<ExprId, &'static str>,
    ) -> Result<ExprId, &'static str> {
        let stmts = std::mem::replace(&mut self.statements, outer);
        let mut stmts = stmts;
        stmts.push(value?);
        let block = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.set_logical_type(block, Ty::Unit);
        Ok(block)
    }

    /// Store a constant that stands for the branch written at `written`, on that branch's line.
    fn constant_temporary(&mut self, value: bool, written: ExprId) -> u32 {
        let constant = self.ir.add_expr(IrExpr::Const(IrConst::Boolean(value)));
        self.ir.copy_position(written, constant);
        let local = self.next;
        self.next += 1;
        self.declare_temporary(local, Ty::Boolean, constant);
        local
    }

    /// Declare `local` as the next temporary and answer its name.
    fn declare_temporary(&mut self, local: u32, ty: Ty, init: ExprId) -> String {
        let declaration = self.ir.add_expr(IrExpr::Variable {
            index: local,
            ty,
            init: Some(init),
            named: true,
        });
        // The names kotlinc's plugin gives its temporaries.
        let name = format!("tmp{}_Explain", self.temporaries);
        self.ir.value_names.insert(declaration, name.clone());
        self.temporaries += 1;
        // kotlinc's plugin declares its temporaries at the call.
        self.ir.copy_position(self.call, declaration);
        self.statements.push(declaration);
        name
    }

    /// The branches of the `&&`, `||`, `if` or `when` at `expression`.
    fn branches(&self, expression: ExprId) -> Option<Vec<(Option<ExprId>, ExprId)>> {
        let IrExpr::When { branches, origin } = &self.ir.exprs[expression as usize] else {
            return None;
        };
        let written = self.ir.short_circuits.contains_key(&expression)
            || matches!(origin, IrWhenOrigin::If | IrWhenOrigin::When);
        written.then(|| branches.clone())
    }

    /// Another read of the value an extracted expression left.
    pub fn again(&mut self, value: ExprId) -> Result<ExprId, &'static str> {
        match self.ir.exprs[value as usize] {
            ref read @ (IrExpr::GetValue(_) | IrExpr::Const(_)) => {
                let read = read.clone();
                let read = self.ir.add_expr(read);
                self.ir.copy_position(value, read);
                Ok(read)
            }
            _ => Err("this condition"),
        }
    }

    /// Drop the values drawn since `drawn`, which belong to a path already finished.
    fn forget(&mut self, drawn: (usize, usize)) {
        self.marks.truncate(drawn.0);
        self.values.truncate(drawn.1);
    }

    /// Evaluate `expression` into locals, leaving in its slot a read of the one holding its value.
    pub fn extract(&mut self, expression: ExprId) -> Result<(), &'static str> {
        let draw = self.visit(expression)?;
        self.store(expression, draw)
    }

    /// Move the already visited `expression` into the local `draw` asks for.
    fn store(&mut self, expression: ExprId, draw: Draw) -> Result<(), &'static str> {
        let drawn = match draw {
            // kotlinc's plugin stores a constant operand too, without drawing it.
            Draw::Nothing if matches!(self.ir.exprs[expression as usize], IrExpr::Const(_)) => None,
            Draw::Nothing => return Ok(()),
            Draw::Ordered => None,
            Draw::At(offset) => Some(offset),
        };
        let ty = self.type_of(expression)?;
        let local = self.next;
        self.next += 1;
        // Every fact of the operation, such as that its cast was written, moves with it.
        let moved = crate::ir::relocate_with_operands(self.ir, expression, |operand| operand);
        let name = self.declare_temporary(local, ty, moved);
        self.ir.exprs[expression as usize] = IrExpr::GetValue(local);
        // A read of a temporary is at the call, like its declaration.
        self.ir.clear_position(expression);
        self.ir.copy_position(self.call, expression);
        if let Some(offset) = drawn {
            self.marks.push(Mark {
                offset,
                value: self.values.len(),
            });
            self.values.push((local, ty, name));
        }
        Ok(())
    }

    /// Extract the operands of `expression` and say what it contributes itself.
    fn visit(&mut self, expression: ExprId) -> Result<Draw, &'static str> {
        let node = self.ir.exprs[expression as usize].clone();
        Ok(match node {
            IrExpr::Lambda { .. } | IrExpr::SingletonValue { .. } => Draw::Nothing,
            // A block with no statements of its own is its value.
            IrExpr::Block {
                ref stmts,
                value: Some(value),
            } if stmts.is_empty() => return self.visit(value),
            // `a?.b` is one operation on `a`: kotlinc's plugin takes the receiver apart, leaves
            // what the guarded selector reads, and draws the result under the selector.
            IrExpr::Block { ref stmts, .. } if self.ir.safe_calls.contains(&expression) => {
                let Some(IrExpr::Variable {
                    init: Some(receiver),
                    ..
                }) = stmts.first().map(|&stmt| &self.ir.exprs[stmt as usize])
                else {
                    return Err("this safe call");
                };
                self.extract(*receiver)?;
                Draw::At(self.selector(expression)?)
            }
            IrExpr::Const(_) => match self.constant_as_written(expression)? {
                WrittenConstant::Literal => Draw::Nothing,
                // A `const val` is a value the condition read, drawn like any other.
                WrittenConstant::Named => Draw::At(self.selector(expression)?),
            },
            IrExpr::GetValue(_) => Draw::At(self.start(expression)?),
            IrExpr::Equality { op, lhs, rhs, .. } => {
                self.extract(lhs)?;
                self.extract(rhs)?;
                let token = match op {
                    IrBinOp::Ne => "!=",
                    _ => "==",
                };
                Draw::At(self.operator(lhs, rhs, token)?)
            }
            IrExpr::PrimitiveBinOp {
                op,
                lhs,
                rhs,
                source_operator,
                ..
            } => {
                if self.ir.negations.contains(&expression) {
                    match self.containment(lhs)? {
                        // `x !in c` is one operation: the `contains` result is not drawn.
                        Some(contains) if contains.negated => {
                            self.extract(contains.container)?;
                            self.extract(contains.element)?;
                            Draw::At(contains.operator)
                        }
                        // `!x`, drawn under the `!`.
                        _ => {
                            self.extract(lhs)?;
                            Draw::At(self.start(expression)?)
                        }
                    }
                } else if op == IrBinOp::BitXor && self.is_added_operand(rhs, expression) {
                    // `a.inv()` is an `xor` with a constant the source does not write.
                    self.extract(lhs)?;
                    Draw::At(self.written_between(lhs, expression, "inv")?)
                } else if let Some(name) = infix_function(op) {
                    // `a and b` is drawn under its name.
                    self.extract(lhs)?;
                    self.extract(rhs)?;
                    Draw::At(self.operator(lhs, rhs, name)?)
                } else if source_operator {
                    self.extract(lhs)?;
                    self.extract(rhs)?;
                    let token = match op {
                        IrBinOp::Add => "+",
                        IrBinOp::Sub => "-",
                        IrBinOp::Mul => "*",
                        IrBinOp::Div => "/",
                        IrBinOp::Rem => "%",
                        _ => return Err("this operator"),
                    };
                    Draw::At(self.operator(lhs, rhs, token)?)
                } else {
                    // A comparison through `compareTo` is against a zero the source does not
                    // write; `Double` and `Float` operands are compared directly.
                    let through_compare_to = self.is_added_operand(rhs, expression);
                    let (left, right) = if through_compare_to {
                        self.comparison_operands(lhs)?
                    } else {
                        (lhs, rhs)
                    };
                    // kotlinc compares numbers directly, and stores that zero for any other type.
                    let calls_compare_to = through_compare_to && !self.type_of(left)?.is_numeric();
                    self.extract(left)?;
                    self.extract(right)?;
                    if calls_compare_to {
                        self.store(rhs, Draw::Nothing)?;
                    }
                    let token = match op {
                        IrBinOp::Lt => "<",
                        IrBinOp::Le => "<=",
                        IrBinOp::Gt => ">",
                        IrBinOp::Ge => ">=",
                        _ => return Err("this comparison"),
                    };
                    Draw::At(self.operator(left, right, token)?)
                }
            }
            IrExpr::PrimitiveNeg { operand, .. } => {
                self.extract(operand)?;
                Draw::At(self.start(expression)?)
            }
            IrExpr::Call {
                dispatch_receiver,
                args,
                ..
            } => {
                if let Some(contains) = self.containment(expression)? {
                    // The container is evaluated before the element, and the result is drawn
                    // under the `in`.
                    self.extract(contains.container)?;
                    self.extract(contains.element)?;
                    return Ok(Draw::At(contains.operator));
                }
                if let Some(receiver) = dispatch_receiver {
                    self.receiver(expression, receiver)?;
                }
                for argument in args {
                    self.extract(argument)?;
                }
                Draw::At(self.selector(expression)?)
            }
            IrExpr::MethodCall { receiver, args, .. } => {
                self.receiver(expression, receiver)?;
                for argument in args.into_iter().flatten() {
                    self.extract(argument)?;
                }
                Draw::At(self.selector(expression)?)
            }
            IrExpr::New { args, .. } => {
                for operand in args {
                    self.extract(operand)?;
                }
                Draw::At(self.start(expression)?)
            }
            IrExpr::StringConcat(parts, _) => {
                for part in parts {
                    self.extract(part)?;
                }
                Draw::At(self.start(expression)?)
            }
            IrExpr::NotNullAssert { operand, .. } => {
                self.extract(operand)?;
                Draw::Ordered
            }
            IrExpr::TypeOp {
                op,
                arg,
                same_erased_upper_bound,
                narrowed_operand,
                ..
            } => {
                self.extract(arg)?;
                // A written `is` or `!is` is drawn under its operator. A cast the program checks,
                // written or smart, is stored without being drawn. A coercion is neither.
                let written = match written_type_operator(op) {
                    Some(token) => self.token_after(arg, expression, token)?,
                    None => None,
                };
                // A written `toLong()` and the like is drawn under its name.
                if self
                    .ir
                    .builtin_calls
                    .get(&expression)
                    .is_some_and(|call| call.kind == IrBuiltinCallKind::NumericConversion)
                {
                    return Ok(Draw::At(self.selector(expression)?));
                }
                if let Some(narrowed) = narrowed_operand {
                    self.store_narrowed_operand(expression, narrowed)?;
                }
                match op {
                    IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf => {
                        written.map_or(Draw::Nothing, Draw::At)
                    }
                    IrTypeOp::Cast | IrTypeOp::CastNonNull
                        if written.is_some() || !same_erased_upper_bound =>
                    {
                        Draw::Ordered
                    }
                    IrTypeOp::Cast
                    | IrTypeOp::CastNonNull
                    | IrTypeOp::SafeCast
                    | IrTypeOp::ImplicitCoercion => Draw::Nothing,
                }
            }
            IrExpr::Checked(operation) => {
                let receiver = match &*operation {
                    IrCheckedOperation::PropertyRead {
                        dispatch_receiver,
                        extension_receiver: None,
                        context_arguments,
                        ..
                    } if context_arguments.is_empty() => *dispatch_receiver,
                    operation => {
                        self.source
                            .checked
                            .dependency_property_getter(operation)
                            .ok_or("this operation")?
                            .receiver
                    }
                };
                if let Some(receiver) = receiver {
                    self.receiver(expression, receiver)?;
                }
                Draw::At(self.selector(expression)?)
            }
            _ => return Err("this expression"),
        })
    }

    /// Extract the receiver of the member access at `expression`. An implicit receiver value is
    /// stored like a written one, and not drawn.
    fn receiver(&mut self, expression: ExprId, receiver: ExprId) -> Result<(), &'static str> {
        let selector = self.selector(expression)?;
        let written = self
            .source
            .expression_span(self.ir, receiver)
            .is_some_and(|span| span.lo < selector);
        if written {
            self.extract(receiver)?;
        } else if matches!(self.ir.exprs[receiver as usize], IrExpr::GetValue(_)) {
            self.store(receiver, Draw::Ordered)?;
        }
        Ok(())
    }

    /// The operands of the `compareTo` a comparison of `lhs` with zero was lowered to.
    fn comparison_operands(&self, lhs: ExprId) -> Result<(ExprId, ExprId), &'static str> {
        match &self.ir.exprs[lhs as usize] {
            IrExpr::Call {
                dispatch_receiver: Some(left),
                args,
                ..
            } if args.len() == 1 => Ok((*left, args[0])),
            IrExpr::MethodCall { receiver, args, .. } => match args[..] {
                [Some(right)] => Ok((*receiver, right)),
                _ => Err("this comparison"),
            },
            _ => Err("this comparison"),
        }
    }

    /// How the constant at `expression` is written.
    fn constant_as_written(&self, expression: ExprId) -> Result<WrittenConstant, &'static str> {
        let span = self
            .source
            .expression_span(self.ir, expression)
            .ok_or("an expression without a source position")?;
        self.source
            .text
            .get(span.lo as usize..span.hi as usize)
            .and_then(written_constant)
            .ok_or("a computed constant")
    }

    fn start(&self, expression: ExprId) -> Result<u32, &'static str> {
        self.source
            .expression_span(self.ir, expression)
            .map(|span| span.lo)
            .ok_or("an expression without a source position")
    }

    /// Where a call or member access is drawn: its selector, or its start when unqualified.
    fn selector(&self, expression: ExprId) -> Result<u32, &'static str> {
        self.source
            .call_span(self.ir, expression)
            .map(|span| span.lo)
            .ok_or("an expression without a source position")
    }

    /// Whether `operand` of `expression` is one the lowering added, which has no text of its own.
    fn is_added_operand(&self, operand: ExprId, expression: ExprId) -> bool {
        let span = |expression| self.source.expression_span(self.ir, expression);
        span(operand).is_none_or(|written| Some(written) == span(expression))
    }

    /// Where `token` is written between `lhs` and `rhs`.
    fn operator(&self, lhs: ExprId, rhs: ExprId, token: &str) -> Result<u32, &'static str> {
        self.first_written(lhs, rhs, |span| span.lo, token)
    }

    /// Where `token` is written after `operand`, inside `expression`.
    fn written_between(
        &self,
        operand: ExprId,
        expression: ExprId,
        token: &str,
    ) -> Result<u32, &'static str> {
        self.first_written(operand, expression, |span| span.hi, token)
    }

    /// Where `token` is first written between the end of `after` and `bound` of `until`.
    fn first_written(
        &self,
        after: ExprId,
        until: ExprId,
        bound: fn(crate::diag::Span) -> u32,
        token: &str,
    ) -> Result<u32, &'static str> {
        let span = |expression| {
            self.source
                .expression_span(self.ir, expression)
                .ok_or("an operand without a source position")
        };
        let (from, to) = (span(after)?.hi as usize, bound(span(until)?) as usize);
        // Only closing parentheses and comments can be written before it.
        let text = self.source.text.as_bytes();
        let mut at = from;
        while at < to {
            at = skip_trivia(text, at);
            if text[at..].starts_with(token.as_bytes()) {
                return Ok(at as u32);
            }
            at += 1;
        }
        Err("an operator that is not written between its operands")
    }

    /// A written cast keeps the smart cast of its operand on itself. kotlinc's plugin sees that
    /// smart cast as an operand of its own and stores it first.
    fn store_narrowed_operand(&mut self, cast: ExprId, narrowed: Ty) -> Result<(), &'static str> {
        let IrExpr::TypeOp { arg, .. } = self.ir.exprs[cast as usize] else {
            return Err("this cast");
        };
        let implicit =
            self.ir
                .add_expr(IrExpr::type_op(IrTypeOp::cast_to(narrowed), arg, narrowed));
        self.ir.copy_position(arg, implicit);
        self.store(implicit, Draw::Ordered)?;
        if let IrExpr::TypeOp {
            arg,
            narrowed_operand,
            ..
        } = &mut self.ir.exprs[cast as usize]
        {
            *arg = implicit;
            *narrowed_operand = None;
        }
        Ok(())
    }

    /// The `x in c` or `x !in c` that the `contains` call at `expression` was written as.
    fn containment(&self, expression: ExprId) -> Result<Option<Containment>, &'static str> {
        let IrExpr::Call {
            dispatch_receiver,
            args,
            ..
        } = &self.ir.exprs[expression as usize]
        else {
            return Ok(None);
        };
        let (container, element) = match (*dispatch_receiver, args.as_slice()) {
            (Some(container), &[element]) => (container, element),
            (None, &[container, element]) => (container, element),
            _ => return Ok(None),
        };
        if self.source.expression_span(self.ir, element).is_none() {
            return Ok(None);
        }
        for (token, negated) in [("in", false), ("!in", true)] {
            if let Some(operator) = self.token_after(element, expression, token)? {
                return Ok(Some(Containment {
                    container,
                    element,
                    operator,
                    negated,
                }));
            }
        }
        Ok(None)
    }

    /// Where `token` is written after `operand`, inside `expression`.
    fn token_after(
        &self,
        operand: ExprId,
        expression: ExprId,
        token: &str,
    ) -> Result<Option<u32>, &'static str> {
        let span = |expression| {
            self.source
                .expression_span(self.ir, expression)
                .ok_or("an operand without a source position")
        };
        let (from, to) = (span(operand)?.hi as usize, span(expression)?.hi as usize);
        let text = self.source.text.as_bytes();
        let mut at = from;
        while at < to {
            at = skip_trivia(text, at);
            // Only closing parentheses can stand between the operand and its operator.
            if text.get(at) != Some(&b')') {
                break;
            }
            at += 1;
        }
        // A word operator is not the start of a longer name.
        let word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
        let written = at < to
            && text[at..].starts_with(token.as_bytes())
            && !(token.ends_with(|c: char| c.is_ascii_alphabetic())
                && text.get(at + token.len()).is_some_and(word));
        Ok(written.then_some(at as u32))
    }

    fn type_of(&self, expression: ExprId) -> Result<Ty, &'static str> {
        if let Some(ty) = self.ir.logical_type(expression) {
            return Ok(ty);
        }
        Ok(match &self.ir.exprs[expression as usize] {
            IrExpr::Equality { .. } => Ty::Boolean,
            IrExpr::StringConcat(..) => Ty::String,
            IrExpr::TypeOp {
                op: IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf,
                ..
            } => Ty::Boolean,
            IrExpr::TypeOp { type_operand, .. } => *type_operand,
            IrExpr::Const(constant) => match constant {
                IrConst::Boolean(_) => Ty::Boolean,
                IrConst::Byte(_) => Ty::Byte,
                IrConst::Short(_) => Ty::Short,
                IrConst::Int(_) => Ty::Int,
                IrConst::Long(_) => Ty::Long,
                IrConst::Float(_) => Ty::Float,
                IrConst::Double(_) => Ty::Double,
                IrConst::Char(_) => Ty::Char,
                IrConst::String(_) => Ty::String,
                IrConst::UByte(_) => Ty::UByte,
                IrConst::UShort(_) => Ty::UShort,
                IrConst::UInt(_) => Ty::UInt,
                IrConst::ULong(_) => Ty::ULong,
                IrConst::Null => return Err("a `null` operand"),
            },
            _ => return Err("an expression of a type it does not record"),
        })
    }

    /// The diagram of the call at `call`, as the value of a `() -> String` body whose parameters
    /// are the drawn values.
    pub fn message(
        &mut self,
        call: crate::diag::Span,
        prefix: Vec<ExprId>,
        values: ValuesIn,
    ) -> ExprId {
        let pieces = diagram::render(self.source.text, call, &self.marks);
        let mut parts = prefix;
        for piece in pieces {
            let part = match piece {
                Piece::Text(text) => {
                    // kotlinc's IR keeps neighbouring constants of a concatenation as one.
                    let written =
                        parts
                            .last()
                            .and_then(|&last| match &self.ir.exprs[last as usize] {
                                IrExpr::Const(IrConst::String(written)) => Some(written.clone()),
                                _ => None,
                            });
                    let text = match written {
                        Some(written) => {
                            parts.pop();
                            crate::kt_string::KtString::from_units(
                                written.units().chain(text.encode_utf16()).collect(),
                            )
                        }
                        None => text.as_str().into(),
                    };
                    IrExpr::Const(IrConst::String(text))
                }
                Piece::Value(value) => IrExpr::GetValue(match values {
                    ValuesIn::Lambda => value as u32,
                    ValuesIn::Caller => self.values[value].0,
                }),
            };
            parts.push(self.ir.add_expr(part));
        }
        self.ir.add_expr(IrExpr::StringConcat(
            parts,
            crate::ir::IrConcatForm::Template,
        ))
    }
}

/// The name of the infix function a primitive operation was written as.
fn infix_function(op: IrBinOp) -> Option<&'static str> {
    match op {
        IrBinOp::BitAnd => Some("and"),
        IrBinOp::BitOr => Some("or"),
        IrBinOp::BitXor => Some("xor"),
        IrBinOp::Shl => Some("shl"),
        IrBinOp::Shr => Some("shr"),
        IrBinOp::Ushr => Some("ushr"),
        _ => None,
    }
}

/// Where a diagram reads the values it draws.
#[derive(Clone, Copy)]
pub(super) enum ValuesIn {
    /// The parameters of the message lambda, which captures them.
    Lambda,
    /// The caller's locals that hold them.
    Caller,
}

/// How the source spells a type operation that it can write.
fn written_type_operator(op: IrTypeOp) -> Option<&'static str> {
    match op {
        IrTypeOp::InstanceOf => Some("is"),
        IrTypeOp::NotInstanceOf => Some("!is"),
        IrTypeOp::Cast | IrTypeOp::CastNonNull => Some("as"),
        // `as?` is lowered to a branch before it reaches a plugin.
        IrTypeOp::SafeCast | IrTypeOp::ImplicitCoercion => None,
    }
}
