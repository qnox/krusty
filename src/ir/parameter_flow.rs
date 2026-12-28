//! How each function uses its parameters: the escape facts a backend reads to keep an object
//! in the frame of the function that builds it (`FunctionFlow`, one per function, on
//! [`FunctionFacts`](super::FunctionFacts)).
//!
//! The pass is common to every target and decides only from the checked IR. A use it cannot name
//! is [`Escape::Yes`]; a function it has no fact for reads as unknown, so a consumer that finds
//! nothing keeps today's behavior.

use super::{Callee, ExprId, FunId, IrExpr, IrFile};
use crate::fx_hash::{HashMap, HashSet};

/// Where a parameter's object may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Escape {
    /// Only its fields are read or written, or it is passed on to parameters that are the same.
    Never,
    /// It may also be the function's result (directly, or inside the result of a call that
    /// returns it). Nothing else holds it afterwards.
    IntoResult,
    /// Stored, captured, thrown, compared, or passed to code this pass cannot see.
    Yes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamFlow {
    pub escape: Escape,
    /// A field of the object may be assigned.
    pub written: bool,
    /// A field of the object may be read.
    pub read: bool,
}

impl ParamFlow {
    /// What a parameter of an unknown function does.
    pub const UNKNOWN: ParamFlow = ParamFlow {
        escape: Escape::Yes,
        written: true,
        read: true,
    };
    const NOTHING: ParamFlow = ParamFlow {
        escape: Escape::Never,
        written: false,
        read: false,
    };

