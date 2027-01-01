//! Semantic non-null facts needed before bytecode constants are interned.
//!
//! The finished-method CFG pass removes guards made redundant only by emitted control flow. This
//! earlier boundary answers a different question: whether checked IR already guarantees that the
//! cast operand cannot be null. Avoiding the guard here also avoids dead diagnostic strings and
//! method references in the class pool, which is part of kotlinc byte equality.

use krusty::fx_hash::{HashMap, HashSet};

use krusty::ir::{IrExpr, IrFile, IrTypeOp};

use super::Emitter;

/// Every value stored into each semantic local of one emitted body.
#[derive(Default)]
pub(super) struct ValueStores {
    stores: HashMap<u32, Vec<Store>>,
    /// The locals a spliced lambda's value parameters were bound to. kotlinc compiles the lambda
    /// as a function of its own, so a parameter is no `IrVariable` its cast could prove non-null.
    lambda_parameters: HashSet<u32>,
}

/// One value stored into a semantic local.
#[derive(Clone, Copy)]
struct Store {
    value: u32,
    /// A declaration's initializer is adapted to the local's slot type before the store; an
    /// assignment stores the value as emitted.
    adapted: bool,
}

impl ValueStores {
    /// Collect stores reachable inside one body. A lambda owns its own value-index domain; only its
    /// capture expressions belong to the enclosing body's proof.
    pub(super) fn collect(ir: &IrFile, roots: &[u32]) -> Self {
        let mut stores = Self::default();
        let mut seen = HashSet::default();
        let mut pending = roots.to_vec();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            match ir.expr(expression) {
                IrExpr::Variable { index, init, .. } => {
                    if matches!(
                        ir.debug_local_provenance(expression),
                        Some(
                            krusty::ir::IrDebugLocalProvenance::InlineLambdaParameter { .. }
                                | krusty::ir::IrDebugLocalProvenance::InlineLambdaReceiver { .. }
                        )
                    ) {
                        stores.lambda_parameters.insert(*index);
                    }
                    stores
                        .stores
                        .entry(*index)
                        .or_default()
                        .extend(init.iter().map(|&value| Store {
                            value,
                            adapted: true,
                        }));
                }
                IrExpr::SetValue { var, value } => {
                    stores.stores.entry(*var).or_default().push(Store {
                        value: *value,
                        adapted: false,
                    });
                }
                _ => {}
            }
            match ir.expr(expression) {
                IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().copied()),
                _ => krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| {
                    pending.push(child)
                }),
            }
        }
        stores
    }

    fn values(&self, value: u32) -> Option<&[Store]> {
        self.stores.get(&value).map(Vec::as_slice)
    }
}

