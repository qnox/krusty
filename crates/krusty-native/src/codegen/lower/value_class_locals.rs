//! Locals that only carry a value class through a reference type.
//!
//! kotlinc's inliner keeps an inlined generic function's parameter at its erasure, so
//! `Duration(raw).apply { … }` holds the new value in a temporary typed `Any?` and casts it back
//! to `Duration` wherever it reads it. A value class is its underlying value on this target, and
//! the reference type makes that value a box: an allocation per construction, read straight back.
//!
//! A local declared at a reference type whose every read is a cast to the one value class it was
//! given never shows the box to anything, so it is stored as the value. The analysis is one walk
//! over the body's value namespace and decides only from the IR the lowering already has.

use super::*;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, IrTypeOp};

/// A local stored as the value class it carries instead of the reference type it is declared at.
#[derive(Clone, Copy)]
pub(super) struct ValueClassLocal {
    /// The value class, at the type it is stored at.
    pub(super) ty: Ty,
    /// What the local is initialized from, without the casts that only widen it to a reference.
    pub(super) init: ExprId,
}

impl BodyLowering<'_, '_, '_> {
    /// Record the locals of the body `root` that carry a value class and nothing else.
    pub(super) fn record_value_class_locals(&mut self, root: ExprId) {
        let ir = self.file.ir;
        let expressions = krusty::ir::value_namespace_expressions(ir, root);
        let mut declarations: HashMap<u32, Option<(ExprId, Ty, ExprId)>> = HashMap::default();
        let mut reassigned: HashSet<u32> = HashSet::default();
        let mut reads: HashMap<u32, Vec<(ExprId, ExprId)>> = HashMap::default();
        for &parent in &expressions {
            match ir.expr(parent) {
                IrExpr::Variable {
                    index,
                    ty,
                    init: Some(init),
                    ..
                } => {
                    // A slot declared twice is not one local.
                    let declared = Some((parent, *ty, *init));
                    declarations
                        .entry(*index)
                        .and_modify(|existing| *existing = None)
                        .or_insert(declared);
                }
                IrExpr::Variable { index, .. } => {
                    declarations.insert(*index, None);
                }
                IrExpr::SetValue { var, .. } => {
                    reassigned.insert(*var);
                }
                _ => {}
            }
            krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                if let IrExpr::GetValue(slot) = ir.expr(child) {
                    reads.entry(*slot).or_default().push((child, parent));
                }
            });
        }
        // Optimistically assume every local that could carry a value class does, then drop the
        // ones a read or an initializer disproves until nothing changes: a local initialized from
        // another candidate is only as good as that candidate.
        let mut candidates: HashMap<u32, ValueClassLocal> = HashMap::default();
        for (&slot, declaration) in &declarations {
            let Some((decl, declared, init)) = *declaration else {
                continue;
            };
            if reassigned.contains(&slot)
                || declared.non_null() != any().non_null()
                || self.file.ir.erased_inline_declaration_type(decl).is_some()
                || self.file.ir.deferred_local_types.contains_key(&decl)
                || self.file.inert_singleton_bindings.contains(&decl)
            {
                continue;
            }
            let init = self.widened_from(init);
            let value = match ir.expr(init) {
                IrExpr::GetValue(_) => Some(any()),
                _ => self.carried_value_class(init),
            };
            // A local read from another candidate takes that candidate's class below.
            if let Some(ty) = value {
                candidates.insert(slot, ValueClassLocal { ty, init });
            }
        }
        loop {
            let mut changed = false;
            for slot in candidates.keys().copied().collect::<Vec<_>>() {
                let local = candidates[&slot];
                let source_ty = match ir.expr(local.init) {
                    IrExpr::GetValue(source) => candidates
                        .get(source)
                        .map(|source| source.ty)
                        .filter(|ty| *ty != any()),
                    _ => Some(local.ty),
                };
                let reads_agree = source_ty.is_some_and(|ty| {
                    reads
                        .get(&slot)
                        .into_iter()
                        .flatten()
                        .all(|&(read, parent)| {
                            self.casts_to(parent, read, ty)
                                || self.initializes_candidate(parent, read, &candidates)
                        })
                });
                match source_ty {
                    Some(ty) if reads_agree => {
                        if candidates[&slot].ty != ty {
                            candidates.get_mut(&slot).expect("a candidate").ty = ty;
                            changed = true;
                        }
                    }
                    _ => {
                        candidates.remove(&slot);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.value_class_locals.extend(candidates);
    }

    /// `init` without the conversions that only widen it to a reference type.
    fn widened_from(&self, mut init: ExprId) -> ExprId {
        while let IrExpr::TypeOp {
            op: IrTypeOp::Cast | IrTypeOp::CastNonNull | IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.file.ir.expr(init)
        {
            if type_operand.non_null() != any().non_null() {
                break;
            }
            init = *arg;
        }
        init
    }

    /// The value class `expression` is, when it is a value of one carried as its value.
    fn carried_value_class(&self, expression: ExprId) -> Option<Ty> {
        let physical = self.physical_type(expression)?;
        let classifier = self.file.values.unboxed(physical)?;
        let value = Ty::obj_name(classifier);
        (physical == value).then_some(value)
    }

    /// Whether `parent` casts the read `read` to exactly the value class `ty`.
    fn casts_to(&self, parent: ExprId, read: ExprId, ty: Ty) -> bool {
        matches!(
            self.file.ir.expr(parent),
            IrExpr::TypeOp {
                op: IrTypeOp::Cast | IrTypeOp::CastNonNull | IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if *arg == read && *type_operand == ty
        )
    }

    /// Whether the read `read` is what a candidate local is initialized from.
    fn initializes_candidate(
        &self,
        parent: ExprId,
        read: ExprId,
        candidates: &HashMap<u32, ValueClassLocal>,
    ) -> bool {
        matches!(
            self.file.ir.expr(parent),
            IrExpr::Variable { index, init: Some(init), .. }
                if *init == read && candidates.contains_key(index)
        )
    }
}