    fn join(&mut self, other: ParamFlow) {
        self.escape = self.escape.max(other.escape);
        self.written |= other.written;
        self.read |= other.read;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionFlow {
    /// The physical parameters, the dispatch receiver first when the function has one.
    pub params: Vec<ParamFlow>,
    /// Whether the function is a suspend function. The flow of its parameters holds for the whole
    /// of its execution, suspensions included, so a caller may keep an argument alive across the
    /// call only where its own storage survives a suspension.
    pub suspends: bool,
}

impl IrFile {
    /// The flow of `function`'s parameters, when the pass has analyzed it.
    pub fn function_flow(&self, function: FunId) -> Option<&FunctionFlow> {
        self.function_facts.get(function).flow.as_ref()
    }

    /// Record a [`FunctionFlow`] for every function of this file whose body is a plain checked
    /// body. Calls are followed only through a callee the checker selected as one function of this
    /// file; recursion starts from "nothing happens" and rises to a fixed point.
    pub fn compute_function_flows(&mut self) {
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut sites: HashMap<FunId, Sites> = HashMap::default();
        for (index, function) in self.functions.iter().enumerate() {
            let function_id = index as FunId;
            if function.body.is_none() {
                continue;
            }
            sites.insert(function_id, Sites::collect(self, function_id));
        }
        let mut flows: HashMap<FunId, Vec<ParamFlow>> = sites
            .keys()
            .map(|&function| {
                (
                    function,
                    vec![ParamFlow::NOTHING; self.physical_arity(function)],
                )
            })
            .collect();
        loop {
            let mut changed = false;
            for (&function, function_sites) in &sites {
                let next = function_sites.flow(self, &flows);
                if flows[&function] != next {
                    flows.insert(function, next);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (function, params) in flows {
            self.function_facts.get_mut(function).flow = Some(FunctionFlow {
                params,
                suspends: suspend.contains(&function),
            });
        }
    }

    fn physical_arity(&self, function: FunId) -> usize {
        let function = &self.functions[function as usize];
        function.params.len() + usize::from(function.dispatch_receiver.is_some())
    }
}

/// The uses of one function's parameters, each with the node that holds it.
struct Sites {
    arity: usize,
    parents: HashMap<ExprId, Vec<ExprId>>,
    /// Per local, the `GetValue` nodes that read it.
    reads: HashMap<usize, Vec<ExprId>>,
    /// Locals that are assigned after they are declared, or declared twice: their value is not
    /// one object.
    reassigned: HashSet<usize>,
    /// The locals declared with an initializer, each declared once.
    declared: HashSet<usize>,
}

impl Sites {
    fn collect(ir: &IrFile, function: FunId) -> Sites {
        let arity = ir.physical_arity(function);
        let mut sites = Sites {
            arity,
            parents: HashMap::default(),
            reads: HashMap::default(),
            reassigned: HashSet::default(),
            declared: HashSet::default(),
        };
        let mut pending = vec![ir.functions[function as usize].body.expect("a body")];
        let mut seen = HashSet::default();
        while let Some(parent) = pending.pop() {
            if !seen.insert(parent) {
                continue;
            }
            match ir.expr(parent) {
                IrExpr::SetValue { var, .. } => {
                    sites.reassigned.insert(*var as usize);
                }
                IrExpr::Variable { index, .. } => {
                    let first_declaration = sites.declared.insert(*index as usize);
                    sites
                        .reassigned
                        .extend((!first_declaration).then_some(*index as usize));
                }
                _ => {}
            }
            crate::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                if let IrExpr::GetValue(slot) = ir.expr(child) {
                    sites.reads.entry(*slot as usize).or_default().push(child);
                }
                sites.parents.entry(child).or_default().push(parent);
                pending.push(child);
            });
        }
        sites
    }

    fn flow(&self, ir: &IrFile, known: &HashMap<FunId, Vec<ParamFlow>>) -> Vec<ParamFlow> {
        (0..self.arity)
            .map(|slot| {
                // A parameter is declared by the signature: any `Variable` of its slot is another
                // declaration of it.
                if self.reassigned.contains(&slot) || self.declared.contains(&slot) {
                    return ParamFlow::UNKNOWN;
                }
                let mut flow = ParamFlow::NOTHING;
                for &read in self.reads.get(&slot).into_iter().flatten() {
                    flow.join(self.classify(ir, known, read, 0));
                }
                flow
            })
            .collect()
    }

    /// What the holders of `value` do with it, following a call that hands it back. A node two
    /// parents share (the receiver of a compound assignment) is held by both.
    fn classify(
        &self,
        ir: &IrFile,
        known: &HashMap<FunId, Vec<ParamFlow>>,
        value: ExprId,
        depth: u32,
    ) -> ParamFlow {
        let Some(holders) = self.parents.get(&value) else {
            return ParamFlow::UNKNOWN;
        };
        if depth > 6 {
            return ParamFlow::UNKNOWN;
        }
        let mut flow = ParamFlow::NOTHING;
        for &holder in holders {
            flow.join(self.classify_holder(ir, known, value, holder, depth));
        }
        flow
    }

    fn classify_holder(
        &self,
        ir: &IrFile,
        known: &HashMap<FunId, Vec<ParamFlow>>,
        value: ExprId,
        holder: ExprId,
        depth: u32,
    ) -> ParamFlow {
        let mut flow = ParamFlow::NOTHING;
        // What a callee's parameter does with the argument; a result that may be the argument is
        // followed on.
        let mut through = |callee_param: ParamFlow| {
            flow.read |= callee_param.read;
            flow.written |= callee_param.written;
            match callee_param.escape {
                Escape::Never => {}
                Escape::Yes => flow.escape = Escape::Yes,
                Escape::IntoResult => {
                    flow.join(self.classify(ir, known, holder, depth + 1));
                    flow.escape = flow.escape.max(Escape::IntoResult);
                }
            }
            flow
        };
        match ir.expr(holder) {
            IrExpr::GetField { receiver, .. } if *receiver == value => ParamFlow {
                read: true,
                ..ParamFlow::NOTHING
            },
            IrExpr::SetField {
                receiver,
                value: stored,
                ..
            } if *receiver == value && *stored != value => ParamFlow {
                written: true,
                ..ParamFlow::NOTHING
            },
            // A `val` that only copies the value is the value: what its reads do, it does.
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } if *init == value && !self.reassigned.contains(&(*index as usize)) => {
                let mut flow = ParamFlow::NOTHING;
                for &read in self.reads.get(&(*index as usize)).into_iter().flatten() {
                    flow.join(self.classify(ir, known, read, depth + 1));
                }
                flow
            }
            IrExpr::Return(Some(returned)) if *returned == value => ParamFlow {
                escape: Escape::IntoResult,
                ..ParamFlow::NOTHING
            },
            // Calling a function value runs its body with the arguments and keeps nothing of it,
            // unless the value is a class of its own that implements the function type: such a
            // class is not one a consumer may place by this fact (see `frame_class`).
            IrExpr::InvokeFunction { func, args, .. }
                if *func == value && !args.contains(&value) =>
            {
                ParamFlow {
                    read: true,
                    ..ParamFlow::NOTHING
                }
            }
            IrExpr::Call {
                callee,
                dispatch_receiver: None,
                args,
            } => {
                let Some(callee_function) = direct_function(callee) else {
                    return ParamFlow::UNKNOWN;
                };
                let callee_ir = &ir.functions[callee_function as usize];
                let Some(position) = args.iter().position(|&arg| arg == value) else {
                    return ParamFlow::UNKNOWN;
                };
                if args.iter().filter(|&&arg| arg == value).count() != 1
                    || callee_ir.dispatch_receiver.is_some()
                    || args.len() != callee_ir.params.len()
                {
                    return ParamFlow::UNKNOWN;
                }
                match known
                    .get(&callee_function)
                    .and_then(|callee_flow| callee_flow.get(position))
                {
                    Some(&callee_param) => through(callee_param),
                    None => ParamFlow::UNKNOWN,
                }
            }
            // The entry of a suspend function constructs its machine from the parameters; the
            // machine's fields hold them for the rest of the call.
            IrExpr::New { internal, args, .. } => {
                self.machine_parameter(ir, known, *internal, args, value, depth)
            }
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args,
                ..
            } => {
                // A member of a class nothing extends runs exactly this declaration.
                let declaration = &ir.classes[*class as usize];
                let Some(&callee_function) = declaration.methods.get(*index as usize) else {
                    return ParamFlow::UNKNOWN;
                };
                let callee = &ir.functions[callee_function as usize];
                let held_as_argument = args.iter().filter(|&&arg| arg == Some(value)).count();
                let held_as_receiver = usize::from(*receiver == value);
                if !is_dispatch_final(declaration)
                    || callee.dispatch_receiver.is_none()
                    || args.len() != callee.params.len()
                    || held_as_argument + held_as_receiver != 1
                {
                    return ParamFlow::UNKNOWN;
                }
                let position = if held_as_receiver == 1 {
                    0
                } else {
                    1 + args
                        .iter()
                        .position(|&arg| arg == Some(value))
                        .expect("counted")
                };
                match known
                    .get(&callee_function)
                    .and_then(|callee_flow| callee_flow.get(position))
                {
                    Some(&callee_param) => through(callee_param),
                    None => ParamFlow::UNKNOWN,
                }
            }
            _ => ParamFlow::UNKNOWN,
        }
    }
}

impl Sites {
    /// What the machine `internal` built from `args` does with the parameter `value`, which it
    /// stores in one field: the reads of that field in the machine's `invokeSuspend`, which are
    /// all its code. A machine with another body of its own, or one that stores the field again,
    /// is not understood.
    fn machine_parameter(
        &self,
        ir: &IrFile,
        known: &HashMap<FunId, Vec<ParamFlow>>,
        internal: crate::types::TypeName,
        args: &[ExprId],
        value: ExprId,
        depth: u32,
    ) -> ParamFlow {
        let Some(class) = ir.class_id_by_name(internal) else {
            return ParamFlow::UNKNOWN;
        };
        let declaration = &ir.classes[class as usize];
        let Some(position) = args.iter().position(|&arg| arg == value) else {
            return ParamFlow::UNKNOWN;
        };
        let stored = declaration.ctor_args.get(position);
        let (Some(field), true) = (
            stored.and_then(|argument| argument.field_index),
            stored.is_some_and(|argument| argument.is_field),
        ) else {
            return ParamFlow::UNKNOWN;
        };
        let machine_of_function = declaration.is_compiler_generated
            && matches!(
                declaration.enclosure,
                Some(crate::ir::IrEnclosure::Function(_))
            );
        let runs: Vec<FunId> = declaration
            .methods
            .iter()
            .copied()
            .filter(|&method| ir.functions[method as usize].body.is_some())
            .collect();
        if !machine_of_function
            || args.iter().filter(|&&arg| arg == value).count() != 1
            || runs.is_empty()
            || runs
                .iter()
                .any(|&method| ir.functions[method as usize].name != "invokeSuspend")
        {
            return ParamFlow::UNKNOWN;
        }
        let is_this = |receiver: ExprId| matches!(ir.expr(receiver), IrExpr::GetValue(0));
        let mut flow = ParamFlow::NOTHING;
        for run in runs {
            let inner = Sites::collect(ir, run);
            let stored_again = inner.parents.values().flatten().any(|&holder| {
                matches!(
                    ir.expr(holder),
                    IrExpr::SetField { class: owner, index, .. } if *owner == class && *index == field
                )
            });
            if stored_again || inner.reassigned.contains(&0) {
                return ParamFlow::UNKNOWN;
            }
            for &read in inner.parents.keys() {
                if matches!(
                    ir.expr(read),
                    IrExpr::GetField { receiver, class: owner, index }
                        if *owner == class && *index == field && is_this(*receiver)
                ) {
                    flow.join(inner.classify(ir, known, read, depth + 1));
                }
            }
        }
        flow
    }
}

/// Whether no class can extend `declaration`, so a member call on it runs its own declaration.
pub fn is_dispatch_final(declaration: &super::IrClass) -> bool {
    !(declaration.is_open
        || declaration.is_abstract
        || declaration.is_sealed
        || declaration.is_interface
        || declaration.is_enum
        || declaration.is_anonymous_object)
}

/// The function of this file a call names directly, with every argument supplied.
fn direct_function(callee: &Callee) -> Option<FunId> {
    match callee {
        Callee::Local { function, .. } | Callee::ClassStatic { function, .. } => Some(*function),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib;

    fn flows(source: &str) -> HashMap<String, Vec<(Escape, bool, bool)>> {
        let mut ir = lower_single_source_with_jvm_stdlib(source, "ParameterFlows");
        crate::backend::local_properties::realize_with(
            &mut ir,
            crate::backend::local_properties::MemberAccess::Resolved,
        )
        .expect("realized property accesses");
        ir.compute_function_flows();
        ir.functions
            .iter()
            .enumerate()
            .filter_map(|(index, function)| {
                let flow = ir.function_flow(index as FunId)?;
                Some((
                    function.name.clone(),
                    flow.params
                        .iter()
                        .map(|p| (p.escape, p.written, p.read))
                        .collect(),
                ))
            })
            .collect()
    }

    #[test]
    fn reads_writes_returns_and_stores_are_told_apart() {
        let flows = flows(
            "class Box(var n: Int)\n\
             var held: Box? = null\n\
             fun read(b: Box): Int = b.n\n\
             fun write(b: Box) { b.n = 1 }\n\
             fun give(b: Box): Box { return b }\n\
             fun keep(b: Box) { held = b }\n\
             fun passRead(b: Box): Int { return read(b) }\n\
             fun passGive(b: Box): Box { return give(b) }\n\
             fun passKeep(b: Box) { keep(b) }\n\
             fun grow(b: Box) { b.n += 1 }\n\
             fun copyThenKeep(b: Box) { val copy = b; held = copy }\n\
             fun copyThenRead(b: Box): Int { val copy = b; return copy.n }\n",
        );
        assert_eq!(flows["read"], [(Escape::Never, false, true)]);
        assert_eq!(flows["write"], [(Escape::Never, true, false)]);
        assert_eq!(flows["give"], [(Escape::IntoResult, false, false)]);
        assert_eq!(flows["keep"][0].0, Escape::Yes);
        assert_eq!(flows["passRead"], [(Escape::Never, false, true)]);
        assert_eq!(flows["passGive"], [(Escape::IntoResult, false, false)]);
        assert_eq!(flows["passKeep"][0].0, Escape::Yes);
        assert_eq!(flows["grow"], [(Escape::Never, true, true)]);
        assert_eq!(flows["copyThenKeep"][0].0, Escape::Yes);
        assert_eq!(flows["copyThenRead"], [(Escape::Never, false, true)]);
    }
}
