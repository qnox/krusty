//! Calling the functions an anonymous object's captured array is known to hold.
//!
//! An anonymous object that captures a local array of lambda literals, and only walks it, runs
//! the same lambdas in the same order at every call of the method that walks it:
//!
//! ```kotlin
//! val selectors = arrayOf<(T) -> Comparable<*>?>({ it.a }, { it.b })
//! object : Comparator<T> {
//!     override fun compare(a: T, b: T): Int {
//!         for (fn in selectors) { ... fn(a) ... fn(b) ... }
//!     }
//! }
//! ```
//!
//! The walk is replaced by one copy of its body per element, in element order, and each call of
//! the element by the body of the lambda that element is. A `return` in the body leaves the method
//! from the copy it is in, as it left the loop, so the lambdas that ran before it and the ones that
//! never run are the same. What the array holds is known only when every construction of the
//! object's class captures an array literal of the same lambdas, the array has no other use, and
//! the methods of the class only read it ([`IrFile::single_write_locals`]).
//!
//! A backend that wants the loop and the calls kept (the JVM) does not run this pass.

use super::{ClassId, ExprId, FunId, IrConst, IrExpr, IrFile, IrIntrinsic};
use crate::fx_hash::{HashMap, HashSet};
use crate::inline_expansion::{
    fresh_value_base, rebase_values, splice_inline_body, value_indices, InlineBodySplice,
    InlineOperand, SplicedResult,
};
use crate::ir::{Callee, Escape};

/// The most elements a captured array may hold for its walk to be copied once per element.
const WALKED_ELEMENTS: usize = 8;

/// A field of an anonymous object's class that holds, in every object of the class, an array of
/// these lambda implementations in this order.
struct KnownArrayField {
    class: ClassId,
    field: u32,
    functions: Vec<FunId>,
}

/// A walk of a known array: `while (index < size) { val element = array[index]; ... }`.
struct ArrayWalk {
    /// The `While` expression.
    site: ExprId,
    /// The statements of the loop body after the element's declaration.
    body: ExprId,
    element_slot: u32,
    /// The locals only the loop body names, the element among them, in order.
    locals: Vec<u32>,
}

impl IrFile {
    /// Replace every walk of a captured array of known lambdas by the lambdas' bodies in order.
    /// Returns how many walks it replaced. Needs [`Self::compute_function_flows`].
    pub fn call_captured_array_functions(&mut self) -> usize {
        let bodies = self.reachable_bodies();
        let fields = self.known_array_fields(&bodies);
        let mut next_temporary = fresh_value_base(self);
        let mut replaced = 0;
        for known in &fields {
            for method in self.classes[known.class as usize].methods.clone() {
                let Some(reachable) = bodies.get(&method) else {
                    continue;
                };
                for walk in self.array_walks(method, reachable, known) {
                    if self.replace_walk(&walk, &known.functions, &mut next_temporary) {
                        replaced += 1;
                    }
                }
            }
        }
        replaced
    }

    /// The expressions each function's body reaches.
    fn reachable_bodies(&self) -> HashMap<FunId, HashSet<ExprId>> {
        let mut bodies = HashMap::default();
        for (function, declaration) in self.functions.iter().enumerate() {
            if let Some(body) = declaration.body {
                bodies.insert(function as FunId, self.own_expressions(body));
            }
        }
        bodies
    }

