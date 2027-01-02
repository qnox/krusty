//! Typing a local of an expanded inline body by what it holds.
//!
//! A library's inline function is stored with its locals at the erasure of their type parameter:
//! `minOfOrNull` declares `minValue` a `Comparable<*>`, whatever the selector answers. Expanded
//! where the selector answers a `Long`, every value the local is given is a `Long` that a
//! coercion widens for it, and every read hands that box to whoever wanted the number. Such a
//! local is declared at the type it holds instead: the widening goes, and a read answers the
//! value, which whoever wants the wider type widens then.
//!
//! The held type is read from the stores, not from the call's type arguments: the stored body no
//! longer names its type parameter there. A local qualifies when every value stored in it is, under
//! coercions and block results alone, one same type whose values are never an instance of a
//! subclass (a builtin scalar, or a class nothing extends), or another such local, and when a
//! member is called on it or on a local it is compared with or stored in. A local that is only
//! handed on keeps its box: typing it would box the value again at each use.
//!
//! A program can see this: the local no longer keeps one box, so two reads of it are not the same
//! object. A backend that keeps kotlinc's boxes (the JVM, and Native when asked for them) does not
//! run this pass.

use super::{value_namespace_expressions, ExprId, IrExpr, IrFile, IrTypeOp};
use crate::fx_hash::{HashMap, HashSet};
use crate::types::Ty;

/// What is known so far of the values one local is given.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// Every value seen is of this type.
    Only(Ty),
    /// Values of two types, or one whose type is not a held type.
    Mixed,
}

impl IrFile {
    /// Declare each local of an expanded inline body at the one type it holds. Returns how many
    /// locals it retyped.
    ///
    /// `exact` answers whether no class extends the class it is given and that class declares no type
    /// parameters, so that a value declared that class is an instance of exactly it.
    pub fn type_inline_locals_by_what_they_hold(
        &mut self,
        exact: &dyn Fn(crate::types::TypeName) -> bool,
    ) -> usize {
        let bodies: Vec<ExprId> = self
            .functions
            .iter()
            .filter_map(|function| function.body)
            .collect();
        bodies
            .into_iter()
            .map(|body| self.type_held_locals(body, exact))
            .sum()
    }

