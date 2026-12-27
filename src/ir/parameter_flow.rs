//! How each function uses its parameters: the escape facts a backend reads to keep an object
//! in the frame of the function that builds it (`FunctionFlow`, one per function, on
//! [`FunctionFacts`](super::FunctionFacts)).
//!
//! The pass is common to every target and decides only from the checked IR. A use it cannot name
//! is [`Escape::Yes`]; a function it has no fact for reads as unknown, so a consumer that finds
//! nothing keeps today's behavior.

use super::{Callee, ExprId, FunId, IrExpr, IrFile, IrIntrinsic};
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
    /// For a collection: its size may change (add, remove, clear). Never set for an array, whose
    /// elements are all `written` can do.
    pub resized: bool,
}

impl ParamFlow {
    /// What a parameter of an unknown function does.
    pub const UNKNOWN: ParamFlow = ParamFlow {
        escape: Escape::Yes,
        written: true,
        read: true,
        resized: true,
    };
    const NOTHING: ParamFlow = ParamFlow {
        escape: Escape::Never,
        written: false,
        read: false,
        resized: false,
    };

    fn join(&mut self, other: ParamFlow) {
        self.escape = self.escape.max(other.escape);
        self.written |= other.written;
        self.read |= other.read;
        self.resized |= other.resized;
    }
}

/// A local assigned exactly once, at its declaration ([`IrFile::single_write_locals`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SingleWriteLocal {
    pub slot: u32,
    /// The expression it is initialised with.
    pub init: ExprId,
    /// What every read of the local does with its value.
    pub flow: ParamFlow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionFlow {
    /// The physical parameters, the dispatch receiver first when the function has one.
    pub params: Vec<ParamFlow>,
}

/// What a target knows about a call the checked IR cannot see into: a library function, or a member
/// the runtime answers. The answer is exact or absent; an absent one reads as [`ParamFlow::UNKNOWN`].
pub trait ExternalFlows {
    /// What `call`, a call of `Callee::External`, does with `held`, one of its operands (the
    /// receiver or an argument). `None` when nothing is known.
    fn parameter(&self, ir: &IrFile, call: ExprId, held: ExprId) -> Option<ParamFlow>;
}

/// No call outside the file is known.
pub struct NoExternalFlows;

