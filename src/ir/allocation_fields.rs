//! Replacing an object that never leaves its function by its fields.
//!
//! A local bound to an [`IrExpr::Allocation`] whose every use is a read or a write of one of its
//! own fields has no identity anyone can observe: nothing compares it, passes it, stores it or
//! calls a member on it. Each field becomes a local of the function, set to the field's zero where
//! the allocation was, and a field access becomes an access of that local. The writes keep their
//! order and their operands, so the effects of the expanded constructor and of every update the
//! function makes stay exactly where they were.
//!
//! The pass decides from the IR alone. An allocation with any other use, a class with a
//! superclass, or a field it cannot give a zero keeps its object.

use super::{ClassId, ExprId, IrConst, IrExpr, IrFile};
use crate::fx_hash::{HashMap, HashSet};
use crate::types::Ty;

impl IrFile {
    /// Replace each allocation of a function that is only read and written through its fields by
    /// locals holding those fields. Returns how many allocations it replaced.
    pub fn replace_allocations_by_fields(&mut self) -> usize {
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut replaced = 0;
        for function in 0..self.functions.len() {
            let Some(body) = self.functions[function].body else {
                continue;
            };
            if suspend.contains(&(function as u32)) {
                continue;
            }
            let arity = self.functions[function].params.len()
                + usize::from(self.functions[function].dispatch_receiver.is_some());
            replaced += self.replace_allocations_in(body, arity);
        }
        replaced
    }

    fn replace_allocations_in(&mut self, body: ExprId, arity: usize) -> usize {
        let uses = BodyUses::of(self, body);
        let mut next_slot = uses.next_slot(arity);
        let mut plans = Vec::new();
        for (&slot, declaration) in &uses.declarations {
            let Some((variable, allocation)) = *declaration else {
                continue;
            };
            let IrExpr::Allocation { class } = self.expr(allocation) else {
                continue;
            };
            if uses.reassigned.contains(&slot) {
                continue;
            }
            let Some(accesses) = self.field_accesses_only(&uses, slot, *class) else {
                continue;
            };
            let Some(zeroes) = self.field_zeroes(*class) else {
                continue;
            };
            plans.push((variable, *class, zeroes, accesses, next_slot));
            next_slot += self.classes[*class as usize].fields.len() as u32;
        }
        let replaced = plans.len();
        for (variable, class, zeroes, accesses, first_slot) in plans {
            let mut declarations = Vec::new();
            for (index, (ty, zero)) in zeroes.into_iter().enumerate() {
                let init = self.add_expr(IrExpr::Const(zero));
                declarations.push(self.add_expr(IrExpr::Variable {
                    index: first_slot + index as u32,
                    ty,
                    init: Some(init),
                    named: false,
                }));
            }
            self.exprs[variable as usize] = IrExpr::Block {
                stmts: declarations,
                value: None,
            };
            for access in accesses {
                let slot = first_slot + access.field;
                self.exprs[access.node as usize] = match access.written {
                    Some(value) => IrExpr::SetValue { var: slot, value },
                    None => IrExpr::GetValue(slot),
                };
            }
            let _ = class;
        }
        replaced
    }

    /// Every use of `slot` as a read or write of a field of `class`, or `None` when any use is
    /// anything else.
    fn field_accesses_only(
        &self,
        uses: &BodyUses,
        slot: u32,
        class: ClassId,
    ) -> Option<Vec<FieldAccess>> {
        let mut accesses = Vec::new();
        for &read in uses.reads.get(&slot).into_iter().flatten() {
            for &holder in uses.parents.get(&read)? {
                match self.expr(holder) {
                    IrExpr::GetField {
                        receiver,
                        class: owner,
                        index,
                    } if *receiver == read && *owner == class => accesses.push(FieldAccess {
                        node: holder,
                        field: *index,
                        written: None,
                    }),
                    IrExpr::SetField {
                        receiver,
                        class: owner,
                        index,
                        value,
                    } if *receiver == read && *owner == class && *value != read => {
                        accesses.push(FieldAccess {
                            node: holder,
                            field: *index,
                            written: Some(*value),
                        })
                    }
                    _ => return None,
                }
            }
        }
        Some(accesses)
    }

    /// The type and zero value of each field of `class`, when the class stands directly under
    /// `Any` and every field has one.
    fn field_zeroes(&self, class: ClassId) -> Option<Vec<(Ty, IrConst)>> {
        let declaration = &self.classes[class as usize];
        if declaration.superclass != crate::types::TypeName::from("kotlin/Any") {
            return None;
        }
        declaration
            .fields
            .iter()
            .map(|field| {
                let zero = match field.ty {
                    Ty::Boolean => IrConst::Boolean(false),
                    Ty::Int => IrConst::Int(0),
                    Ty::Long => IrConst::Long(0),
                    Ty::Double => IrConst::Double(0.0),
                    ty if ty.is_reference() => IrConst::Null,
                    _ => return None,
                };
                Some((field.ty, zero))
            })
            .collect()
    }
}

struct FieldAccess {
    node: ExprId,
    field: u32,
    /// The value a write stores; `None` for a read.
    written: Option<ExprId>,
}