    /// `root` and the expressions below it that are numbered as the function's own values are: a
    /// lambda's value-producing body keeps the lambda's numbering, so only its captures count.
    fn own_expressions(&self, root: ExprId) -> HashSet<ExprId> {
        let mut own = HashSet::default();
        let mut pending = vec![root];
        while let Some(expression) = pending.pop() {
            if !own.insert(expression) {
                continue;
            }
            match self.expr(expression) {
                IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().copied()),
                _ => {
                    super::for_each_child(&self.exprs, expression, &mut |child| pending.push(child))
                }
            }
        }
        own
    }

    fn known_array_fields(&self, bodies: &HashMap<FunId, HashSet<ExprId>>) -> Vec<KnownArrayField> {
        let mut found = Vec::new();
        for (class, declaration) in self.classes.iter().enumerate() {
            if !declaration.is_anonymous_object
                || declaration.ownership != super::ClassOwnership::ThisUnit
                || !declaration.secondary_ctors.is_empty()
            {
                continue;
            }
            for (argument, parameter) in declaration.ctor_args.iter().enumerate() {
                let (Some(capture), Some(field)) = (&parameter.capture, parameter.field_index)
                else {
                    continue;
                };
                if capture.shared_cell || capture.inlined || capture.receiver.is_some() {
                    continue;
                }
                let class = class as ClassId;
                let Some(functions) = self.captured_lambdas(bodies, declaration, argument) else {
                    continue;
                };
                if self.field_is_only_walked(bodies, class, field) {
                    found.push(KnownArrayField {
                        class,
                        field: field,
                        functions,
                    });
                }
            }
        }
        found
    }

    /// The lambdas of the array literal every construction of `class` captures as `argument`, when
    /// each construction captures a local that is written once with such a literal and has no use
    /// but the capture, and all of them name the same lambdas.
    fn captured_lambdas(
        &self,
        bodies: &HashMap<FunId, HashSet<ExprId>>,
        class: &super::IrClass,
        argument: usize,
    ) -> Option<Vec<FunId>> {
        let mut agreed: Option<Vec<FunId>> = None;
        for (&function, reachable) in bodies {
            let mut locals = None;
            for &site in reachable {
                let IrExpr::New { internal, args, .. } = self.expr(site) else {
                    continue;
                };
                if *internal != class.fq_name {
                    continue;
                }
                if args.len() != class.ctor_args.len() {
                    return None;
                }
                let IrExpr::GetValue(slot) = *self.expr(args[argument]) else {
                    return None;
                };
                let locals = locals.get_or_insert_with(|| self.single_write_locals(function));
                let local = locals.iter().find(|local| local.slot == slot)?;
                let uses = reachable
                    .iter()
                    .filter(|&&expression| value_indices(self.expr(expression)).contains(&slot))
                    .count();
                // Its declaration and the capture.
                if uses != 2 {
                    return None;
                }
                let functions = self.lambda_literals(local.init)?;
                match &agreed {
                    Some(agreed) if *agreed != functions => return None,
                    Some(_) => {}
                    None => agreed = Some(functions),
                }
            }
        }
        agreed
    }

    /// The implementations of an array literal whose every element is a lambda literal that
    /// captures nothing, so its body needs nothing but its arguments.
    fn lambda_literals(&self, array: ExprId) -> Option<Vec<FunId>> {
        let IrExpr::Vararg {
            spreads, elements, ..
        } = self.expr(array)
        else {
            return None;
        };
        if elements.is_empty() || elements.len() > WALKED_ELEMENTS || spreads.contains(&true) {
            return None;
        }
        elements
            .iter()
            .map(|&element| match self.expr(element) {
                IrExpr::Lambda {
                    impl_fn,
                    captures,
                    sam: None,
                    ..
                } if captures.is_empty()
                    && !self.suspend_funs.contains(impl_fn)
                    && self.functions[*impl_fn as usize].body.is_some()
                    && self.functions[*impl_fn as usize]
                        .dispatch_receiver
                        .is_none() =>
                {
                    Some(*impl_fn)
                }
                _ => None,
            })
            .collect()
    }

    /// Whether nothing stores `field` after construction and every read of it initialises a local
    /// of one of the class's methods that only reads the array's elements and size.
    fn field_is_only_walked(
        &self,
        bodies: &HashMap<FunId, HashSet<ExprId>>,
        class: ClassId,
        field: u32,
    ) -> bool {
        let methods = &self.classes[class as usize].methods;
        for (&function, reachable) in bodies {
            let mut locals = None;
            for &expression in reachable {
                match self.expr(expression) {
                    IrExpr::SetField {
                        class: owner,
                        index,
                        ..
                    } if *owner == class && *index == field => return false,
                    IrExpr::GetField {
                        class: owner,
                        index,
                        ..
                    } if *owner == class && *index == field => {
                        if !methods.contains(&function) {
                            return false;
                        }
                        let locals =
                            locals.get_or_insert_with(|| self.single_write_locals(function));
                        let walked = locals.iter().any(|local| {
                            local.init == expression
                                && local.flow.escape == Escape::Never
                                && !local.flow.written
                        });
                        if !walked {
                            return false;
                        }
                    }
                    _ => {}
                }
            }
        }
        true
    }

    /// The walks of `known`'s array in `method`: the loop a `for` over an array lowers to, whose
    /// index counts every element once and whose element is only called.
    fn array_walks(
        &self,
        method: FunId,
        reachable: &HashSet<ExprId>,
        known: &KnownArrayField,
    ) -> Vec<ArrayWalk> {
        let arrays: HashSet<u32> = self
            .single_write_locals(method)
            .into_iter()
            .filter(|local| {
                matches!(
                    self.expr(local.init),
                    IrExpr::GetField { class, index, .. }
                        if *class == known.class && *index == known.field
                )
            })
            .map(|local| local.slot)
            .collect();
        let mut sites: Vec<ExprId> = reachable.iter().copied().collect();
        sites.sort_unstable();
        sites
            .into_iter()
            .filter_map(|site| self.array_walk(site, reachable, &arrays))
            .collect()
    }

    fn array_walk(
        &self,
        site: ExprId,
        reachable: &HashSet<ExprId>,
        arrays: &HashSet<u32>,
    ) -> Option<ArrayWalk> {
        let IrExpr::While {
            cond,
            body,
            update: Some(update),
            post_test: false,
            inline_return_frame: false,
            ..
        } = self.expr(site)
        else {
            return None;
        };
        let IrExpr::PrimitiveBinOp {
            op: super::IrBinOp::Lt,
            lhs,
            rhs,
            ..
        } = self.expr(*cond)
        else {
            return None;
        };
        let (IrExpr::GetValue(index), IrExpr::GetValue(size)) = (self.expr(*lhs), self.expr(*rhs))
        else {
            return None;
        };
        let (index, size) = (*index, *size);
        let IrExpr::Block { stmts, value: None } = self.expr(*body) else {
            return None;
        };
        let [element, rest] = stmts.as_slice() else {
            return None;
        };
        let IrExpr::Variable {
            index: element_slot,
            init: Some(read),
            ..
        } = self.expr(*element)
        else {
            return None;
        };
        let IrExpr::Call {
            callee,
            dispatch_receiver: Some(array),
            args,
        } = self.expr(*read)
        else {
            return None;
        };
        let (Callee::Intrinsic { operation, .. }, [index_read]) = (&**callee, args.as_slice())
        else {
            return None;
        };
        let IrExpr::GetValue(array) = self.expr(*array) else {
            return None;
        };
        if !matches!(operation, IrIntrinsic::ArrayGet { .. })
            || !arrays.contains(array)
            || !self.reads(*index_read, index)
        {
            return None;
        }
        // The index starts at zero, stops at the array's size and moves one element at a time,
        // and nothing else reads or writes it.
        let declared = |slot: u32| {
            reachable
                .iter()
                .find_map(|&expression| match self.expr(expression) {
                    IrExpr::Variable {
                        index,
                        init: Some(init),
                        ..
                    } if *index == slot => Some(*init),
                    _ => None,
                })
        };
        if !self.is_int(declared(index)?, 0) {
            return None;
        }
        let IrExpr::Call {
            callee,
            dispatch_receiver: Some(sized),
            args,
        } = self.expr(declared(size)?)
        else {
            return None;
        };
        if !matches!(
            &**callee,
            Callee::Intrinsic {
                operation: IrIntrinsic::ArraySize,
                ..
            }
        ) || !args.is_empty()
            || !self.reads(*sized, *array)
        {
            return None;
        }
        let IrExpr::SetValue { var, value } = self.expr(*update) else {
            return None;
        };
        let IrExpr::PrimitiveBinOp {
            op: super::IrBinOp::Add,
            lhs,
            rhs,
            ..
        } = self.expr(*value)
        else {
            return None;
        };
        if *var != index || !self.reads(*lhs, index) || !self.is_int(*rhs, 1) {
            return None;
        }
        let uses = |slot: u32| {
            reachable
                .iter()
                .filter(|&&expression| value_indices(self.expr(expression)).contains(&slot))
                .count()
        };
        // Declaration, condition, element read, and the update's read and write.
        if uses(index) != 5 || uses(size) != 2 {
            return None;
        }
        // The index and the size are declared just before the loop, so each time the loop is
        // reached it walks the whole array.
        let starts_the_walk = |statement: ExprId| {
            matches!(self.expr(statement), IrExpr::Variable { index: slot, .. }
                if *slot == index || *slot == size)
        };
        let follows_its_counters = reachable.iter().any(|&block| {
            let IrExpr::Block { stmts, .. } = self.expr(block) else {
                return false;
            };
            stmts
                .iter()
                .position(|&statement| statement == site)
                .is_some_and(|at| {
                    at >= 2 && starts_the_walk(stmts[at - 1]) && starts_the_walk(stmts[at - 2])
                })
        });
        if !follows_its_counters {
            return None;
        }
        let inside = self.own_expressions(*rest);
        let mut calls = 0;
        for &expression in &inside {
            match self.expr(expression) {
                // A `break` or `continue` would have to leave or skip a copy; decline them.
                // A lambda's own body numbers its values apart from the method's; decline it too.
                IrExpr::Break { .. }
                | IrExpr::Continue { .. }
                | IrExpr::While { .. }
                | IrExpr::Lambda { .. } => return None,
                IrExpr::InvokeFunction { func, .. } if self.reads(*func, *element_slot) => {
                    calls += 1;
                }
                _ => {}
            }
        }
        // The element is declared here and read only where it is called.
        if calls == 0 || uses(*element_slot) != calls + 1 {
            return None;
        }
        // A copy gives its own slot to every local the body declares, and to the element.
        let mut locals: Vec<u32> = inside
            .iter()
            .filter(|&&expression| {
                !matches!(
                    self.expr(expression),
                    IrExpr::GetValue(_) | IrExpr::SetValue { .. }
                )
            })
            .flat_map(|&expression| value_indices(self.expr(expression)))
            .collect();
        locals.push(*element_slot);
        locals.sort_unstable();
        locals.dedup();
        // Nothing outside the body may name one of them: it would miss the copies' slots.
        let named_outside = reachable.iter().any(|&expression| {
            expression != *element
                && !inside.contains(&expression)
                && value_indices(self.expr(expression))
                    .iter()
                    .any(|slot| locals.binary_search(slot).is_ok())
        });
        if named_outside {
            return None;
        }
        Some(ArrayWalk {
            site,
            body: *rest,
            element_slot: *element_slot,
            locals,
        })
    }

    /// Where a copy declares locals only to pass them, in order, as all the arguments of the call
    /// in the next statement, the call takes their values directly: the values are computed in the
    /// same order, and a number among them reaches the call as the number.
    fn pass_results_to_the_next_call(&mut self, copied: &[ExprId], fresh: std::ops::Range<u32>) {
        let mut reads: HashMap<u32, usize> = HashMap::default();
        for &expression in copied {
            for slot in value_indices(self.expr(expression)) {
                *reads.entry(slot).or_default() += 1;
            }
        }
        for &block in copied {
            let IrExpr::Block { stmts, .. } = self.expr(block) else {
                continue;
            };
            let mut kept: Vec<ExprId> = Vec::with_capacity(stmts.len());
            let mut changed = Vec::new();
            for &statement in stmts {
                if let Some((call, values)) = self.call_of_preceding_locals(statement, &kept) {
                    let passed = values
                        .iter()
                        .all(|(slot, _)| fresh.contains(slot) && reads.get(slot) == Some(&2));
                    if passed {
                        kept.truncate(kept.len() - values.len());
                        changed.push((call, values.into_iter().map(|(_, init)| init).collect()));
                    }
                }
                kept.push(statement);
            }
            if changed.is_empty() {
                continue;
            }
            if let IrExpr::Block { stmts, .. } = &mut self.exprs[block as usize] {
                *stmts = kept;
            }
            for (call, values) in changed {
                if let IrExpr::Call { args, .. } = &mut self.exprs[call as usize] {
                    *args = values;
                }
            }
        }
    }

    /// The call `statement` declares a local with, and the slot and value of each of the last
    /// declarations of `preceding`, when the call's arguments are exactly reads of those locals in
    /// the order they are declared.
    fn call_of_preceding_locals(
        &self,
        statement: ExprId,
        preceding: &[ExprId],
    ) -> Option<(ExprId, Vec<(u32, ExprId)>)> {
        let IrExpr::Variable {
            init: Some(call), ..
        } = self.expr(statement)
        else {
            return None;
        };
        let IrExpr::Call {
            dispatch_receiver: None,
            args,
            ..
        } = self.expr(*call)
        else {
            return None;
        };
        if args.is_empty() || args.len() > preceding.len() {
            return None;
        }
        let declarations = &preceding[preceding.len() - args.len()..];
        let values = declarations
            .iter()
            .zip(args)
            .map(|(&declaration, &argument)| match self.expr(declaration) {
                IrExpr::Variable {
                    index,
                    init: Some(init),
                    ..
                } if self.reads(argument, *index) => Some((*index, *init)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some((*call, values))
    }

    fn reads(&self, expression: ExprId, slot: u32) -> bool {
        matches!(self.expr(expression), IrExpr::GetValue(read) if *read == slot)
    }

    fn is_int(&self, expression: ExprId, number: i32) -> bool {
        matches!(self.expr(expression), IrExpr::Const(IrConst::Int(value)) if *value == number)
    }

    /// Replace `walk` by one copy of its body per element, each calling that element's lambda.
    fn replace_walk(
        &mut self,
        walk: &ArrayWalk,
        functions: &[FunId],
        next_temporary: &mut u32,
    ) -> bool {
        let no_bindings = HashMap::default();
        let mut copies = Vec::with_capacity(functions.len());
        for &function in functions {
            let Some(inner) = self.functions[function as usize].body else {
                return false;
            };
            let (body, cloned) = super::clone_expression_dag(self, walk.body);
            let declared = &walk.locals;
            let base = *next_temporary;
            let Some(next) = u32::try_from(declared.len())
                .ok()
                .and_then(|count| base.checked_add(count))
            else {
                return false;
            };
            *next_temporary = next;
            let slot_of = |slot: u32| {
                Some(match declared.binary_search(&slot) {
                    Ok(rank) => base + rank as u32,
                    Err(_) => slot,
                })
            };
            let element_slot = slot_of(walk.element_slot).expect("every slot has one");
            let mut calls = Vec::new();
            for &copy in cloned.values() {
                if rebase_values(&mut self.exprs[copy as usize], 0, &[], &slot_of).is_none() {
                    return false;
                }
            }
            for &copy in cloned.values() {
                if let IrExpr::InvokeFunction { func, args, .. } = self.expr(copy) {
                    if self.reads(*func, element_slot) {
                        calls.push((copy, args.clone()));
                    }
                }
            }
            calls.sort_unstable_by_key(|(site, _)| *site);
            for (site, args) in calls {
                if args.len() != self.functions[function as usize].params.len() {
                    return false;
                }
                let Ok(spliced) = splice_inline_body(
                    self,
                    InlineBodySplice {
                        function,
                        body: inner,
                        operands: args.into_iter().map(InlineOperand::Value).collect(),
                        bindings: &no_bindings,
                        reified_bindings: &no_bindings,
                        statement: false,
                        label_prefix: "$known_function$",
                    },
                    next_temporary,
                ) else {
                    return false;
                };
                let SplicedResult::Value(value) = spliced.produced else {
                    return false;
                };
                self.exprs[site as usize] = IrExpr::Block {
                    stmts: spliced.statements,
                    value: Some(value),
                };
                self.inline_regions.insert(site);
                self.mark_inline_result_boundary(site);
            }
            let mut copied: Vec<ExprId> = cloned.values().copied().collect();
            copied.sort_unstable();
            self.pass_results_to_the_next_call(&copied, base..next);
            // Every read of the element was a call, so the copy needs no element.
            copies.push(body);
        }
        self.exprs[walk.site as usize] = IrExpr::Block {
            stmts: copies,
            value: None,
        };
        true
    }
}
