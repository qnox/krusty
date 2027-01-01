//! JVM 21 type switches use an ordered class bootstrap to dispatch checked type tests.

use super::*;

pub(super) struct TypeDispatch {
    /// Bootstrap arguments in checked branch order. Repeated and overlapping types retain their
    /// own indices so the bootstrap chooses the first matching type.
    types: Vec<(u32, krusty::types::Ty)>,
    cases: Vec<(i32, usize)>,
}

struct TypeClause {
    read: u32,
    target: Option<(u32, krusty::types::Ty)>,
    matches_null: bool,
}

impl Emitter<'_> {
    pub(super) fn type_switch_plan(&self, branches: &[(Option<u32>, u32)]) -> Option<SwitchPlan> {
        let mut subject = None;
        let mut types = Vec::new();
        let mut cases = Vec::new();
        let mut bodies = Vec::new();
        let mut default = None;
        let mut has_null = false;
        let mut clauses = Vec::new();
        for (index, &(condition, body)) in branches.iter().enumerate() {
            let Some(condition) = condition else {
                if index + 1 != branches.len() {
                    return None;
                }
                default = Some(body);
                continue;
            };
            self.switch_clauses(condition, &mut clauses);
            let branch = bodies.len();
            let previous_cases = cases.len();
            for clause in clauses.drain(..) {
                let TypeClause {
                    read,
                    target,
                    matches_null,
                } = self.type_switch_clause(clause)?;
                let IrExpr::GetValue(variable) = *self.ir.expr(read) else {
                    return None;
                };
                match subject {
                    None => subject = Some((variable, read)),
                    Some((previous, _)) if previous == variable => {}
                    Some(_) => return None,
                }
                if let Some(target) = target {
                    cases.push((i32::try_from(types.len()).ok()?, branch));
                    types.push(target);
                }
                if matches_null && !has_null {
                    cases.push((-1, branch));
                    has_null = true;
                }
            }
            if previous_cases != cases.len() {
                bodies.push(body);
            }
        }

        let (_, subject) = subject?;
        let minimum_types = if has_null { 1 } else { 2 };
        if types.len() < minimum_types || !self.value_ty(subject).is_reference() {
            return None;
        }
        Some(SwitchPlan {
            subject,
            literal_subject_line: None,
            switch_line: None,
            dispatch: Dispatch::Type(TypeDispatch { types, cases }),
            bodies,
            default,
            no_branch_matched: None,
        })
    }

    fn type_switch_clause(&self, clause: u32) -> Option<TypeClause> {
        if let Some((read, target)) = self.type_switch_instance(clause) {
            return Some(TypeClause {
                read,
                target: Some((clause, target)),
                matches_null: false,
            });
        }
        if let Some(read) = self.type_switch_null_read(clause, IrBinOp::Eq) {
            return Some(TypeClause {
                read,
                target: None,
                matches_null: true,
            });
        }
        // Common IR has already expanded a nullable type test. Its private temporary can be
        // skipped when it just reads the same subject the dispatch will load.
        let (condition, temporary) = match self.ir.expr(clause) {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => {
                let [declaration] = stmts.as_slice() else {
                    return None;
                };
                if !self.ir.safe_cast_temporaries.contains(declaration) {
                    return None;
                }
                let IrExpr::Variable {
                    index,
                    init: Some(initializer),
                    ..
                } = self.ir.expr(*declaration)
                else {
                    return None;
                };
                (*value, Some((*index, *initializer)))
            }
            _ => (clause, None),
        };
        let IrExpr::When { branches, origin } = self.ir.expr(condition) else {
            return None;
        };
        let [(Some(null_check), null_result), (None, instance)] = branches.as_slice() else {
            return None;
        };
        if !matches!(
            self.ir.expr(*null_result),
            IrExpr::Const(IrConst::Boolean(true))
        ) {
            return None;
        }
        let null_read = self
            .type_switch_null_read(*null_check, IrBinOp::Eq)
            .or_else(|| {
                if *origin == krusty::ir::IrWhenOrigin::Synthesized {
                    self.type_switch_null_read(*null_check, IrBinOp::RefEq)
                } else {
                    None
                }
            })?;
        let (instance_read, target) = self.type_switch_instance(*instance)?;
        let (IrExpr::GetValue(null_slot), IrExpr::GetValue(instance_slot)) =
            (self.ir.expr(null_read), self.ir.expr(instance_read))
        else {
            return None;
        };
        if null_slot != instance_slot {
            return None;
        }
        let read = match temporary {
            Some((slot, initializer)) if slot == *instance_slot => initializer,
            Some(_) => return None,
            None => instance_read,
        };
        Some(TypeClause {
            read,
            target: Some((*instance, target)),
            matches_null: true,
        })
    }

    fn type_switch_instance(&self, condition: u32) -> Option<(u32, krusty::types::Ty)> {
        let IrExpr::TypeOp {
            op: IrTypeOp::InstanceOf,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(condition)
        else {
            return None;
        };
        // Reified checks and Kotlin TypeIntrinsics cannot be expressed as Class.isInstance.
        if self.ir.type_check_role(type_operand).is_some()
            || matches!(type_operand.kind(), TyKind::TyParam(..))
            || type_operand.is_nullable()
        {
            return None;
        }
        Some((self.instance_check_operand(arg), type_operand))
    }

    fn type_switch_null_read(&self, condition: u32, equality: IrBinOp) -> Option<u32> {
        let (left, right) = match *self.ir.expr(condition) {
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } | IrExpr::Equality { op, lhs, rhs, .. }
                if op == equality =>
            {
                (lhs, rhs)
            }
            _ => return None,
        };
        match (self.ir.expr(left), self.ir.expr(right)) {
            (_, IrExpr::Const(IrConst::Null)) => Some(self.instance_check_operand(left)),
            (IrExpr::Const(IrConst::Null), _) => Some(self.instance_check_operand(right)),
            _ => None,
        }
    }

    pub(super) fn emit_type_dispatch(
        &mut self,
        subject: u32,
        (types, switch_line): (&TypeDispatch, Option<u32>),
        branch_labels: &[Label],
        default: Label,
        code: &mut CodeBuilder,
    ) {
        self.emit_switch_subject(subject, code);
        code.push_int(0, self.cw);
        let args = types
            .types
            .iter()
            .map(|&(operation, target)| {
                let internal = self.type_operation_class_name(operation, target);
                self.cw.class_ref(&internal)
            })
            .collect();
        let handle = self.cw.method_handle_static(
            "java/lang/runtime/SwitchBootstraps",
            "typeSwitch",
            "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;\
             [Ljava/lang/Object;)Ljava/lang/invoke/CallSite;",
        );
        let bootstrap = self.cw.add_bootstrap(handle, args);
        let invocation = self
            .cw
            .invoke_dynamic(bootstrap, "typeSwitch", "(Ljava/lang/Object;I)I");
        code.invokedynamic(invocation, 2, 1);
        if let Some(line) = switch_line {
            code.mark_line(line);
        }
        let cases: Vec<_> = types
            .cases
            .iter()
            .map(|&(key, branch)| (key, branch_labels[branch]))
            .collect();
        emit_int_switch(&cases, default, code);
    }
}