/// What one walk over a body learns about its locals.
struct BodyUses {
    /// Each local's declaration (the node and its initializer), `None` when declared twice or
    /// without an initializer.
    declarations: HashMap<u32, Option<(ExprId, ExprId)>>,
    reads: HashMap<u32, Vec<ExprId>>,
    parents: HashMap<ExprId, Vec<ExprId>>,
    reassigned: HashSet<u32>,
}

impl BodyUses {
    fn of(ir: &IrFile, body: ExprId) -> BodyUses {
        let mut uses = BodyUses {
            declarations: HashMap::default(),
            reads: HashMap::default(),
            parents: HashMap::default(),
            reassigned: HashSet::default(),
        };
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(parent) = pending.pop() {
            if !seen.insert(parent) {
                continue;
            }
            match ir.expr(parent) {
                IrExpr::Variable { index, init, .. } => {
                    let declaration = init.map(|init| (parent, init));
                    let twice = uses.declarations.contains_key(index);
                    uses.declarations
                        .insert(*index, if twice { None } else { declaration });
                }
                IrExpr::SetValue { var, .. } => {
                    uses.reassigned.insert(*var);
                }
                _ => {}
            }
            crate::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                if let IrExpr::GetValue(slot) = ir.expr(child) {
                    uses.reads.entry(*slot).or_default().push(child);
                }
                uses.parents.entry(child).or_default().push(parent);
                pending.push(child);
            });
        }
        uses
    }

    /// A slot no parameter or declared local uses.
    fn next_slot(&self, arity: usize) -> u32 {
        let declared = self.declarations.keys().max().map_or(0, |slot| slot + 1);
        let read = self.reads.keys().max().map_or(0, |slot| slot + 1);
        declared.max(read).max(arity as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::test_support::blank_class;
    use crate::ir::IrFunction;

    /// `class Counter(var n: Int, var tag: Any?)` and a function body built from `statements`
    /// (the allocation is local 0) ending in `value`.
    fn counter_function(
        build: impl FnOnce(&mut IrFile, ClassId, ExprId) -> (Vec<ExprId>, Option<ExprId>),
    ) -> (IrFile, ExprId) {
        let mut file = IrFile::default();
        let mut class = blank_class("Counter");
        class
            .fields
            .push(crate::ir::IrField::new("n".to_string(), Ty::Int));
        class.fields.push(crate::ir::IrField::new(
            "tag".to_string(),
            Ty::nullable(Ty::obj("kotlin/Any")),
        ));
        let class = file.add_class(class);
        let allocation = file.add_expr(IrExpr::Allocation { class });
        let counter = file.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::obj("Counter"),
            init: Some(allocation),
            named: false,
        });
        let (mut statements, value) = build(&mut file, class, counter);
        statements.insert(0, counter);
        let body = file.add_expr(IrExpr::Block {
            stmts: statements,
            value,
        });
        file.add_fun(IrFunction {
            name: "f".to_string(),
            params: vec![],
            ret: Ty::Int,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        (file, counter)
    }

    #[test]
    fn an_object_only_read_and_written_through_its_fields_becomes_locals() {
        let mut stored = 0;
        let mut read = 0;
        let (mut file, counter) = counter_function(|file, class, _| {
            let object = file.add_expr(IrExpr::GetValue(0));
            let five = file.add_expr(IrExpr::Const(IrConst::Int(5)));
            stored = file.add_expr(IrExpr::SetField {
                receiver: object,
                class,
                index: 0,
                value: five,
            });
            let again = file.add_expr(IrExpr::GetValue(0));
            read = file.add_expr(IrExpr::GetField {
                receiver: again,
                class,
                index: 0,
            });
            (vec![stored], Some(read))
        });
        assert_eq!(file.replace_allocations_by_fields(), 1);
        let IrExpr::Block { stmts, .. } = file.expr(counter) else {
            panic!("the declaration becomes the field declarations");
        };
        let slots = stmts
            .iter()
            .map(|&statement| match file.expr(statement) {
                IrExpr::Variable { index, ty, .. } => (*index, *ty),
                other => panic!("a field declaration, got {other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            slots,
            [(1, Ty::Int), (2, Ty::nullable(Ty::obj("kotlin/Any")))]
        );
        assert!(matches!(file.expr(stored), IrExpr::SetValue { var: 1, .. }));
        assert!(matches!(file.expr(read), IrExpr::GetValue(1)));
    }

    #[test]
    fn an_object_that_is_passed_on_keeps_its_allocation() {
        let (mut file, counter) = counter_function(|file, _, _| {
            let object = file.add_expr(IrExpr::GetValue(0));
            let returned = file.add_expr(IrExpr::Return(Some(object)));
            (vec![returned], None)
        });
        assert_eq!(file.replace_allocations_by_fields(), 0);
        assert!(matches!(file.expr(counter), IrExpr::Variable { .. }));
    }

    #[test]
    fn an_object_that_is_reassigned_keeps_its_allocation() {
        let (mut file, _) = counter_function(|file, _, _| {
            let other = file.add_expr(IrExpr::Allocation { class: 0 });
            let assign = file.add_expr(IrExpr::SetValue {
                var: 0,
                value: other,
            });
            (vec![assign], None)
        });
        assert_eq!(file.replace_allocations_by_fields(), 0);
    }
}
