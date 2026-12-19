//! `ProgressionLoopHeader`: the loop's variables and control flow for a built header.

use crate::ir::{ExprId, IrBinOp, IrConst, IrExpr, IrTypeOp};
use crate::types::Ty;

use super::header::{LoopVariables, ProgressionHeader};
use super::{constant_value, is_unsigned, CountedLoop, CounterLoopStyle, Operand, Realizer};

impl Realizer<'_> {
    /// Declare the induction variable, `last` and `step` in kotlinc's order, then build the loop
    /// shape the header calls for. The result replaces the checked loop node.
    pub(super) fn progression_loop(&mut self, lp: CountedLoop) -> IrExpr {
        let CountedLoop {
            variable,
            variable_name,
            variable_ty,
            destructuring_container,
            counter: ty,
            source,
            body,
            label,
            with_index,
        } = lp;
        let header = self.progression_header(&source, ty);
        let first_constant = constant_value(self.ir, header.first.value);
        let can_overflow = header.can_overflow(self.ir);
        let java_like = self.style == CounterLoopStyle::JavaLike && !header.last_is_inclusive;
        // The guarded do-while steps the induction variable before the body, so the loop variable is
        // a copy of it. The other shapes step after the body and use the induction variable as the
        // loop variable, except over unsigned elements, the element of a `withIndex()` loop,
        // destructuring-container loops, and explicit supertype/nullable loop variables, which
        // kotlinc always copies.
        let steps_first = self.style == CounterLoopStyle::JavaLike && !can_overflow && !java_like;
        let separate_loop_variable = steps_first
            || is_unsigned(ty)
            || with_index.is_some()
            || destructuring_container
            || variable_ty != ty;
        let index = with_index
            .as_ref()
            .map(|with_index| self.loop_index(with_index, &header, ty, first_constant));
        let mut statements = header.prelude.clone();
        let first = self.element_value(header.first.value, ty);
        let (induction, induction_declaration) = if separate_loop_variable {
            let slot = match &index {
                Some(index) if index.is_counter => index.slot,
                _ => self.allocate_temporary(),
            };
            let declaration = self.add(IrExpr::Variable {
                index: slot,
                ty,
                init: Some(first),
                named: false,
            });
            (slot, declaration)
        } else {
            let declaration = self.loop_variable_declaration(
                variable,
                variable_name.as_deref(),
                ty,
                first,
                !destructuring_container,
            );
            (variable, declaration)
        };
        // The loop reads an unsigned `last` through a representation coercion, and a `Char` one
        // held as an `Int` through its narrowing, so kotlinc copies anything but a constant.
        let last = self.element_value(header.last.value, ty);
        let last_operand = Operand {
            value: last,
            can_change: header.last.can_change || last != header.last.value,
        };
        let mut last_statements = Vec::new();
        let (_, last) = self.loop_temporary(last_operand, ty, &mut last_statements);
        if header.is_reversed {
            statements.extend(last_statements);
            statements.push(induction_declaration);
        } else {
            statements.push(induction_declaration);
            statements.extend(last_statements);
        }
        let (_, step) = self.loop_temporary(header.step, header.step_ty, &mut statements);
        if let Some(index) = &index {
            statements.extend(index.declaration);
        }
        let variables = LoopVariables {
            induction,
            last,
            step,
        };
        let increment = self.increment_induction_variable(&variables, ty);
        // `val loopVariable = inductionVar` opening the body, when the two are apart, after what a
        // `withIndex()` loop binds from its index.
        let (loop_variable, iteration) = match index {
            Some(index) => self.with_index_iteration(
                index,
                induction,
                (variable, variable_name.as_deref()),
                ty,
                can_overflow,
            ),
            None if separate_loop_variable => {
                let current = self.add_checked(IrExpr::GetValue(induction), ty);
                let initializer = if variable_ty != ty {
                    self.add_checked(
                        IrExpr::type_op(IrTypeOp::ImplicitCoercion, current, variable_ty),
                        variable_ty,
                    )
                } else {
                    current
                };
                let declaration = self.loop_variable_declaration(
                    variable,
                    variable_name.as_deref(),
                    variable_ty,
                    initializer,
                    !destructuring_container,
                );
                (variable, vec![declaration])
            }
            None => (induction, Vec::new()),
        };
        let body = if steps_first || iteration.is_empty() {
            body
        } else {
            let mut stmts = iteration.clone();
            stmts.push(body);
            self.add(IrExpr::Block { stmts, value: None })
        };
        let loop_expression = if can_overflow {
            // The induction variable can overflow past an inclusive bound, so the loop leaves by
            // comparing the loop variable with `last` before stepping, and the entry test guards
            // the whole loop.
            let current = self.add(IrExpr::GetValue(loop_variable));
            let current = if variable_ty != ty && with_index.is_none() {
                self.ir.set_logical_type(current, variable_ty);
                self.add_checked(IrExpr::type_op(IrTypeOp::ImplicitCoercion, current, ty), ty)
            } else {
                current
            };
            let at_last = self.add(IrExpr::primitive_bin_op(IrBinOp::Eq, current, last));
            let leave = self.add(IrExpr::Break {
                label: Some(label.clone()),
            });
            let guard = self.add(IrExpr::When {
                branches: vec![(Some(at_last), leave)],
                origin: crate::ir::IrWhenOrigin::Synthesized,
            });
            let update = self.add(IrExpr::Block {
                stmts: vec![guard, increment],
                value: None,
            });
            if self.style == CounterLoopStyle::PreTested {
                let condition = header.condition(self, &variables);
                self.add(IrExpr::While {
                    cond: condition,
                    body,
                    update: Some(update),
                    post_test: false,
                    label: Some(label),
                    inline_return_frame: false,
                })
            } else {
                let always = self.add(IrExpr::Const(IrConst::Boolean(true)));
                let repeat = self.add(IrExpr::While {
                    cond: always,
                    body,
                    update: Some(update),
                    post_test: true,
                    label: Some(label),
                    inline_return_frame: false,
                });
                self.guarded_unless_entered(&header, &variables, first_constant, repeat)
            }
        } else if java_like || self.style == CounterLoopStyle::PreTested {
            let condition = header.condition(self, &variables);
            self.add(IrExpr::While {
                cond: condition,
                body,
                update: Some(increment),
                post_test: false,
                label: Some(label),
                inline_return_frame: false,
            })
        } else {
            // `val loopVariable = inductionVar; inductionVar += step; body` while the bound holds.
            let mut stmts = iteration;
            stmts.extend([increment, body]);
            let body = self.add(IrExpr::Block { stmts, value: None });
            let condition = header.condition(self, &variables);
            let repeat = self.add(IrExpr::While {
                cond: condition,
                body,
                update: None,
                post_test: true,
                label: Some(label),
                inline_return_frame: false,
            });
            // kotlinc keeps this loop's `FOR_LOOP_INNER_WHILE` origin (the overflow-guarded one
            // above takes `doWhileCounterLoopOrigin`), so its body's locals outlive the condition.
            self.ir.for_loop_next_loops.insert(repeat);
            self.guarded_unless_entered(&header, &variables, first_constant, repeat)
        };
        statements.push(loop_expression);
        IrExpr::Block {
            stmts: statements,
            value: None,
        }
    }

    /// `if (<entry condition>) <loop>`. kotlinc folds an `Int`-sized comparison between two
    /// constants before emission, so a guard that always holds disappears; a `Long` comparison
    /// (`lcmp`) is not folded.
    fn guarded_unless_entered(
        &mut self,
        header: &ProgressionHeader,
        variables: &LoopVariables,
        first_constant: Option<i64>,
        repeat: ExprId,
    ) -> ExprId {
        let last_constant = constant_value(self.ir, variables.last)
            .filter(|_| !matches!(header.ty, Ty::Long | Ty::UInt | Ty::ULong));
        let entered = first_constant
            .zip(last_constant)
            .and_then(|(first, last)| header.holds_between(first, last));
        if entered == Some(true) {
            return repeat;
        }
        let entry = header.condition(self, variables);
        self.add(IrExpr::When {
            branches: vec![(Some(entry), repeat)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        })
    }

    /// `inductionVar += step`; a `Char` induction variable is narrowed back after the `Int` add.
    fn increment_induction_variable(&mut self, variables: &LoopVariables, ty: Ty) -> ExprId {
        let current = self.add(IrExpr::GetValue(variables.induction));
        let step = IrExpr::primitive_bin_op(IrBinOp::Add, current, variables.step);
        // The signed addition Kotlin promotes the variable to: an unsigned progression steps its
        // signed carrier, as `UInt.plus` adds the `Int` it wraps.
        let sum = match ty {
            Ty::Long | Ty::ULong => Ty::Long,
            _ => Ty::Int,
        };
        let stepped = self.add_checked(step, sum);
        let stepped = if ty == Ty::Char {
            self.range_bound(stepped, ty)
        } else {
            stepped
        };
        self.add(IrExpr::SetValue {
            var: variables.induction,
            value: stepped,
        })
    }
}
