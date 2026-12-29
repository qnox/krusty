//! Expanding a call whose exact target is a function of the same file, where an object crosses it.
//!
//! A `Callee::Local` call names its function exactly: no receiver, no dispatch, no type arguments.
//! When that function's body is small and calls no other expandable function, the call is replaced
//! by a copy of the body (the machinery an `inline` function's expansion uses): the arguments are
//! bound to fresh locals in argument order, the copy is renumbered into the caller's values, and
//! its returns leave a frame that replaces the call. Order of evaluation, effects and results are
//! those of the call. A backend that wants the call kept (the JVM) does not run this pass.

use super::{ExprId, IrExpr, IrFile};
use crate::fx_hash::{HashMap, HashSet};
use crate::inline_expansion::{
    fresh_value_base, splice_inline_body, InlineBodySplice, InlineOperand, SplicedResult,
};
use crate::ir::Callee;

/// The most expressions a function's body may have to be expanded at each of its calls.
const EXPANDED_BODY_NODES: usize = 24;
/// The most expressions one caller receives from functions expanded only because it is their
/// single call site. The original stays, so such a copy is worth its compile time only where the
/// caller gains objects it can see; without a bound, a function that calls many of them grows until
/// compiling it dominates the build.
const SINGLE_CALL_BODY_NODES: usize = 600;
/// The most expressions one caller receives from all the calls expanded into it. A backend's
/// register allocation grows faster than linearly with the size of one function.
const CALLER_GROWTH_NODES: usize = 2000;

/// A function a call may expand.
#[derive(Clone, Copy)]
struct Expandable {
    body: ExprId,
    /// Expandable only as its single call site, so bounded by [`SINGLE_CALL_BODY_NODES`].
    single_call_only: bool,
}

impl IrFile {
    /// Expand every call of a small same-file function in place. Returns how many it expanded.
    /// A class flagged in `not_allocatable` (by class id) is one the target cannot allocate itself, so its constructions
    /// stay calls.
    pub fn expand_known_calls(&mut self, not_allocatable: &[bool]) -> usize {
        let candidates = self.expandable_functions();
        if candidates.is_empty() {
            return 0;
        }
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut next_temporary = fresh_value_base(self);
        let no_bindings = HashMap::default();
        let mut expanded = 0;
        let callers: Vec<(usize, ExprId)> = self
            .functions
            .iter()
            .enumerate()
            .filter(|&(caller, _)| !suspend.contains(&(caller as u32)))
            .filter_map(|(caller, function)| Some((caller, function.body?)))
            .collect();
        // Every construction first, so each call sees which objects its operands and its
        // target's result are.
        for &(_, body) in &callers {
            let holders = self.ref_holder_slots(body);
            for site in self.call_sites_in(body) {
                if matches!(self.expr(site), IrExpr::New { .. })
                    && self.expand_construction(
                        site,
                        &mut next_temporary,
                        not_allocatable,
                        &holders,
                    )
                {
                    expanded += 1;
                }
            }
        }
        // A call is expanded only for an allocation the copy can then remove: a file that
        // allocates nothing keeps every call.
        let allocates = self
            .exprs
            .iter()
            .any(|node| matches!(node, IrExpr::Allocation { .. }));
        if !allocates {
            return expanded;
        }
        for (caller, body) in callers {
            let calls = self.call_sites_in(body);
            let allocated = super::exact_local_calls::allocated_slots(self, body);
            let mut single_call_budget = SINGLE_CALL_BODY_NODES;
            let mut growth_budget = CALLER_GROWTH_NODES;
            for site in calls {
                let Some((function, operands)) = self.known_target(site) else {
                    continue;
                };
                let Some(&Expandable {
                    body: inner,
                    single_call_only,
                }) = candidates.get(&function)
                else {
                    continue;
                };
                let target = &self.functions[function as usize];
                if operands.len()
                    != target.params.len() + usize::from(target.dispatch_receiver.is_some())
                {
                    continue;
                }
                // A value class's receiver is its representation, which a null check would reject
                // when the class wraps a nullable value.
                if target.dispatch_receiver.is_some_and(|receiver| {
                    self.class_id_by_name(receiver)
                        .is_some_and(|class| self.classes[class as usize].is_value)
                }) {
                    continue;
                }
                // An object the copy could take off the heap has to cross this call: the caller
                // passes one in, or takes one back.
                if !operands
                    .iter()
                    .any(|&operand| self.is_allocated_here(operand, &allocated))
                    && !self.returns_new_object(inner)
                {
                    continue;
                }
                let mut nodes = HashSet::default();
                crate::inline_expansion::mark_subtree(self, inner, &mut nodes);
                let charge = nodes.len();
                if charge > growth_budget || (single_call_only && charge > single_call_budget) {
                    continue;
                }
                let statement = self.functions[function as usize].ret == crate::types::Ty::Unit;
                let mut operands = operands;
                // The call checked its receiver before entering the member, whether or not the
                // member reads `this`: the copy keeps that check unless the receiver cannot be null.
                if target.dispatch_receiver.is_some()
                    && !self.is_known_non_null(caller, operands[0], &allocated)
                {
                    operands[0] = self.add_expr(IrExpr::NotNullAssert {
                        operand: operands[0],
                        check: crate::ir::NullCheck::Unnamed {
                            site: crate::ir::NullCheckSite::Value,
                        },
                    });
                }
                let Ok(spliced) = splice_inline_body(
                    self,
                    InlineBodySplice {
                        function,
                        body: inner,
                        operands: operands.into_iter().map(InlineOperand::Value).collect(),
                        bindings: &no_bindings,
                        reified_bindings: &no_bindings,
                        statement,
                        label_prefix: "$known_call$",
                    },
                    &mut next_temporary,
                ) else {
                    continue;
                };
                let mut statements = spliced.statements;
                let value = match spliced.produced {
                    SplicedResult::Value(value) => value,
                    SplicedResult::Statement(statement) => {
                        statements.push(statement);
                        self.add_expr(IrExpr::UnitInstance)
                    }
                };
                self.exprs[site as usize] = IrExpr::Block {
                    stmts: statements,
                    value: Some(value),
                };
                self.inline_regions.insert(site);
                self.mark_inline_result_boundary(site);
                growth_budget -= charge;
                if single_call_only {
                    single_call_budget -= charge;
                }
                expanded += 1;
            }
        }
        expanded
    }

