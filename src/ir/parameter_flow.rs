//! How each function uses its parameters: the escape facts a backend reads to keep an object
//! in the frame of the function that builds it (`FunctionFlow`, one per function, on
//! [`FunctionFacts`](super::FunctionFacts)).
//!
//! The pass is common to every target and decides only from the checked IR. A use it cannot name
//! is [`Escape::Yes`]; a function it has no fact for reads as unknown, so a consumer that finds
//! nothing keeps today's behavior.

use super::{Callee, ExprId, FunId, IrExpr, IrFile, IrTypeOp};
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
}

/// What the iteration reads about the callees of a function: the flow each analyzed function has so
/// far, and for a declaration a call can dispatch from, every implementation it can run.
struct Known {
    flows: HashMap<FunId, Vec<ParamFlow>>,
    /// Per declaration, the functions a virtual call of it may run. Only a declaration whose every
    /// implementation the program contains has an entry.
    implementations: HashMap<FunId, Vec<FunId>>,
}

impl Known {
    /// The flow of parameter `position` of `callee`, joined over every implementation a call of it
    /// can run. A declaration without a body has nothing of its own to add; one with an
    /// implementation we have no flow for is unknown.
    fn param(&self, ir: &IrFile, callee: FunId, position: usize) -> Option<ParamFlow> {
        let Some(targets) = self.implementations.get(&callee) else {
            return self.flows.get(&callee)?.get(position).copied();
        };
        let mut joined = ParamFlow::NOTHING;
        let mut analyzed = 0;
        for &target in targets.iter().chain(std::iter::once(&callee)) {
            if ir.functions[target as usize].body.is_none() && target == callee {
                continue;
            }
            joined.join(*self.flows.get(&target)?.get(position)?);
            analyzed += 1;
        }
        (analyzed > 0).then_some(joined)
    }
}

impl IrFile {
    /// The flow of `function`'s parameters, when the pass has analyzed it.
    pub fn function_flow(&self, function: FunId) -> Option<&FunctionFlow> {
        self.function_facts.get(function).flow.as_ref()
    }