impl ExternalFlows for NoExternalFlows {
    fn parameter(&self, _: &IrFile, _: ExprId, _: ExprId) -> Option<ParamFlow> {
        None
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
    pub fn compute_function_flows(&mut self) {
        self.compute_function_flows_with(&NoExternalFlows);
    }

    /// [`Self::compute_function_flows`], reading what `externals` knows of calls outside the file.
    pub fn compute_function_flows_with(&mut self, externals: &dyn ExternalFlows) {
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut sites: HashMap<FunId, Sites> = HashMap::default();
        for (index, function) in self.functions.iter().enumerate() {
            let function_id = index as FunId;
            if function.body.is_none() || suspend.contains(&function_id) {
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
                let next = function_sites.flow(self, &flows, externals);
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
            self.function_facts.get_mut(function).flow = Some(FunctionFlow { params });
        }
    }

    /// The locals of `function` that are declared once with an initializer and never assigned
    /// again, each with that initializer and what the reads of the local do with the value (an
    /// array's elements count as its fields: `written` is an element store, `read` an element
    /// read or size). Needs the flows of this file's functions ([`Self::compute_function_flows`]):
    /// without them a local handed to a call reads as escaping. Parameters are not locals here.
    pub fn single_write_locals(&self, function: FunId) -> Vec<SingleWriteLocal> {
        self.single_write_locals_with(function, &NoExternalFlows)
    }

    /// [`Self::single_write_locals`], reading what `externals` knows of calls outside the file.
    pub fn single_write_locals_with(
        &self,
        function: FunId,
        externals: &dyn ExternalFlows,
    ) -> Vec<SingleWriteLocal> {
        if self.functions[function as usize].body.is_none() {
            return Vec::new();
        }
        let sites = Sites::collect(self, function);
        let known: HashMap<FunId, Vec<ParamFlow>> = (0..self.functions.len() as FunId)
            .filter_map(|callee| Some((callee, self.function_flow(callee)?.params.clone())))
            .collect();
        let mut found: Vec<SingleWriteLocal> = sites
            .inits
            .iter()
            .filter(|(slot, _)| !sites.reassigned.contains(slot) && **slot >= sites.arity)
            .map(|(&slot, &init)| {
                let mut flow = ParamFlow::NOTHING;
                for &read in sites.reads.get(&slot).into_iter().flatten() {
                    flow.join(sites.classify(self, &known, externals, read, 0));
                }
                SingleWriteLocal {
                    slot: slot as u32,
                    init,
                    flow,
                }
            })
            .collect();
        found.sort_by_key(|local| local.slot);
        found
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
    /// Each declared local's initializer.
    inits: HashMap<usize, ExprId>,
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
            inits: HashMap::default(),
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
                IrExpr::Variable { index, init, .. } => {
                    let first_declaration = sites.declared.insert(*index as usize);
                    if let Some(init) = init {
                        sites.inits.insert(*index as usize, *init);
                    }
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

    fn flow(
        &self,
        ir: &IrFile,
        known: &HashMap<FunId, Vec<ParamFlow>>,
        externals: &dyn ExternalFlows,
    ) -> Vec<ParamFlow> {
        (0..self.arity)
            .map(|slot| {
                // A parameter is declared by the signature: any `Variable` of its slot is another
                // declaration of it.
                if self.reassigned.contains(&slot) || self.declared.contains(&slot) {
                    return ParamFlow::UNKNOWN;
                }
                let mut flow = ParamFlow::NOTHING;
                for &read in self.reads.get(&slot).into_iter().flatten() {
                    flow.join(self.classify(ir, known, externals, read, 0));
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
        externals: &dyn ExternalFlows,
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
            flow.join(self.classify_holder(ir, known, externals, value, holder, depth));
        }
        flow
    }

    fn classify_holder(
        &self,
        ir: &IrFile,
        known: &HashMap<FunId, Vec<ParamFlow>>,
        externals: &dyn ExternalFlows,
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
            flow.resized |= callee_param.resized;
            match callee_param.escape {
                Escape::Never => {}
                Escape::Yes => flow.escape = Escape::Yes,
                Escape::IntoResult => {
                    flow.join(self.classify(ir, known, externals, holder, depth + 1));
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
                    flow.join(self.classify(ir, known, externals, read, depth + 1));
                }
                flow
            }
            IrExpr::Return(Some(returned)) if *returned == value => ParamFlow {
                escape: Escape::IntoResult,
                ..ParamFlow::NOTHING
            },
            // An array's elements stand for its fields.
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
            } if *receiver == value
                && !args.contains(&value)
                && matches!(
                    **callee,
                    Callee::Intrinsic {
                        operation: IrIntrinsic::ArrayGet { .. }
                            | IrIntrinsic::ArraySet
                            | IrIntrinsic::ArraySize,
                        ..
                    }
                ) =>
            {
                let stores = matches!(
                    **callee,
                    Callee::Intrinsic {
                        operation: IrIntrinsic::ArraySet,
                        ..
                    }
                );
                ParamFlow {
                    escape: Escape::Never,
                    written: stores,
                    read: !stores,
                    resized: false,
                }
            }
            // A call the file cannot see into: the target says what it does with the operand.
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } if matches!(**callee, Callee::External { .. }) => {
                let held = usize::from(*dispatch_receiver == Some(value))
                    + args.iter().filter(|&&arg| arg == value).count();
                if held != 1 {
                    return ParamFlow::UNKNOWN;
                }
                match externals.parameter(ir, holder, value) {
                    Some(callee_param) => through(callee_param),
                    None => ParamFlow::UNKNOWN,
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
    use crate::types::Ty;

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

    fn array_ty() -> Ty {
        Ty::obj("kotlin/IntArray")
    }

    fn intrinsic_call(
        ir: &mut IrFile,
        operation: IrIntrinsic,
        receiver: ExprId,
        args: Vec<ExprId>,
        ret: Ty,
    ) -> ExprId {
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic { operation, ret }),
            dispatch_receiver: Some(receiver),
            args,
        })
    }

    fn function(ir: &mut IrFile, name: &str, params: Vec<Ty>, stmts: Vec<ExprId>) -> FunId {
        let body = ir.add_expr(IrExpr::Block { stmts, value: None });
        ir.add_fun(crate::ir::IrFunction {
            name: name.to_string(),
            params,
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        })
    }

    /// A function whose local `slot` is `IntArray(3)`; `uses` builds the statements after it, the
    /// first of which gets the array as `GetValue(slot)`.
    fn array_user(
        ir: &mut IrFile,
        name: &str,
        slot: u32,
        uses: impl FnOnce(&mut IrFile, &dyn Fn(&mut IrFile) -> ExprId) -> Vec<ExprId>,
    ) -> FunId {
        let size = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(3)));
        let array = ir.add_expr(IrExpr::NewArray {
            array_type: array_ty(),
            size,
        });
        let declaration = ir.add_expr(IrExpr::Variable {
            index: slot,
            ty: array_ty(),
            init: Some(array),
            named: true,
        });
        let read = move |ir: &mut IrFile| ir.add_expr(IrExpr::GetValue(slot));
        let mut stmts = vec![declaration];
        stmts.extend(uses(ir, &read));
        function(ir, name, Vec::new(), stmts)
    }

    fn zero(ir: &mut IrFile) -> ExprId {
        ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(0)))
    }