    /// Whether `value`, an operand in `caller`, is never null: the caller's own `this`, an
    /// allocation, or a local that holds one.
    fn is_known_non_null(&self, caller: usize, value: ExprId, allocated: &HashSet<u32>) -> bool {
        match self.expr(value) {
            IrExpr::GetValue(0) => {
                self.functions[caller].dispatch_receiver.is_some()
                    || self.is_allocated_here(value, allocated)
            }
            _ => self.is_allocated_here(value, allocated),
        }
    }

    /// Whether a body's result is an object it builds, which its caller can then see. An object
    /// the body builds and keeps to itself is already replaced where it is.
    fn returns_new_object(&self, body: ExprId) -> bool {
        let locals = super::exact_local_calls::allocated_slots(self, body);
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            if let IrExpr::Return(Some(value)) = self.expr(node) {
                if self.is_allocated_here(*value, &locals) {
                    return true;
                }
            }
            crate::ir::for_each_child(&self.exprs, node, &mut |child| pending.push(child));
        }
        self.is_allocated_here(body, &locals)
    }

    /// Whether `value` is an object its function allocates: an allocation, a block producing one,
    /// or a local that holds one.
    fn is_allocated_here(&self, value: ExprId, allocated: &HashSet<u32>) -> bool {
        match self.expr(value) {
            IrExpr::Allocation { .. } => true,
            IrExpr::Block {
                value: Some(value), ..
            } => self.is_allocated_here(*value, allocated),
            IrExpr::GetValue(slot) => allocated.contains(slot),
            _ => false,
        }
    }

    /// The function a call or member call names exactly, and its operands in the order the function
    /// takes them (the dispatch receiver first). A call by `Callee::Local` is direct by
    /// construction; a member call is direct when its class is final, so no other body can answer it.
    fn known_target(&self, site: ExprId) -> Option<(u32, Vec<ExprId>)> {
        match self.expr(site).clone() {
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } => match *callee {
                Callee::Local {
                    function,
                    type_arguments,
                } if type_arguments.is_empty() => Some((
                    function,
                    dispatch_receiver.into_iter().chain(args).collect(),
                )),
                _ => None,
            },
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args,
                type_arguments,
            } if type_arguments.is_empty() => {
                let declaration = &self.classes[class as usize];
                let exact = !(declaration.is_open
                    || declaration.is_abstract
                    || declaration.is_sealed
                    || declaration.is_interface
                    || declaration.is_enum);
                if !exact {
                    return None;
                }
                let function = *declaration.methods.get(index as usize)?;
                let supplied: Option<Vec<ExprId>> = args.into_iter().collect();
                Some((
                    function,
                    std::iter::once(receiver).chain(supplied?).collect(),
                ))
            }
            _ => None,
        }
    }

    /// Expand the construction at `site` into an allocation without its constructor followed by the
    /// constructor's body, when the class is a plain one: the primary constructor selected, no
    /// superclass state, no captures, no initialization of its own, and arguments in the class's
    /// own order. The allocation is bound first and the arguments after it, in order, and the
    /// result is the bound object.
    fn expand_construction(
        &mut self,
        site: ExprId,
        next_temporary: &mut u32,
        not_allocatable: &[bool],
        holders: &HashSet<u32>,
    ) -> bool {
        let IrExpr::New {
            internal,
            args,
            ctor_params,
            ctor_desc,
            external_target,
            defaults,
            ..
        } = self.expr(site).clone()
        else {
            return false;
        };
        if ctor_desc.is_some() || external_target.is_some() || !defaults.is_empty() {
            return false;
        }
        // A mutable variable a closure captures travels as its holder, which the constructor's
        // declared parameter type does not say: such an argument keeps the constructor call.
        let holds_a_holder = |argument: &ExprId| match self.expr(*argument) {
            IrExpr::GetValue(slot) => holders.contains(slot),
            IrExpr::RefNew { .. } => true,
            _ => false,
        };
        if args.iter().any(holds_a_holder) {
            return false;
        }
        let Some(class_id) = self.class_id_by_name(internal) else {
            return false;
        };
        if crate::backend::selected_constructor(self, site, class_id, ctor_params.as_deref())
            != Some(0)
        {
            return false;
        }
        if not_allocatable
            .get(class_id as usize)
            .copied()
            .unwrap_or(true)
        {
            return false;
        }
        let class = &self.classes[class_id as usize];
        let Some(init_body) = class.init_body else {
            return false;
        };
        let plain = class.has_primary_ctor
            && class.super_args.is_empty()
            && class.super_arg_prelude.is_empty()
            && !class.has_non_top_superclass()
            && class.activation.is_empty()
            && class.ctor_args.len() == args.len()
            && !(class.is_object
                || class.is_companion
                || class.is_abstract
                || class.is_sealed
                || class.is_interface
                || class.is_enum
                || class.is_value
                || class.is_inner_class
                || class.is_script
                || class.is_annotation
                || class.is_data
                || !class.captured_type_params.is_empty());
        if !plain {
            return false;
        }
        // What the constructor frame runs first: the stores that precede the superclass constructor
        // (the outer instance and values an anonymous or local class captures), then, when the
        // class leaves its constructor-parameter stores implicit, those in parameter order, each
        // into the field the parameter names (or the next field), exactly as the backends'
        // constructor frames do.
        let mut stores = Vec::new();
        let pre_super: Vec<(u32, u32)> = class.pre_super_param_fields.clone();
        for (parameter, field) in pre_super {
            let receiver = self.add_expr(IrExpr::GetValue(0));
            let value = self.add_expr(IrExpr::GetValue(parameter + 1));
            stores.push(self.add_expr(IrExpr::SetField {
                receiver,
                class: class_id,
                index: field,
                value,
            }));
        }
        let class = &self.classes[class_id as usize];
        if !class.explicit_param_stores {
            let mut next_field = 0;
            let fields: Vec<(usize, u32)> = class
                .ctor_args
                .iter()
                .enumerate()
                .filter(|(_, argument)| argument.is_field)
                .map(|(index, argument)| {
                    let field = argument.field_index.unwrap_or(next_field);
                    next_field = field + 1;
                    (index, field)
                })
                .collect();
            for (index, field) in fields {
                let receiver = self.add_expr(IrExpr::GetValue(0));
                let value = self.add_expr(IrExpr::GetValue(index as u32 + 1));
                stores.push(self.add_expr(IrExpr::SetField {
                    receiver,
                    class: class_id,
                    index: field,
                    value,
                }));
            }
        }
        let body = if stores.is_empty() {
            init_body
        } else {
            stores.push(init_body);
            self.add_expr(IrExpr::Block {
                stmts: stores,
                value: None,
            })
        };
        let class = &self.classes[class_id as usize];
        let function = crate::ir::IrFunction {
            name: "<init>".to_owned(),
            params: class.ctor_args.iter().map(|argument| argument.ty).collect(),
            ret: crate::types::Ty::Unit,
            body: Some(body),
            is_static: false,
            dispatch_receiver: Some(class.fq_name),
            param_checks: Vec::new(),
        };
        let function_id = self.functions.len() as u32;
        self.functions.push(function);
        let allocation = self.add_expr(IrExpr::Allocation { class: class_id });
        let no_bindings = HashMap::default();
        let operands = std::iter::once(allocation)
            .chain(args)
            .map(InlineOperand::Value)
            .collect();
        let spliced = splice_inline_body(
            self,
            InlineBodySplice {
                function: function_id,
                body,
                operands,
                bindings: &no_bindings,
                reified_bindings: &no_bindings,
                statement: true,
                label_prefix: "$known_new$",
            },
            next_temporary,
        );
        self.functions.pop();
        let Ok(spliced) = spliced else {
            return false;
        };
        let Some(&declaration) = spliced.statements.first() else {
            return false;
        };
        let IrExpr::Variable { index, .. } = *self.expr(declaration) else {
            return false;
        };
        let mut statements = spliced.statements;
        match spliced.produced {
            SplicedResult::Statement(statement) | SplicedResult::Value(statement) => {
                statements.push(statement)
            }
        }
        let value = self.add_expr(IrExpr::GetValue(index));
        self.exprs[site as usize] = IrExpr::Block {
            stmts: statements,
            value: Some(value),
        };
        self.inline_regions.insert(site);
        self.mark_inline_result_boundary(site);
        true
    }

    /// The locals of `body` that hold a variable's holder: those declared as a new holder and the
    /// copies taken of them.
    fn ref_holder_slots(&self, body: ExprId) -> HashSet<u32> {
        let mut declarations = Vec::new();
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            if let IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } = self.expr(node)
            {
                declarations.push((*index, *init));
            }
            crate::ir::for_each_child(&self.exprs, node, &mut |child| pending.push(child));
        }
        let mut holders: HashSet<u32> = HashSet::default();
        loop {
            let before = holders.len();
            for &(index, init) in &declarations {
                let holds = match self.expr(init) {
                    IrExpr::RefNew { .. } => true,
                    IrExpr::GetValue(slot) => holders.contains(slot),
                    _ => false,
                };
                if holds {
                    holders.insert(index);
                }
            }
            if holders.len() == before {
                return holders;
            }
        }
    }

    /// The functions a call may expand: a body of at most [`EXPANDED_BODY_NODES`] expressions that
    /// calls no function of this file by `Callee::Local` (so one round of expansion is the whole
    /// expansion), or a function with a single call site; neither suspend nor a `tailrec` loop.
    fn expandable_functions(&self) -> HashMap<u32, Expandable> {
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let call_counts = self.known_call_counts();
        let mut candidates = HashMap::default();
        for (index, function) in self.functions.iter().enumerate() {
            let Some(body) = function.body else {
                continue;
            };
            if suspend.contains(&(index as u32)) {
                continue;
            }
            // A parameter that carries a mutable capture's holder keeps its element type in the
            // function's signature: the copy's binding would read the holder as the element.
            if self
                .shared_capture_parameters
                .keys()
                .any(|&(owner, _)| owner == index as u32)
            {
                continue;
            }
            // Entering a top-level function initializes its file, which a copy of its body would
            // skip.
            if !self.package_properties.is_empty()
                && self
                    .package_functions
                    .iter()
                    .any(|declared| declared.function == index as u32)
            {
                continue;
            }
            let mut nodes = HashSet::default();
            crate::inline_expansion::mark_subtree(self, body, &mut nodes);
            let single_call = call_counts.get(&(index as u32)) == Some(&1);
            let small = nodes.len() <= EXPANDED_BODY_NODES;
            if !small && !single_call {
                continue;
            }
            let calls_local = nodes.iter().any(|&node| {
                matches!(
                    self.expr(node),
                    IrExpr::Call {
                        callee,
                        ..
                    } if matches!(
                        **callee,
                        Callee::Local { .. }
                            | Callee::LocalDefault(_)
                            | Callee::LocalWithDefaults { .. }
                    )
                )
            });
            // A function that calls itself, directly, is not expanded into its caller: the
            // copy would still call it.
            let calls_itself = nodes.iter().any(|&node| {
                self.known_target(node)
                    .is_some_and(|(target, _)| target == index as u32)
            });
            if !calls_itself && (single_call || !calls_local) {
                candidates.insert(
                    index as u32,
                    Expandable {
                        body,
                        single_call_only: !small || calls_local,
                    },
                );
            }
        }
        candidates
    }

    /// How many call sites in this file name each function exactly.
    fn known_call_counts(&self) -> HashMap<u32, usize> {
        let mut counts: HashMap<u32, usize> = HashMap::default();
        for function in &self.functions {
            let Some(body) = function.body else {
                continue;
            };
            for site in self.call_sites_in(body) {
                if let Some((target, _)) = self.known_target(site) {
                    *counts.entry(target).or_default() += 1;
                }
            }
        }
        counts
    }

    fn call_sites_in(&self, body: ExprId) -> Vec<ExprId> {
        let mut nodes = HashSet::default();
        crate::inline_expansion::mark_subtree(self, body, &mut nodes);
        let mut sites: Vec<ExprId> = nodes
            .into_iter()
            .filter(|&node| {
                matches!(
                    self.expr(node),
                    IrExpr::Call { .. } | IrExpr::New { .. } | IrExpr::MethodCall { .. }
                )
            })
            .collect();
        sites.sort_unstable();
        sites
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib;

    /// A class with an initializer of its own, whose construction the pass expands.
    const P: &str = "class P(var a: Int) { var b = 1 }\n";

    fn expanded(source: &str) -> IrFile {
        let mut ir = lower_single_source_with_jvm_stdlib(source, "KnownCallExpansion");
        let none = vec![false; ir.classes.len()];
        ir.expand_known_calls(&none);
        ir
    }

    /// How many calls `function` still makes to functions named with `prefix`.
    fn calls_left(ir: &IrFile, function: &str, prefix: &str) -> usize {
        let index = ir
            .functions
            .iter()
            .position(|f| f.name == function)
            .unwrap();
        let body = ir.functions[index].body.unwrap();
        ir.call_sites_in(body)
            .into_iter()
            .filter_map(|site| ir.known_target(site))
            .filter(|&(target, _)| ir.functions[target as usize].name.starts_with(prefix))
            .count()
    }

    #[test]
    fn a_call_no_object_crosses_keeps_its_call() {
        let ir = expanded(&format!(
            "{P}fun inside(n: Int): Int {{ val p = P(n); return p.a * p.b }}\n\
             fun twice(n: Int): Int = n * 2\n\
             fun run(): Int = inside(10) + twice(1) + twice(2)\n"
        ));
        assert_eq!(calls_left(&ir, "run", ""), 3);
    }

    #[test]
    fn a_call_that_returns_its_object_is_expanded() {
        let ir = expanded(&format!(
            "{P}fun make(n: Int): P = P(n)\n\
             fun run(): Int = make(10).a\n"
        ));
        assert_eq!(calls_left(&ir, "run", ""), 0);
    }

    #[test]
    fn a_call_given_the_callers_object_is_expanded() {
        let ir = expanded(&format!(
            "{P}fun read(p: P): Int = p.a + p.b\n\
             fun run(): Int = read(P(10))\n"
        ));
        assert_eq!(calls_left(&ir, "run", ""), 0);
    }

    #[test]
    fn copies_stop_at_the_callers_growth_budget() {
        let mut source = String::from(P);
        let mut calls = String::from("fun run(): Int { var t = 0\n");
        for i in 0..400 {
            source += &format!("fun f{i}(n: Int): P = P(n * {i})\n");
            calls += &format!("t += f{i}({i}).a\n");
        }
        source += &calls;
        source += "return t }\n";
        let ir = expanded(&source);
        let left = calls_left(&ir, "run", "");
        assert!((1..400).contains(&left), "{left} of the 400 calls are left");
    }

    #[test]
    fn single_call_copies_stop_at_the_callers_budget() {
        let mut source = String::from(P);
        let mut calls = String::from("fun run(): Int { var t = 0\n");
        for i in 0..100 {
            source += &format!(
                "fun f{i}(n: Int): P {{ val p = P(n); p.a += g{i}(n); return p }}\n\
                 fun g{i}(n: Int): Int = n * {i}\n"
            );
            calls += &format!("t += f{i}({i}).a\n");
        }
        source += &calls;
        source += "return t }\n";
        let ir = expanded(&source);
        let left = calls_left(&ir, "run", "f");
        assert!(
            (50..100).contains(&left),
            "{left} of the 100 calls are left"
        );
    }
}