    /// Record a [`FunctionFlow`] for every function of this file whose body is a plain checked
    /// body. Calls are followed only through a callee the checker selected as one function of this
    /// file; recursion starts from "nothing happens" and rises to a fixed point.
    pub fn compute_function_flows(&mut self, closed_world: bool) {
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut sites: HashMap<FunId, Sites> = HashMap::default();
        for (index, function) in self.functions.iter().enumerate() {
            let function_id = index as FunId;
            if function.body.is_none() || suspend.contains(&function_id) {
                continue;
            }
            sites.insert(function_id, Sites::collect(self, function_id));
        }
        let mut known = Known {
            flows: sites
                .keys()
                .map(|&function| {
                    (
                        function,
                        vec![ParamFlow::NOTHING; self.physical_arity(function)],
                    )
                })
                .collect(),
            implementations: if closed_world {
                self.closed_implementations()
            } else {
                HashMap::default()
            },
        };
        loop {
            let mut changed = false;
            for (&function, function_sites) in &sites {
                let next = function_sites.flow(self, &known);
                if known.flows[&function] != next {
                    known.flows.insert(function, next);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (function, params) in &known.flows {
            self.function_facts.get_mut(*function).flow = Some(FunctionFlow {
                params: params.clone(),
            });
        }
        // A member of a class something may extend is what its own body does, not what a call
        // dispatching from it does: with no complete set of implementations it has no fact, so a
        // consumer reading a virtual call's fact never sees a partial one.
        let overridable: Vec<FunId> = self
            .classes
            .iter()
            .filter(|class| !is_dispatch_final(class))
            .flat_map(|class| class.methods.iter().copied())
            .collect();
        for member in overridable {
            self.function_facts.get_mut(member).flow = None;
        }
        // A declaration a call can dispatch from answers with what every implementation does, so a
        // consumer reads one fact for a virtual call as it does for a direct one.
        for &declaration in known.implementations.keys() {
            let params = (0..self.physical_arity(declaration))
                .map(|position| known.param(self, declaration, position))
                .collect::<Option<Vec<_>>>();
            self.function_facts.get_mut(declaration).flow =
                params.map(|params| FunctionFlow { params });
        }
    }

    /// For each member declaration of this file, the implementations a call dispatching from it can
    /// run, when the file declares all of them: the declaration itself when it has a body, and every
    /// function that overrides it, directly or through another override. A member whose overrides
    /// could be declared elsewhere is the caller's to exclude; this lists only what the checked
    /// override edges of this file name.
    fn closed_implementations(&self) -> HashMap<FunId, Vec<FunId>> {
        let callable_of: HashMap<FunId, crate::fir::CallableId> = self
            .checked_callable_functions
            .iter()
            .map(|(&callable, &function)| (function, callable))
            .collect();
        // Overrides by the declaration they override, as the checked edges record them.
        let mut overriders: HashMap<crate::fir::CallableId, Vec<FunId>> = HashMap::default();
        for edge in self.function_overrides.values().flatten() {
            let crate::fir::ResolvedFunctionOverrideTarget::Module(overridden) = edge.overridden
            else {
                continue;
            };
            let implementation = match (edge.implementation_function, edge.implementation) {
                (Some(function), _) => Some(function),
                (None, crate::fir::ResolvedFunctionOverrideTarget::Module(callable)) => {
                    self.checked_callable_functions.get(&callable).copied()
                }
                (None, crate::fir::ResolvedFunctionOverrideTarget::External(_)) => None,
            };
            let Some(implementation) = implementation else {
                // An override this file cannot follow leaves its declaration open.
                overriders.entry(overridden).or_default().push(FunId::MAX);
                continue;
            };
            overriders
                .entry(overridden)
                .or_default()
                .push(implementation);
        }
        let mut result: HashMap<FunId, Vec<FunId>> = HashMap::default();
        'declaration: for (&function, &callable) in &callable_of {
            if self.functions[function as usize]
                .dispatch_receiver
                .is_none()
            {
                continue;
            }
            let mut found = Vec::new();
            let mut pending = vec![callable];
            let mut seen = HashSet::default();
            while let Some(current) = pending.pop() {
                if !seen.insert(current) {
                    continue;
                }
                for &implementation in overriders.get(&current).into_iter().flatten() {
                    if implementation == FunId::MAX
                        || self.functions[implementation as usize]
                            .dispatch_receiver
                            .is_none()
                        || self.physical_arity(implementation) != self.physical_arity(function)
                    {
                        continue 'declaration;
                    }
                    found.push(implementation);
                    if let Some(&next) = callable_of.get(&implementation) {
                        pending.push(next);
                    }
                }
            }
            if !found.is_empty() || self.functions[function as usize].body.is_some() {
                result.insert(function, found);
            }
        }
        result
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

    fn flow(&self, ir: &IrFile, known: &Known) -> Vec<ParamFlow> {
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
    fn classify(&self, ir: &IrFile, known: &Known, value: ExprId, depth: u32) -> ParamFlow {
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
        known: &Known,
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
            // An implicit coercion between the declared and the physical type hands on the same
            // object: what its result does, the value does.
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == value => self.classify(ir, known, holder, depth + 1),
            IrExpr::Return(Some(returned)) if *returned == value => ParamFlow {
                escape: Escape::IntoResult,
                ..ParamFlow::NOTHING
            },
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
                match known.param(ir, callee_function, position) {
                    Some(callee_param) => through(callee_param),
                    None => ParamFlow::UNKNOWN,
                }
            }
            // A virtual call of a declaration of this module: what every implementation the file
            // knows does with the argument, the receiver being parameter 0.
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
            } if matches!(
                &**callee,
                Callee::Virtual {
                    module_target: Some(_),
                    ..
                }
            ) =>
            {
                let Callee::Virtual {
                    module_target: Some(target),
                    ..
                } = &**callee
                else {
                    unreachable!("matched above")
                };
                let Some(&callee_function) = ir.checked_callable_functions.get(target) else {
                    return ParamFlow::UNKNOWN;
                };
                let callee_ir = &ir.functions[callee_function as usize];
                let held_as_argument = args.iter().filter(|&&arg| arg == value).count();
                let held_as_receiver = usize::from(*receiver == value);
                // Without the full set of implementations the call may run code this file never saw.
                if !known.implementations.contains_key(&callee_function)
                    || callee_ir.dispatch_receiver.is_none()
                    || args.len() != callee_ir.params.len()
                    || held_as_argument + held_as_receiver != 1
                {
                    return ParamFlow::UNKNOWN;
                }
                let position = if held_as_receiver == 1 {
                    0
                } else {
                    1 + args.iter().position(|&arg| arg == value).expect("counted")
                };
                match known.param(ir, callee_function, position) {
                    Some(callee_param) => through(callee_param),
                    None => ParamFlow::UNKNOWN,
                }
            }
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args,
                ..
            } => {
                // A member of a class nothing extends runs exactly this declaration; otherwise the
                // call is what every implementation the program holds does.
                let declaration = &ir.classes[*class as usize];
                let Some(&callee_function) = declaration.methods.get(*index as usize) else {
                    return ParamFlow::UNKNOWN;
                };
                let callee = &ir.functions[callee_function as usize];
                let held_as_argument = args.iter().filter(|&&arg| arg == Some(value)).count();
                let held_as_receiver = usize::from(*receiver == value);
                if !(is_dispatch_final(declaration)
                    || known.implementations.contains_key(&callee_function))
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
                match known.param(ir, callee_function, position) {
                    Some(callee_param) => through(callee_param),
                    None => ParamFlow::UNKNOWN,
                }
            }
            _ => ParamFlow::UNKNOWN,
        }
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
        flows_in_program(source, true)
    }