    #[test]
    fn an_array_local_is_told_apart_by_what_its_reads_do() {
        let mut ir = IrFile::default();
        // first(a: IntArray) reads an element; store(a: IntArray) writes one.
        let first_read = ir.add_expr(IrExpr::GetValue(0));
        let index = zero(&mut ir);
        let get = intrinsic_call(
            &mut ir,
            IrIntrinsic::array_get(),
            first_read,
            vec![index],
            Ty::Int,
        );
        let first = function(&mut ir, "first", vec![array_ty()], vec![get]);
        let store_read = ir.add_expr(IrExpr::GetValue(0));
        let (index, value) = (zero(&mut ir), zero(&mut ir));
        let set = intrinsic_call(
            &mut ir,
            IrIntrinsic::ArraySet,
            store_read,
            vec![index, value],
            Ty::Unit,
        );
        let store = function(&mut ir, "store", vec![array_ty()], vec![set]);

        let read_only = array_user(&mut ir, "readOnly", 0, |ir, array| {
            let (a, b) = (array(ir), array(ir));
            let index = zero(ir);
            let size = intrinsic_call(ir, IrIntrinsic::ArraySize, a, vec![], Ty::Int);
            let get = intrinsic_call(ir, IrIntrinsic::array_get(), b, vec![index], Ty::Int);
            vec![size, get]
        });
        let written = array_user(&mut ir, "written", 0, |ir, array| {
            let a = array(ir);
            let (index, value) = (zero(ir), zero(ir));
            vec![intrinsic_call(
                ir,
                IrIntrinsic::ArraySet,
                a,
                vec![index, value],
                Ty::Unit,
            )]
        });
        let returned = array_user(&mut ir, "returned", 0, |ir, array| {
            let a = array(ir);
            vec![ir.add_expr(IrExpr::Return(Some(a)))]
        });
        let passed = |ir: &mut IrFile, name: &str, callee: FunId| {
            array_user(ir, name, 0, |ir, array| {
                let a = array(ir);
                vec![ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::Local {
                        function: callee,
                        type_arguments: Box::new([]),
                    }),
                    dispatch_receiver: None,
                    args: vec![a],
                })]
            })
        };
        let passed_to_read = passed(&mut ir, "passedToRead", first);
        let passed_to_store = passed(&mut ir, "passedToStore", store);
        let reassigned = array_user(&mut ir, "reassigned", 0, |ir, array| {
            let size = zero(ir);
            let other = ir.add_expr(IrExpr::NewArray {
                array_type: array_ty(),
                size,
            });
            let assign = ir.add_expr(IrExpr::SetValue {
                var: 0,
                value: other,
            });
            let a = array(ir);
            vec![assign, ir.add_expr(IrExpr::Return(Some(a)))]
        });
        ir.compute_function_flows();

        let flow = |function| {
            ir.single_write_locals(function)
                .iter()
                .map(|local| (local.flow.escape, local.flow.written, local.flow.read))
                .collect::<Vec<_>>()
        };
        assert_eq!(flow(read_only), [(Escape::Never, false, true)]);
        assert_eq!(flow(written), [(Escape::Never, true, false)]);
        assert_eq!(flow(returned), [(Escape::IntoResult, false, false)]);
        assert_eq!(flow(passed_to_read), [(Escape::Never, false, true)]);
        assert_eq!(flow(passed_to_store), [(Escape::Never, true, false)]);
        assert!(flow(reassigned).is_empty());
    }

    /// An oracle that answers one fixed flow for every external call.
    struct Fixed(ParamFlow);

    impl ExternalFlows for Fixed {
        fn parameter(&self, _: &IrFile, _: ExprId, _: ExprId) -> Option<ParamFlow> {
            Some(self.0)
        }
    }

    fn external_call(ir: &mut IrFile, receiver: ExprId, args: Vec<ExprId>) -> ExprId {
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                target: crate::fir::ExternalCallableId::from_raw(7),
                default_provider: None,
                params: Vec::new(),
                ret: Ty::Unit,
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
                delegated_forwarder: None,
            }),
            dispatch_receiver: Some(receiver),
            args,
        })
    }

    #[test]
    fn a_call_outside_the_file_is_what_the_target_says_and_nothing_otherwise() {
        let build = |ir: &mut IrFile| {
            let read = ir.add_expr(IrExpr::GetValue(0));
            let call = external_call(ir, read, Vec::new());
            function(ir, "f", vec![array_ty()], vec![call])
        };
        let mut unknown = IrFile::default();
        let f = build(&mut unknown);
        unknown.compute_function_flows();
        assert_eq!(
            unknown.function_flow(f).unwrap().params,
            [ParamFlow::UNKNOWN]
        );

        let mut grows = IrFile::default();
        let f = build(&mut grows);
        let says = ParamFlow {
            escape: Escape::Never,
            written: false,
            read: true,
            resized: true,
        };
        grows.compute_function_flows_with(&Fixed(says));
        assert_eq!(grows.function_flow(f).unwrap().params, [says]);
    }

    #[test]
    fn a_receiver_held_twice_by_an_external_call_is_unknown() {
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let call = external_call(&mut ir, receiver, vec![receiver]);
        let f = function(&mut ir, "f", vec![array_ty()], vec![call]);
        ir.compute_function_flows_with(&Fixed(ParamFlow {
            escape: Escape::Never,
            written: false,
            read: false,
            resized: false,
        }));
        assert_eq!(ir.function_flow(f).unwrap().params, [ParamFlow::UNKNOWN]);
    }
}