    fn type_held_locals(
        &mut self,
        body: ExprId,
        exact: &dyn Fn(crate::types::TypeName) -> bool,
    ) -> usize {
        let expressions = value_namespace_expressions(self, body);
        // Each local one inline copy declares with an initializer, and every value stored in it.
        let mut declarations: HashMap<u32, ExprId> = HashMap::default();
        let mut stores: HashMap<u32, Vec<ExprId>> = HashMap::default();
        // A slot something else binds (a second declaration, a `catch`, a loop variable) keeps the
        // type it is declared at.
        let mut bound: HashSet<u32> = HashSet::default();
        let mut shared: HashSet<u32> = HashSet::default();
        for &expression in &expressions {
            match self.expr(expression) {
                IrExpr::Variable { index, init, .. } => {
                    if !bound.insert(*index) {
                        shared.insert(*index);
                    }
                    match init {
                        Some(init)
                            if self.is_inline_copy(expression)
                                && self.shared_cell_element(*init).is_none() =>
                        {
                            declarations.insert(*index, expression);
                            stores.entry(*index).or_default().push(*init);
                        }
                        _ => {}
                    }
                }
                IrExpr::SetValue { var, value } => stores.entry(*var).or_default().push(*value),
                IrExpr::GetValue(_) => {}
                other => shared.extend(crate::inline_expansion::value_indices(other)),
            }
        }
        let called = self.locals_members_are_called_on(&expressions, &stores);
        let mut candidates: Vec<u32> = declarations
            .iter()
            .filter(|&(slot, &declaration)| {
                !shared.contains(slot)
                    && called.contains(slot)
                    && matches!(
                        self.expr(declaration),
                        // A local declared a scalar already holds one; a coercion stored in it
                        // converts a number, and is not a widening to take away.
                        IrExpr::Variable { ty, .. } if !ty.is_builtin_scalar()
                    )
            })
            .map(|(&slot, _)| slot)
            .collect();
        candidates.sort_unstable();
        let mut held: HashMap<u32, Held> = HashMap::default();
        // Each round can only move a local from unknown to one type, or from one type to mixed.
        loop {
            let mut changed = false;
            for &slot in &candidates {
                let mut answer = None;
                for &value in &stores[&slot] {
                    let stored = match self.stored_type(value, &candidates, &held, exact) {
                        Stored::Unknown => continue,
                        Stored::Of(ty) => Held::Only(ty),
                        Stored::Other => Held::Mixed,
                    };
                    answer = Some(match answer {
                        None => stored,
                        Some(known) if known == stored => known,
                        Some(_) => Held::Mixed,
                    });
                }
                if let Some(answer) = answer {
                    if held.get(&slot) != Some(&answer) {
                        held.insert(slot, answer);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut retyped = 0;
        for &slot in &candidates {
            let Some(Held::Only(ty)) = held.get(&slot).copied() else {
                continue;
            };
            let declaration = declarations[&slot];
            let IrExpr::Variable { ty: declared, .. } = &mut self.exprs[declaration as usize]
            else {
                continue;
            };
            if *declared == ty {
                continue;
            }
            *declared = ty;
            retyped += 1;
            for value in stores[&slot].clone() {
                self.store_unwidened(value, ty);
            }
            for &expression in &expressions {
                if matches!(self.expr(expression), IrExpr::GetValue(read) if *read == slot) {
                    self.set_logical_type(expression, ty);
                    self.take_physical_type(expression);
                }
            }
        }
        retyped
    }

    /// The locals a member is called on, and those only compared with or stored in one.
    ///
    /// Typing a local trades the box made when a value is stored for a box at each use that
    /// wants a reference. A member call on the local is the use that wants the value itself, so
    /// only a local some member is called on is typed, with the locals that are the argument of
    /// such a call or are stored in such a local. A local that is only handed on (the `it` of a
    /// `let`) keeps the box it was given.
    fn locals_members_are_called_on(
        &self,
        expressions: &[ExprId],
        stores: &HashMap<u32, Vec<ExprId>>,
    ) -> HashSet<u32> {
        let read = |expression: ExprId| match self.expr(self.beneath_widenings(expression)) {
            IrExpr::GetValue(slot) => Some(*slot),
            _ => None,
        };
        let mut called: HashSet<u32> = HashSet::default();
        // Each local with the locals whose typing follows from its own.
        let mut follows: Vec<(u32, u32)> = Vec::new();
        for &expression in expressions {
            let IrExpr::Call {
                dispatch_receiver: Some(receiver),
                args,
                ..
            } = self.expr(expression)
            else {
                continue;
            };
            let Some(receiver) = read(*receiver) else {
                continue;
            };
            called.insert(receiver);
            follows.extend(
                args.iter()
                    .filter_map(|&argument| Some((receiver, read(argument)?))),
            );
        }
        for (&slot, values) in stores {
            follows.extend(
                values
                    .iter()
                    .filter_map(|&value| Some((slot, read(value)?))),
            );
        }
        loop {
            let before = called.len();
            for &(local, follower) in &follows {
                if called.contains(&local) {
                    called.insert(follower);
                }
            }
            if called.len() == before {
                return called;
            }
        }
    }

    /// The type of the value `stored` computes beneath the coercions and block results over it.
    fn stored_type(
        &self,
        stored: ExprId,
        candidates: &[u32],
        held: &HashMap<u32, Held>,
        exact: &dyn Fn(crate::types::TypeName) -> bool,
    ) -> Stored {
        let value = self.beneath_widenings(stored);
        if let IrExpr::GetValue(slot) = self.expr(value) {
            if candidates.contains(slot) {
                return match held.get(slot) {
                    None => Stored::Unknown,
                    Some(Held::Only(ty)) => Stored::Of(*ty),
                    Some(Held::Mixed) => Stored::Other,
                };
            }
        }
        match self.checked_type(value) {
            Some(ty) if admits_no_subclass(ty, exact) => Stored::Of(ty),
            _ => Stored::Other,
        }
    }

    /// The expression whose value `stored` answers through block results and implicit coercions.
    pub(super) fn beneath_widenings(&self, mut stored: ExprId) -> ExprId {
        loop {
            stored = match self.expr(stored) {
                IrExpr::Block {
                    value: Some(value), ..
                } => *value,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if self.only_widens(*arg, *type_operand) => *arg,
                _ => return stored,
            };
        }
    }

    /// Whether a coercion of `operand` to `target` only widens it. A coercion to a builtin scalar
    /// from another type converts a number (`Char.code`), so the operand's type is not the
    /// type of what is stored.
    fn only_widens(&self, operand: ExprId, target: Ty) -> bool {
        !target.non_null().is_builtin_scalar()
            || self
                .checked_type(operand)
                .is_some_and(|ty| ty.non_null() == target.non_null())
    }

    /// Make each implicit coercion on the way from `stored` to its value answer its operand as it
    /// is, a `held`: the local now holds the operand's type.
    pub(super) fn store_unwidened(&mut self, mut stored: ExprId, held: Ty) {
        loop {
            stored = match self.expr(stored) {
                IrExpr::Block {
                    value: Some(value), ..
                } => {
                    let value = *value;
                    self.set_logical_type(stored, held);
                    self.take_physical_type(stored);
                    value
                }
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if self.only_widens(*arg, *type_operand) => {
                    let arg = *arg;
                    self.exprs[stored as usize] = IrExpr::Block {
                        stmts: Vec::new(),
                        value: Some(arg),
                    };
                    self.set_logical_type(stored, held);
                    self.take_physical_type(stored);
                    arg
                }
                _ => return,
            };
        }
    }
}

/// What one stored value says about the local it is stored in.
enum Stored {
    /// A read of a local whose own type is not known yet.
    Unknown,
    Of(Ty),
    Other,
}

/// Whether every value of `ty` is an instance of exactly `ty`'s class and never `null`: a builtin
/// scalar, or a class without type parameters that `exact` says nothing extends. A coercion of
/// such a value to another type can only have widened it.
pub(super) fn admits_no_subclass(ty: Ty, exact: &dyn Fn(crate::types::TypeName) -> bool) -> bool {
    ty.is_builtin_scalar() || (!ty.is_nullable() && ty.obj_internal().is_some_and(exact))
}