    fn flows_in_program(
        source: &str,
        closed_world: bool,
    ) -> HashMap<String, Vec<(Escape, bool, bool)>> {
        let mut ir = lower_single_source_with_jvm_stdlib(source, "ParameterFlows");
        crate::backend::local_properties::realize_with(
            &mut ir,
            crate::backend::local_properties::MemberAccess::Resolved,
        )
        .expect("realized property accesses");
        ir.compute_function_flows(closed_world);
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

    const SINKS: &str = "class Item(var n: Int)\n\
         var held: Item? = null\n\
         abstract class Sink { abstract fun take(i: Item)\n abstract fun hold(i: Item) }\n\
         class Counting : Sink() {\n var total = 0\n\
             override fun take(i: Item) { total += i.n }\n\
             override fun hold(i: Item) { held = i } }\n\
         class Skipping : Sink() {\n override fun take(i: Item) { }\n override fun hold(i: Item) { } }\n\
         fun viaTake(s: Sink, i: Item) { s.take(i) }\n\
         fun viaHold(s: Sink, i: Item) { s.hold(i) }\n\
         fun viaBoth(s: Sink, i: Item) { s.take(i); s.hold(i) }\n";

    #[test]
    fn a_virtual_call_is_what_every_override_the_program_holds_does() {
        let flows = flows(SINKS);
        // Counting.take reads it and Skipping.take ignores it: no override keeps it.
        assert_eq!(flows["viaTake"][1], (Escape::Never, false, true));
        // Counting.hold stores it, so the call may.
        assert_eq!(flows["viaHold"][1].0, Escape::Yes);
        assert_eq!(flows["viaBoth"][1].0, Escape::Yes);
        // The receiver is only dispatched on.
        assert_eq!(flows["viaTake"][0].0, Escape::Never);
    }

    #[test]
    fn a_virtual_call_is_unknown_when_other_files_may_override() {
        let flows = flows_in_program(SINKS, false);
        assert_eq!(flows["viaTake"][1].0, Escape::Yes);
    }
}