impl Emitter<'_> {
    /// Whether checked IR itself proves this operand non-null.
    pub(super) fn semantic_non_null(&self, expression: u32) -> bool {
        self.semantic_non_null_within(
            expression,
            false,
            &mut HashSet::default(),
            &mut HashSet::default(),
        )
    }

    /// `bare` is set beneath a lambda parameter: kotlinc's null check on the cast cannot rest on
    /// a `!!` the lambda's caller wrote, which only its bytecode optimizer could see through.
    fn semantic_non_null_within(
        &self,
        expression: u32,
        bare: bool,
        visiting_expressions: &mut HashSet<u32>,
        visiting_values: &mut HashSet<u32>,
    ) -> bool {
        if !visiting_expressions.insert(expression) {
            return false;
        }
        let result = match self.ir.expr(expression) {
            IrExpr::Const(constant) => !matches!(constant, krusty::ir::IrConst::Null),
            IrExpr::New { .. }
            | IrExpr::ClassConst { .. }
            | IrExpr::KClassLiteral { .. }
            | IrExpr::Throw { .. } => true,
            IrExpr::NotNullAssert { .. } => !bare,
            IrExpr::TypeOp { op, arg, .. } => match op {
                IrTypeOp::CastNonNull => !bare,
                IrTypeOp::Cast | IrTypeOp::ImplicitCoercion => {
                    self.semantic_non_null_within(*arg, bare, visiting_expressions, visiting_values)
                }
                _ => false,
            },
            IrExpr::Block {
                value: Some(value), ..
            } => self.semantic_non_null_within(*value, bare, visiting_expressions, visiting_values),
            IrExpr::When { branches, .. } => {
                branches.iter().any(|(condition, _)| condition.is_none())
                    && branches.iter().all(|&(_, value)| {
                        self.semantic_non_null_within(
                            value,
                            bare,
                            visiting_expressions,
                            visiting_values,
                        )
                    })
            }
            IrExpr::GetValue(value) => {
                self.semantic_value_non_null(*value, bare, visiting_expressions, visiting_values)
            }
            _ => false,
        };
        visiting_expressions.remove(&expression);
        result
    }

    /// kotlinc's `isDefinitelyNotNull`: a construction, a class object, a `!!`, or a `val` that
    /// holds one. It reads the lowered operand alone, so a literal or a parameter does not count.
    pub(super) fn definitely_non_null(&self, expression: u32) -> bool {
        match self.ir.expr(expression) {
            IrExpr::New { .. } | IrExpr::ClassConst { .. } | IrExpr::NotNullAssert { .. } => true,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.definitely_non_null(*arg),
            IrExpr::GetValue(value) => matches!(
                self.value_stores.values(*value),
                Some([store]) if store.adapted && self.definitely_non_null(store.value)
            ),
            _ => false,
        }
    }

    fn semantic_value_non_null(
        &self,
        value: u32,
        bare: bool,
        visiting_expressions: &mut HashSet<u32>,
        visiting_values: &mut HashSet<u32>,
    ) -> bool {
        if self.checked_parameters.contains(&value) {
            return true;
        }
        if !visiting_values.insert(value) {
            return false;
        }
        let bare = bare || self.value_stores.lambda_parameters.contains(&value);
        let result = self.value_stores.stores.get(&value).is_some_and(|stores| {
            !stores.is_empty()
                && stores.iter().all(|stored| {
                    self.semantic_non_null_within(
                        stored.value,
                        bare,
                        visiting_expressions,
                        visiting_values,
                    )
                })
        });
        visiting_values.remove(&value);
        result
    }

    /// Narrow one semantic local's StackMapTable type when every value ever stored into it has the
    /// same exact JVM reference identity. The LVT keeps the source-declared type; verifier frames,
    /// like kotlinc's, carry the more precise fact established on every incoming edge.
    pub(super) fn semantic_local_frame_ty(
        &self,
        value: u32,
        declared: krusty::types::Ty,
    ) -> krusty::types::Ty {
        if !declared.is_reference() {
            return declared;
        }
        self.common_stored_reference_ty(value, declared, &mut HashSet::default())
            .unwrap_or(declared)
    }

    fn common_stored_reference_ty(
        &self,
        value: u32,
        declared: krusty::types::Ty,
        visiting_values: &mut HashSet<u32>,
    ) -> Option<krusty::types::Ty> {
        if !visiting_values.insert(value) {
            return None;
        }
        let Some(stores) = self.value_stores.values(value) else {
            visiting_values.remove(&value);
            return None;
        };
        let mut common = None;
        let mut saw_null = false;
        for &stored in stores {
            let Some(ty) = self.stored_reference_ty(stored, declared, visiting_values) else {
                visiting_values.remove(&value);
                return None;
            };
            if ty == krusty::types::Ty::Null {
                saw_null = true;
                continue;
            }
            if !ty.is_reference() {
                visiting_values.remove(&value);
                return None;
            }
            if common.is_some_and(|current| {
                krusty::jvm::names::type_descriptor(current)
                    != krusty::jvm::names::type_descriptor(ty)
            }) {
                visiting_values.remove(&value);
                return None;
            }
            common = Some(ty);
        }
        visiting_values.remove(&value);
        common.or_else(|| saw_null.then_some(krusty::types::Ty::Null))
    }

    /// The verifier type one store leaves in its local. An adapted initializer goes through the
    /// same reference coercion the emitter applies: a `checkcast` leaves the slot's own type
    /// (`val g: Greeter = Ann()` stores a `Greeter`, as in kotlinc), and a carrier adaptation is not
    /// modelled, so it keeps the declared type.
    fn stored_reference_ty(
        &self,
        stored: Store,
        declared: krusty::types::Ty,
        visiting_values: &mut HashSet<u32>,
    ) -> Option<krusty::types::Ty> {
        let ty = self.expression_reference_ty(stored.value, visiting_values)?;
        if !stored.adapted || ty == krusty::types::Ty::Null {
            return Some(ty);
        }
        match self.reference_coercion(self.value_ty(stored.value), declared) {
            super::operand_representation::ReferenceCoercion::Unchanged => Some(ty),
            super::operand_representation::ReferenceCoercion::Cast(_) => Some(declared),
            super::operand_representation::ReferenceCoercion::Carried => None,
        }
    }

    fn expression_reference_ty(
        &self,
        expression: u32,
        visiting_values: &mut HashSet<u32>,
    ) -> Option<krusty::types::Ty> {
        match self.ir.expr(expression) {
            IrExpr::GetValue(value) => {
                let &(_, declared) = self.slots.get(value)?;
                self.common_stored_reference_ty(*value, declared, visiting_values)
            }
            IrExpr::Block {
                value: Some(value), ..
            } => self.expression_reference_ty(*value, visiting_values),
            IrExpr::When { branches, .. } => {
                let mut common = None;
                let mut saw_null = false;
                for &(_, value) in branches {
                    let ty = self.expression_reference_ty(value, visiting_values)?;
                    if ty == krusty::types::Ty::Null {
                        saw_null = true;
                        continue;
                    }
                    if common.is_some_and(|current| {
                        krusty::jvm::names::type_descriptor(current)
                            != krusty::jvm::names::type_descriptor(ty)
                    }) {
                        return None;
                    }
                    common = Some(ty);
                }
                common.or_else(|| saw_null.then_some(krusty::types::Ty::Null))
            }
            _ => {
                let ty = self.value_ty(expression);
                (ty == krusty::types::Ty::Null || ty.is_reference()).then_some(ty)
            }
        }
    }
}
