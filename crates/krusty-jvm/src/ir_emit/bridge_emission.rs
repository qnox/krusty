//! JVM emission of bridge methods.
//!
//! A bridge exists because a supertype's erased signature differs from the override's. Everything
//! that adapts the two — the type-safe barrier, the argument checkcast/unbox/convert, the delegated
//! call, and the RETURN adapter — lives here rather than in the emitter facade, so the physical
//! boxing and carrier decisions stay in one JVM-owned place.

use super::type_operation_emission::emit_instance_test;
use super::{
    box_prim_free, emit_num_conv, emit_return, emit_value_class_box_adapter,
    emit_value_class_unbox_adapter, jvm_declared_ty, jvm_function_params, jvm_tys, jvm_value_ty,
    load, local_variable_desc, method_descriptor, slot_words, type_descriptor, unbox_prim_from,
    verif_for_jvm_free, ClassWriter, CodeBuilder, EmitEnv, EmitRun, JvmSignatureFormatter,
    VerifType,
};
use krusty::ir::IrFile;
use krusty::types::Ty;

mod abstract_builtin_overrides;
mod read_only_stubs;

struct BridgeMethodHeader<'a> {
    bridge: &'a krusty::ir::Bridge,
    packs_arguments: bool,
    erased_copy: bool,
    entry: Option<&'a EntryHeader>,
    signature: Option<&'a str>,
    owner_is_interface: bool,
}

fn finish_bridge(
    run: &EmitRun,
    cw: &mut ClassWriter,
    desc: &str,
    code: &mut CodeBuilder,
    locals: u16,
    header: BridgeMethodHeader<'_>,
) {
    let BridgeMethodHeader {
        bridge,
        packs_arguments,
        erased_copy,
        entry,
        signature,
        owner_is_interface,
    } = header;
    let name = bridge.name.as_str();
    if let Some(entry) = entry {
        code.ensure_locals(locals);
        code.link();
        if run.add_method_sig(
            cw,
            entry.access,
            name,
            desc,
            code,
            entry.signature.as_deref(),
        ) {
            cw.set_method_parameters(name, desc, &entry.reflected);
        }
    } else if erased_copy && owner_is_interface {
        // The erased half of an interface's special bridge stays overridable.
        run.finish_code::<{ 0x0001 | 0x0040 | 0x1000 }>(cw, name, desc, code, locals);
    } else if packs_arguments || erased_copy {
        run.finish_code::<{ 0x0001 | 0x0010 | 0x0040 | 0x1000 }>(cw, name, desc, code, locals);
    } else if owner_is_interface && (bridge.special || bridge.barrier_plan.is_some()) {
        // A special collection bridge is a concrete JVM default even when its Kotlin member is
        // abstract. Interfaces cannot make it final, and kotlinc leaves it non-synthetic. This
        // includes mapped property entries such as `Collection.size`, which have no type barrier.
        run.finish_code_sig::<{ 0x0001 | 0x0040 }>(cw, name, desc, code, locals, signature);
    } else if bridge.special {
        run.finish_code_sig::<{ 0x0001 | 0x0010 | 0x0040 }>(
            cw, name, desc, code, locals, signature,
        );
    } else {
        run.finish_code::<{ 0x0001 | 0x0040 | 0x1000 }>(cw, name, desc, code, locals);
    }
}

fn barrier_instanceof_name(semantic: Ty, jvm: Ty) -> String {
    semantic.jvm_boxed_ref().map_or_else(
        || krusty::jvm::names::instanceof_internal_name(jvm),
        krusty::jvm::names::instanceof_internal_name,
    )
}

/// kotlinc's test of one erased argument against the override's type (`p is T`), returning the
/// neutral result when it fails: `instanceof` for a narrower class, through a `null` shortcut when
/// the type admits `null`, or a presence test for a type that erases to `Object`, which a type
/// admitting `null` reduces to a branch to the next instruction.
pub(super) fn emit_barrier_check(
    ir: &IrFile,
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    slot: u16,
    check: krusty::ir::CollectionBarrierCheck,
    class: &str,
    answer: &BarrierAnswer<'_>,
) {
    let next = code.new_label();
    code.aload(slot);
    match check {
        krusty::ir::CollectionBarrierCheck::Instance {
            admits_null,
            tested: tested_ty,
        } => {
            let role = ir.type_check_role(tested_ty);
            if admits_null {
                let present = code.new_label();
                let tested = code.new_label();
                code.dup();
                code.ifnonnull(present);
                code.pop();
                code.push_int(1, cw);
                code.goto(tested);
                code.bind(present);
                emit_instance_test(cw, code, role, class);
                code.bind(tested);
            } else {
                emit_instance_test(cw, code, role, class);
            }
            code.ifne(next);
            emit_barrier_answer(answer, cw, code);
        }
        krusty::ir::CollectionBarrierCheck::Presence { admits_null } => {
            code.ifnonnull(next);
            if !admits_null {
                emit_barrier_answer(answer, cw, code);
            }
        }
    }
    code.bind(next);
}

/// What a failed collection check returns from the method that makes it.
#[derive(Clone, Copy)]
pub(super) struct BarrierAnswer<'a> {
    pub(super) outcome: crate::collection_barriers::BarrierOutcome,
    /// The slot and JVM type of each declared parameter, in order.
    pub(super) arguments: &'a [(u16, Ty)],
    /// The JVM result of the checking method.
    pub(super) result: Ty,
}

pub(super) fn emit_barrier_answer(
    answer: &BarrierAnswer<'_>,
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
) {
    match answer.outcome {
        crate::collection_barriers::BarrierOutcome::Argument(index) => {
            let (slot, argument) = answer.arguments[usize::from(index)];
            load(argument, slot, code);
            adapt_inherited_result(cw, code, argument, answer.result);
            super::emit_return(answer.result, code);
        }
        crate::collection_barriers::BarrierOutcome::False => {
            code.push_int(0, cw);
            code.ireturn();
        }
        crate::collection_barriers::BarrierOutcome::NotFound => {
            code.push_int(-1, cw);
            code.ireturn();
        }
        crate::collection_barriers::BarrierOutcome::Null => {
            code.aconst_null();
            code.areturn();
        }
    }
}

/// Where a bridge's code starts once its parameter checks are done, and where it returns.
#[derive(Clone, Copy)]
struct BridgeCodeOffsets {
    body: u16,
    ret: u16,
}

/// An interface entry is kotlinc's generated forwarder of its member: it enters on the member's
/// signature line once its parameter checks are done and returns on the line the declaration ends
/// on, and it names `this` with the member's own parameter names (its carrier is `this` here).
fn attach_interface_entry_debug_tables(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    bridge: &krusty::ir::Bridge,
    descriptor: &str,
    offsets: BridgeCodeOffsets,
) {
    let Some(member) = bridge.target_function else {
        return;
    };
    let names =
        crate::parameter_names::function_locals(ir, member, &jvm_function_params(ir, member))
            .unwrap_or_default();
    let mut locals = vec![(String::from("this"), format!("L{};", c.fq_name()), 0u16)];
    let mut slot = 1u16;
    for (index, parameter) in jvm_tys(&bridge.erased_params).iter().enumerate() {
        // The entry is the declared member itself on the box, so its receiver local is named after
        // the entry's own (physical) name, as for any member extension.
        let name = if is_extension_receiver(bridge, index) {
            Some(crate::parameter_names::value_class_interface_entry_receiver(&bridge.name))
        } else {
            names.get(index + 1).cloned().flatten()
        };
        if let Some(name) = name {
            locals.push((name, local_variable_desc(*parameter), slot));
        }
        slot += slot_words(*parameter);
    }
    let entry = super::method_defaults::signature_line(ir, member);
    let line = entry.map(|line| (offsets.body, line));
    cw.set_method_debug(&bridge.name, descriptor, line, &locals);
    // The return's line is an entry of its own only below the entry line; on that same line the
    // method's one entry at its start already covers it.
    let end = ir.function_position(member).end_line;
    if let (Some(line), Some(end)) = (line, end.filter(|&end| Some(end) != entry)) {
        cw.set_method_lines(&bridge.name, descriptor, &[line, (offsets.ret, end)]);
    }
}

fn is_extension_receiver(bridge: &krusty::ir::Bridge, index: usize) -> bool {
    matches!(
        bridge
            .parameters
            .get(index)
            .map(|parameter| &parameter.identity),
        Some(krusty::fir::ResolvedParameterIdentity::ExtensionReceiver)
    )
}

/// A value class's interface entry is an ordinary method, and kotlinc guards its parameters exactly
/// as the static member it calls guards them (that member's first parameter is the carrier).
fn emit_interface_entry_checks(
    ir: &IrFile,
    b: &krusty::ir::Bridge,
    parameters: &[Ty],
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
) {
    let Some(member) = b.target_function else {
        return;
    };
    let checks = &ir.functions[member as usize].param_checks;
    let names =
        crate::parameter_names::function_assertions(ir, member, &jvm_function_params(ir, member));
    let mut slot = 1u16;
    for (index, parameter) in parameters.iter().enumerate() {
        if checks.get(index + 1).is_some_and(Option::is_some) {
            // Unlike the static replacement, the entry keeps its extension receiver, quoted `<this>`.
            let name = if is_extension_receiver(b, index) {
                String::from("<this>")
            } else {
                names
                    .as_ref()
                    .and_then(|names| names.get(index + 1))
                    .and_then(Clone::clone)
                    .expect("a checked parameter carries an assertion spelling")
            };
            code.aload(slot);
            code.push_string(&name, cw);
            let check = cw.methodref(
                "kotlin/jvm/internal/Intrinsics",
                "checkNotNullParameter",
                "(Ljava/lang/Object;Ljava/lang/String;)V",
            );
            code.invokestatic(check, 2, 0);
        }
        slot += slot_words(*parameter);
    }
}

/// A bridge's member position, the one `jvm::bridges` orders the ordinary bridges by: its target
/// function's, else the position of the class's own property it implements. An inherited
/// implementation has none.
fn bridge_position(ir: &IrFile, c: &krusty::ir::IrClass, b: &krusty::ir::Bridge) -> u32 {
    b.target_function
        .and_then(|function| ir.facts(function).source_order.as_ref().copied())
        .or_else(|| {
            let implementation = b.property_implementation.as_ref()?;
            let property = ir.checked_properties.get(&implementation.property)?;
            let owner = &ir.classes[usize::try_from(property.class?).ok()?];
            (owner.fq_name_id() == c.fq_name_id()).then_some(property.source_order)
        })
        .unwrap_or(u32::MAX)
}

/// A value class's read-only collection stubs, which kotlinc adds before its value-class lowering
/// generates the representation members (`<init>`, `constructor-impl`, `box-impl`, ...), so they
/// precede those. [`emit_bridges`] then finds them written.
pub(super) fn emit_value_class_stubs(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    env: &EmitEnv<'_>,
) {
    read_only_stubs::emit_stubs(ir, c, cw, env);
}

/// Emit `ACC_BRIDGE|ACC_SYNTHETIC` methods: each has the supertype's erased descriptor, adapts its
/// arguments (type barrier / checkcast / unbox / numeric convert), delegates to the concrete override,
/// and adapts the return value back (box / numeric convert). A class's read-only collection stubs
/// precede its bridges, and their bridges merge into the ordinary ones in kotlinc's member order.
pub(super) fn emit_bridges(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    env: &EmitEnv<'_>,
) {
    read_only_stubs::emit_stubs(ir, c, cw, env);
    let class = ClassBridges::new(ir, c, env);
    let mut stub_bridges = read_only_stubs::StubBridges::of(ir, c, env);
    for (bridge_index, b) in c.bridges.iter().enumerate() {
        // An interface entry stands beside its static member, which emits it.
        if b.kind == krusty::ir::BridgeKind::ValueClassInterfaceEntry {
            continue;
        }
        stub_bridges.emit_before(bridge_position(ir, c, b), c, cw);
        let descriptor =
            method_descriptor(&jvm_tys(&b.erased_params), jvm_declared_ty(&b.erased_ret));
        if env.collection_members.inherited_bridges.replaces_ordinary(
            c.fq_name_id(),
            &b.name,
            &descriptor,
        ) {
            continue;
        }
        for bridge in env.collection_members.inherited_bridges.before_ordinary(
            c.fq_name_id(),
            &b.name,
            &descriptor,
        ) {
            emit_inherited_collection_bridge(ir, c, cw, env, bridge);
        }
        emit_planned_bridge(&class, cw, bridge_index, b);
    }
    // kotlinc's bridge lowering reaches the abstract fake overrides after the class's own members,
    // before the stubs it appends.
    abstract_builtin_overrides::emit(ir, c, cw, env);
    stub_bridges.emit_rest(c, cw);
    let inherited = &env.collection_members.inherited_bridges;
    for bridge in inherited.for_class(c.fq_name_id()) {
        emit_inherited_collection_bridge(ir, c, cw, env, bridge);
    }
}

/// The class whose bridges are being emitted, with the run's bridge facts.
#[derive(Clone, Copy)]
struct ClassBridges<'a> {
    ir: &'a IrFile,
    class: &'a krusty::ir::IrClass,
    adaptations: &'a crate::bridge_adaptations::BridgeAdaptations,
    argument_arrays: &'a crate::function_argument_arrays::FunctionArgumentArrays,
    override_results: &'a crate::override_results::OverrideResults,
    run: &'a EmitRun,
    signature_symbols: &'a dyn krusty::backend::BackendClassifierSource,
}

impl<'a> ClassBridges<'a> {
    fn new(ir: &'a IrFile, class: &'a krusty::ir::IrClass, env: &EmitEnv<'a>) -> Self {
        Self {
            ir,
            class,
            adaptations: env.bridge_adaptations,
            argument_arrays: env.function_argument_arrays,
            override_results: env.override_results,
            run: env.run,
            signature_symbols: env.signature_symbols,
        }
    }
}

/// How one planned bridge is realized.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BridgeRealization {
    /// As planned.
    Planned,
    /// The erased-descriptor copy of a type-safe special bridge whose own result is narrower
    /// (`Object get(Object)` beside `Integer get(Object)`): the same body, final and synthetic,
    /// with no generic signature.
    ErasedCopy,
    /// The special bridge beside an [`Self::ErasedCopy`] whose value-class result that copy boxes:
    /// it returns the target's own physical result (`String get(Object)` over `get-gaYaXmE`)
    /// with no result adaptation.
    TargetResult,
}

fn special_parameters(bridge: &krusty::ir::Bridge) -> Vec<Ty> {
    let Some(barrier) = &bridge.barrier_plan else {
        return bridge.erased_params.clone();
    };
    bridge
        .concrete_params
        .iter()
        .enumerate()
        .map(|(index, &concrete)| {
            let checked = barrier
                .parameters
                .iter()
                .any(|checked| checked.parameter == index);
            if checked {
                bridge.erased_params[index]
            } else {
                concrete
            }
        })
        .collect()
}

/// Emit one planned bridge in kotlinc's form. A special bridge whose implementation result
/// erases to a narrower JVM reference than the overridden declaration's is two methods: the special
/// bridge at the implementation's result (`final HashSet<String> keySet()`, `final Integer
/// get(Object)`) and a bridge at the erased descriptor. For a type-safe function the erased one
/// is a final synthetic copy of the special body and comes first; for a renamed property getter
/// it is an ordinary bridge to the special one, after it.
fn emit_planned_bridge(
    class: &ClassBridges<'_>,
    cw: &mut ClassWriter,
    bridge_index: usize,
    b: &krusty::ir::Bridge,
) {
    let adapted = class
        .adaptations
        .get(
            class.class.fq_name_id(),
            u32::try_from(bridge_index).expect("bridge ordinals fit u32"),
        )
        .is_some();
    // kotlinc substitutes a type-safe special bridge's result with its target's, so a value-class
    // adapted bridge whose target returns a narrower reference than the erased result is two
    // methods as well: the erased copy, which adapts the result, then the special bridge at the
    // target's physical result (`Object get(Object)`, then `String get(Object)` over
    // `get-gaYaXmE`).
    if adapted
        && b.special
        && !class.class.is_interface
        && b.kind == krusty::ir::BridgeKind::Function
        && b.barrier_plan.is_some()
    {
        let target = bridge_target_result(class.ir, class.class, class.override_results, b);
        let erased = jvm_declared_ty(&b.erased_ret);
        let answers_argument = b.barrier_plan.as_ref().is_some_and(|barrier| {
            matches!(
                barrier.outcome,
                crate::collection_barriers::BarrierOutcome::Argument(_)
            )
        });
        if (target.is_reference() || answers_argument) && erased.is_reference() && target != erased
        {
            for realization in [
                BridgeRealization::ErasedCopy,
                BridgeRealization::TargetResult,
            ] {
                emit_bridge(class, cw, bridge_index, b, None, realization);
            }
            return;
        }
    }
    if b.special
        && !class.class.is_interface
        && b.kind == krusty::ir::BridgeKind::Function
        && b.barrier_plan.is_none()
        && b.target_ret.is_none()
    {
        if adapted {
            let target = bridge_target_result(class.ir, class.class, class.override_results, b);
            if target != jvm_declared_ty(&b.erased_ret) {
                emit_bridge(
                    class,
                    cw,
                    bridge_index,
                    b,
                    None,
                    BridgeRealization::TargetResult,
                );
                let erased_bridge = krusty::ir::Bridge {
                    special: false,
                    target_function: b
                        .target_function
                        .filter(|_| static_bridge_target(class.ir, class.class, b).is_none()),
                    target_name: Some(b.name.clone()),
                    target_ret: None,
                    concrete_ret: target,
                    ..b.clone()
                };
                emit_bridge(
                    class,
                    cw,
                    bridge_index,
                    &erased_bridge,
                    None,
                    BridgeRealization::Planned,
                );
                return;
            }
        } else if b.concrete_ret != krusty::types::Ty::Nothing {
            let special_ret = b
                .target_function
                .filter(|&function| class.override_results.boxes(function))
                .map(|function| class.ir.functions[function as usize].ret)
                .unwrap_or(b.concrete_ret);
            if jvm_declared_ty(&special_ret) != jvm_declared_ty(&b.erased_ret) {
                let special = krusty::ir::Bridge {
                    erased_ret: special_ret,
                    ..b.clone()
                };
                emit_bridge(
                    class,
                    cw,
                    bridge_index,
                    &special,
                    None,
                    BridgeRealization::Planned,
                );
                let erased = krusty::ir::Bridge {
                    special: false,
                    target_function: b
                        .target_function
                        .filter(|_| static_bridge_target(class.ir, class.class, b).is_none()),
                    target_name: Some(b.name.clone()),
                    target_ret: None,
                    concrete_ret: special_ret,
                    ..b.clone()
                };
                emit_bridge(
                    class,
                    cw,
                    bridge_index,
                    &erased,
                    None,
                    BridgeRealization::Planned,
                );
                return;
            }
        }
    }
    // A type-safe bridge publishes a special signature. An interface's cannot be final, so it is
    // not marked special, but kotlinc writes its erased and narrower methods all the same.
    let publishes_special = b.special || (class.class.is_interface && b.barrier_plan.is_some());
    let narrower_result = publishes_special
        && !adapted
        && jvm_declared_ty(&b.concrete_ret).is_reference()
        && jvm_declared_ty(&b.erased_ret).is_reference()
        && jvm_declared_ty(&b.concrete_ret) != jvm_declared_ty(&b.erased_ret)
        && b.target_ret.is_none();
    // The special bridge tests only the checked parameters, so it takes every other one at the
    // implementation's own type (`Integer getOrDefault(Object, int)`).
    let special = krusty::ir::Bridge {
        erased_params: special_parameters(b),
        erased_ret: b.concrete_ret,
        ..b.clone()
    };
    if narrower_result && b.kind == krusty::ir::BridgeKind::Function && b.barrier_plan.is_some() {
        emit_bridge(
            class,
            cw,
            bridge_index,
            b,
            None,
            BridgeRealization::ErasedCopy,
        );
        emit_bridge(
            class,
            cw,
            bridge_index,
            &special,
            None,
            BridgeRealization::Planned,
        );
    } else if narrower_result && b.special && b.kind == krusty::ir::BridgeKind::PropertyGetter {
        emit_bridge(
            class,
            cw,
            bridge_index,
            &special,
            None,
            BridgeRealization::Planned,
        );
        let erased = krusty::ir::Bridge {
            special: false,
            target_name: Some(b.name.clone()),
            target_ret: Some(b.concrete_ret),
            concrete_ret: b.erased_ret,
            ..b.clone()
        };
        emit_bridge(
            class,
            cw,
            bridge_index,
            &erased,
            None,
            BridgeRealization::Planned,
        );
    } else {
        emit_bridge(class, cw, bridge_index, b, None, BridgeRealization::Planned);
    }
}

/// The local slot of each parameter of an instance method.
fn parameter_slots(parameters: &[Ty]) -> Vec<(u16, Ty)> {
    let mut slot = 1u16;
    parameters
        .iter()
        .map(|&parameter| {
            let at = slot;
            slot += slot_words(parameter);
            (at, parameter)
        })
        .collect()
}

/// The class's own static value-class member a bridge calls, when it calls one.
fn static_bridge_target<'a>(
    ir: &'a IrFile,
    c: &krusty::ir::IrClass,
    b: &krusty::ir::Bridge,
) -> Option<(u32, &'a krusty::ir::IrFunction)> {
    b.target_function.and_then(|function| {
        let target = ir.functions.get(function as usize)?;
        (target.is_static && target.dispatch_receiver == Some(c.fq_name))
            .then_some((function, target))
    })
}

/// The JVM result of the member a bridge calls. The target is a declaration, so its result is
/// spelled as declared (`Nothing?` is `Void`).
fn bridge_target_result(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    override_results: &crate::override_results::OverrideResults,
    b: &krusty::ir::Bridge,
) -> Ty {
    static_bridge_target(ir, c, b).map_or_else(
        || jvm_declared_ty(&b.target_ret.unwrap_or(b.concrete_ret)),
        |(function, _)| jvm_declared_ty(&override_results.physical_result(ir, function)),
    )
}

/// Emit one bridge: see [`emit_bridges`].
fn emit_bridge(
    class: &ClassBridges<'_>,
    cw: &mut ClassWriter,
    bridge_index: usize,
    b: &krusty::ir::Bridge,
    entry: Option<&EntryHeader>,
    realization: BridgeRealization,
) {
    let ClassBridges {
        ir,
        class: c,
        adaptations,
        argument_arrays,
        override_results,
        run,
        signature_symbols,
    } = *class;
    let packs_arguments = argument_arrays.packs(c.fq_name_id(), b);
    let adapter = adaptations.get(
        c.fq_name_id(),
        u32::try_from(bridge_index).expect("bridge ordinals fit u32"),
    );
    let result_adapter = adapter
        .and_then(|adapter| adapter.result)
        .filter(|_| realization != BridgeRealization::TargetResult);
    let return_unboxing = match result_adapter {
        Some(crate::bridge_adaptations::BridgeResultAdapter::Unbox(plan)) => Some(plan),
        _ => None,
    };
    let static_target = static_bridge_target(ir, c, b);
    let target_parameters = static_target.map(|(function, _)| jvm_function_params(ir, function));
    let cp = target_parameters
        .as_deref()
        .and_then(|parameters| parameters.get(1..))
        .map_or_else(|| jvm_tys(&b.concrete_params), <[Ty]>::to_vec);
    let tr = bridge_target_result(ir, c, override_results, b);
    // The special bridge of an adapted member takes its unchecked parameters as the target does,
    // in its descriptor and in its debug tables alike.
    let takes_target_parameters =
        realization == BridgeRealization::TargetResult && b.barrier_plan.is_some();
    let target_typed;
    let b = if takes_target_parameters {
        target_typed = krusty::ir::Bridge {
            erased_params: special_parameters(&krusty::ir::Bridge {
                concrete_params: cp.clone(),
                ..b.clone()
            }),
            ..b.clone()
        };
        &target_typed
    } else {
        b
    };
    let ep = jvm_tys(&b.erased_params);
    let (er, cr) = if realization == BridgeRealization::TargetResult {
        (tr, tr)
    } else {
        (
            jvm_declared_ty(&b.erased_ret),
            jvm_declared_ty(&b.concrete_ret),
        )
    };
    let erased_desc = method_descriptor(&ep, er);
    // A special bridge carries its result's generic signature (unless its JVM return is scalar,
    // such as `final int size()` or `final int remove(int)`).
    let signature = (realization != BridgeRealization::ErasedCopy
        && (b.special || (class.class.is_interface && b.barrier_plan.is_some()))
        && !er.is_jvm_scalar())
    .then(|| {
        let formatter = JvmSignatureFormatter::with_symbols(ir, signature_symbols, run);
        if b.concrete_ret.mentions_ty_param()
            || b.erased_params.iter().any(|ty| ty.mentions_ty_param())
        {
            formatter.method_positions(&b.erased_params, &b.concrete_ret)
        } else {
            super::method_signatures::method_parameterized_sig(
                &formatter,
                &b.erased_params,
                &b.concrete_ret,
                None,
            )
        }
    })
    .flatten()
    .filter(|signature| signature != &erased_desc);
    // A bridge whose (name, descriptor) already names a REAL method on this class would be a
    // duplicate (`ClassFormatError`) — e.g. an interface getter `getX()T` overridden with the SAME
    // type differs from the impl only by a spurious nullability/representation detail. Skip it; the
    // real method already satisfies the interface. (Real methods are emitted before `emit_bridges`.)
    if cw.has_method(&b.name, &erased_desc) {
        return;
    }
    if let Some(signature) = signature.as_deref() {
        // The method header precedes its body in ASM's visit order. Reserve the generic signature
        // before an `instanceof`/delegate body can claim those constant-pool slots.
        cw.reserve_method_pool(&b.name, &erased_desc, Some(signature), &[]);
    }
    let pw: u16 = ep.iter().map(|t| slot_words(*t)).sum();
    let mut code = CodeBuilder::new(1 + pw);
    // kotlinc copies the annotations of the declaration a bridge forwards to onto the bridge. The
    // bridge of a function a compiler plugin gave parameters (Compose's `$composer` and `$changed`)
    // keeps only the runtime-visible ones: the binary-retained annotations, the plugin's own
    // among them, stay on the function.
    let target_annotations = entry.is_none().then(|| {
        b.target_function
            .or(b.forwarded_member)
            .and_then(|function| {
                let annotations = ir.function_annotations.get(&function)?;
                Some(if ir.plugin_extended_signatures.contains(&function) {
                    std::borrow::Cow::Owned(krusty::ir::DeclarationAnnotations::new(
                        annotations
                            .iter()
                            .filter(|annotation| {
                                annotation.retention == krusty::types::AnnotationRetention::Runtime
                            })
                            .cloned()
                            .collect(),
                    ))
                } else {
                    std::borrow::Cow::Borrowed(annotations)
                })
            })
    });
    let target_annotations = target_annotations.flatten();
    if let Some(annotations) = target_annotations.as_deref() {
        cw.reserve_method_pool_with_annotations(
            &b.name,
            &erased_desc,
            signature.as_deref(),
            &[],
            annotations,
            &[],
        );
    }
    // An ordinary function bridge keeps the target's parameter annotations when it forwards
    // those parameters in order. The bridge's erased types do not add nullability annotations.
    let parameter_annotations = if entry.is_none()
        && !b.special
        && b.kind == krusty::ir::BridgeKind::Function
        && !packs_arguments
        && static_target.is_none()
    {
        b.target_function
            .and_then(|function| {
                let annotations = ir.declared_parameters(function).annotations.as_slice();
                let continuation = ir.suspend_funs.contains(&function)
                    && ep.last().is_some_and(|ty| {
                        ty.kotlin_class_internal() == Some(krusty::types::wk::continuation())
                    });
                // The continuation has no source annotation. The class writer pads the
                // attribute to the JVM descriptor's parameter count.
                (annotations.len() == ep.len()
                    || (continuation && annotations.len() + 1 == ep.len()))
                .then_some(annotations)
            })
            .unwrap_or_default()
    } else {
        &[]
    };
    cw.reserve_method_parameter_annotation_pool(None, parameter_annotations, &[], false);
    if let Some(header) = entry {
        cw.reserve_method_pool_with_annotations(
            &b.name,
            &erased_desc,
            header.signature.as_deref(),
            &header.annotation_types(),
            // The entry is the member seen through the box, so it carries the member's own
            // declaration annotations (an inherited `@IgnorableReturnValue` among them).
            b.target_function
                .and_then(|function| ir.function_annotations.get(&function))
                .unwrap_or(&krusty::ir::DeclarationAnnotations::default()),
            &header.reflected,
        );
    }
    if b.kind == krusty::ir::BridgeKind::ValueClassInterfaceEntry {
        emit_interface_entry_checks(ir, b, &ep, cw, &mut code);
    }
    let body_pc = u16::try_from(code.bytes.len()).expect("parameter checks fit a method");
    if let Some(barrier) = &b.barrier_plan {
        let arguments = parameter_slots(&ep);
        let answer = BarrierAnswer {
            outcome: barrier.outcome,
            arguments: &arguments,
            result: er,
        };
        for checked in &barrier.parameters {
            let parameter = checked.parameter;
            let slot = arguments[parameter].0;
            // A primitive parameter's JVM type is the scalar. `instanceof` names its boxed wrapper
            // (`Int` → `java/lang/Integer`); the unbox below still goes through `Number`. A
            // value-class parameter arrives as that class's box. The unbox adapter names the box;
            // the carrier's wrapper (`Integer`) is a different class and would reject a real key.
            let class = adapter
                .and_then(|plan| plan.parameter(parameter))
                .map(|value_class| value_class.owner.render())
                .unwrap_or_else(|| {
                    barrier_instanceof_name(b.concrete_params[parameter], cp[parameter])
                });
            emit_barrier_check(ir, cw, &mut code, slot, checked.check, &class, &answer);
        }
        // The erased parameters' classes enter the pool here, as kotlinc's frames intern them.
        for ty in &ep {
            verif_for_jvm_free(cw, *ty);
        }
    }
    if packs_arguments {
        super::function_reference_invoke::check_argument_count(cw, &mut code, cp.len());
    }
    if let Some(parameters) = &target_parameters {
        assert!(
            c.is_value,
            "only a value-class member may become a static bridge target"
        );
        let receiver = *parameters
            .first()
            .expect("a static value-class member target must carry its receiver");
        let field = c
            .fields
            .first()
            .expect("a value-class bridge owner must have an underlying field");
        let field_ty = jvm_value_ty(&field.ty);
        assert_eq!(
            field_ty, receiver,
            "a static value-class member receiver must use its field carrier"
        );
        code.aload(0);
        let field_ref = cw.fieldref(&c.fq_name(), &field.name, &type_descriptor(field_ty));
        code.getfield(field_ref, slot_words(receiver) as i32);
    } else {
        code.aload(0);
    }
    let erased_arguments = if packs_arguments {
        vec![Ty::obj("java/lang/Object"); cp.len()]
    } else {
        ep.clone()
    };
    let mut slot = 1u16;
    for (k, (et, ct)) in erased_arguments.iter().zip(&cp).enumerate() {
        if packs_arguments {
            super::function_reference_invoke::load_erased_function_argument(cw, &mut code, true, k);
        } else {
            load(*et, slot, &mut code);
            slot += slot_words(*et);
        }
        // A boxed value-class param (a generic supertype method `f(Object,…)` delegating to a mangled
        // concrete override taking the underlying): checkcast the incoming `Object` to the boxed `X`,
        // then `unbox-impl` it to the underlying `ct` the target expects.
        // A carrier that holds null (`X?` over a non-null reference) takes a null past `unbox-impl`.
        // A parameter the special bridge already takes as the target does needs no unboxing.
        let adapted_parameter = adapter
            .and_then(|adapter| adapter.parameter(k))
            .filter(|_| {
                !takes_target_parameters
                    || b.barrier_plan.as_ref().is_some_and(|barrier| {
                        barrier
                            .parameters
                            .iter()
                            .any(|checked| checked.parameter == k)
                    })
            });
        if let Some(plan) = adapted_parameter {
            emit_value_class_unbox_adapter(cw, &mut code, plan.owner, *ct, plan.null_preserving);
        } else if et != ct {
            if et.is_reference() && ct.is_reference() {
                if !krusty::jvm::names::same_type_descriptor(*et, *ct)
                    && krusty::jvm::names::instanceof_internal_name(*ct) != "java/lang/Object"
                {
                    let ci = cw.class_ref(&krusty::jvm::names::instanceof_internal_name(*ct));
                    code.checkcast(ci);
                }
            } else if et.is_reference() && ct.is_jvm_scalar() {
                unbox_prim_from(cw, &mut code, *et, *ct);
            } else if et.is_jvm_scalar() && ct.is_reference() {
                // The erased slot is a PRIMITIVE but the concrete override takes the generic
                // reference (`B.foo(int)` bridged onto `foo(t: T)="…"` erased to `Object` or a
                // narrower bound such as `Number`): box the scalar and cast to that bound, as
                // kotlinc's bridge does.
                emit_boxed_scalar_bridge_adapter(cw, &mut code, *et, *ct);
            } else if et.is_jvm_scalar() && ct.is_jvm_scalar() {
                emit_num_conv(*et, *ct, &mut code);
            }
        }
    }
    let argw: i32 = cp.iter().map(|t| slot_words(*t) as i32).sum();
    // A value-class boxing bridge calls the mangled override (`target_name`) which returns the
    // erased underlying, then boxes the result back to `X` with `X.box-impl`.
    let target = b.target_name.as_deref().unwrap_or(&b.name);
    let owner = c.fq_name();
    let target_desc = target_parameters.as_deref().map_or_else(
        || method_descriptor(&cp, tr),
        |parameters| method_descriptor(parameters, tr),
    );
    let m = if c.is_interface {
        cw.interface_methodref(&owner, target, &target_desc)
    } else {
        cw.methodref(&owner, target, &target_desc)
    };
    if let Some(parameters) = &target_parameters {
        let static_argw = parameters
            .iter()
            .map(|parameter| slot_words(*parameter) as i32)
            .sum();
        code.invokestatic(m, static_argw, slot_words(tr) as i32);
    } else {
        if c.is_interface {
            code.invokeinterface(m, argw, slot_words(tr) as i32);
        } else {
            code.invokevirtual(m, argw, slot_words(tr) as i32);
        }
    }
    if b.target_ret.is_some()
        && tr != cr
        && !krusty::jvm::names::same_type_descriptor(tr, cr)
        && krusty::jvm::names::instanceof_internal_name(cr) != "java/lang/Object"
    {
        // A CPS target returns Object while this bridge must recover a reference value-class
        // carrier before `box-impl`. Scalar carriers arrive already boxed and never take this path.
        debug_assert!(tr.is_reference() && cr.is_reference());
        let carrier = cw.class_ref(&krusty::jvm::names::instanceof_internal_name(cr));
        code.checkcast(carrier);
    }
    // A supertype that spells a value class unboxed takes its carrier out of the result even when
    // the override returns `Nothing`: kotlinc casts the `Void` and unboxes it like any other.
    let unboxes_result = return_unboxing.is_some() && tr.is_reference();
    if let Some(crate::bridge_adaptations::BridgeResultAdapter::Box(plan)) = result_adapter {
        emit_value_class_box_adapter(cw, &mut code, plan.owner, cr, plan.null_preserving);
    } else if let Some(plan) = return_unboxing.filter(|_| unboxes_result) {
        // The supertype declares a VALUE CLASS in its UNBOXED form, so this bridge returns that
        // class's carrier and the carrier comes out of the class's own `unbox-impl` — whether
        // the carrier is a scalar (`()I`) or a REFERENCE (`()Ljava/lang/String;`). Keying on the
        // carrier alone gets both wrong: a reference carrier takes the plain `Object`-to-`String`
        // narrowing below and never unboxes at all, and a scalar one reaches a JVM wrapper the
        // boxed value class is not an instance of. Nor may the two JVM types deciding it: an
        // `Any`-carrier value class has `Object` on both sides of the boundary and still has to
        // be unboxed, so the PLAN decides, not a type comparison.
        let owner = plan.owner.render();
        let ci = cw.class_ref(&owner);
        code.checkcast(ci);
        let unbox = cw.methodref(&owner, "unbox-impl", &format!("(){}", type_descriptor(er)));
        if plan.null_preserving {
            // `unbox-impl` is an instance call, so a legal null would throw on the way to a
            // declaration that says this bridge returns null. kotlinc branches around it.
            let mut locals = vec![VerifType::ObjectName(c.fq_name())];
            locals.extend(ep.iter().map(|ty| verif_for_jvm_free(cw, *ty)));
            let null_case = code.new_label();
            let done = code.new_label();
            code.dup();
            // At the branch target the DUPLICATE is still on the stack — the boxed value class,
            // not the carrier it would have unboxed to.
            code.ifnull(null_case);
            code.invokevirtual(unbox, 0, slot_words(er) as i32);
            code.goto(done);
            code.bind(null_case);
            code.pop();
            code.aconst_null();
            code.bind(done);
        } else {
            code.invokevirtual(unbox, 0, slot_words(er) as i32);
        }
    } else if cr != er {
        let cr_is_ref = cr.is_reference();
        if er == Ty::Unit && cr_is_ref {
            code.pop();
        } else if er.is_reference() && cr.is_jvm_scalar() {
            emit_boxed_scalar_bridge_adapter(cw, &mut code, cr, er);
        } else if er.is_jvm_scalar() && cr.is_jvm_scalar() {
            emit_num_conv(cr, er, &mut code);
        } else if cr == Ty::Unit && er.is_reference() {
            // A `Unit`-returning override bridged to a reference-returning supertype method
            // (`B.foo(): Unit` over `A.foo(): Any`): the JVM call is void, so materialize the
            // `kotlin/Unit` singleton the erased bridge must return.
            let f = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
            code.getstatic(f, 1);
        } else if er.is_jvm_scalar() && cr_is_ref {
            // The delegated override hands back the ERASED generic REFERENCE while the
            // supertype this bridge serves declares the PRIMITIVE — `interface C { val size: Int }`
            // over `open class A<T> { var size: T }`, where the concrete `getSize()` is
            // `()Ljava/lang/Object;` and this bridge's descriptor is `()I`. Nothing unboxed it:
            // the bridge pushed the reference and emitted `ireturn`, an artifact the verifier
            // rejects at the return with no diagnostic from the compiler. This is the inverse of
            // the `er.is_reference() && cr.is_jvm_scalar()` box above, and it was simply absent.
            // A native unsigned value class must have taken the typed plan above: its boxed
            // wrapper is not a signed primitive wrapper or `Number`, and guessing here would
            // emit a method with the wrong ABI. Refuse the file if the realization was lost.
            if b.erased_ret.non_null().is_unsigned() {
                run.set_emit_error(format!(
                    "missing JVM bridge return adaptation for {}.{}",
                    c.fq_name(),
                    b.name
                ));
                return;
            }
            unbox_prim_from(cw, &mut code, cr, er);
        } else if er.is_reference() && cr_is_ref {
            // kotlinc's bridge materializes the delegated result at its own return type, and
            // `StackValue.coerce` casts between two different reference types unless the target is
            // `Object`: it does not consult the class hierarchy. So a `String` override bridged to
            // a `CharSequence` declaration is cast, as is the erased `Object` of a generic getter
            // bridged to a narrower declaration and `Nothing`/`Nothing?`'s `Void` bridged to a
            // narrower class/interface/array. A bridge returning `Object` or an array
            // (`Array<String>` over `Array<out Any>`) takes the result as it is.
            emit_reference_bridge_cast(cw, &mut code, cr, er);
        }
    }
    let offsets = BridgeCodeOffsets {
        body: body_pc,
        ret: u16::try_from(code.bytes.len()).expect("a bridge fits a method"),
    };
    emit_return(er, &mut code);
    let debug_tables = bridge_debug_tables(ir, c, b, packs_arguments);
    if let Some(tables) = &debug_tables {
        // The local table is visited after the body and before the frames' classes.
        cw.reserve_local_table_names(&tables.locals);
    }
    finish_bridge(
        class.run,
        cw,
        &erased_desc,
        &mut code,
        1 + pw,
        BridgeMethodHeader {
            bridge: b,
            packs_arguments,
            erased_copy: realization == BridgeRealization::ErasedCopy,
            entry,
            signature: signature.as_deref(),
            owner_is_interface: c.is_interface,
        },
    );
    let declared = target_annotations.as_deref().or_else(|| {
        entry.and_then(|_| {
            b.target_function
                .and_then(|function| ir.function_annotations.get(&function))
        })
    });
    if let Some(annotations) = declared {
        super::function_annotations::emit_declared(cw, annotations, &b.name, &erased_desc);
    }
    if !parameter_annotations.is_empty() {
        cw.set_method_param_annotations(&b.name, &erased_desc, parameter_annotations);
    }
    if b.kind == krusty::ir::BridgeKind::ValueClassInterfaceEntry {
        attach_interface_entry_debug_tables(ir, c, cw, b, &erased_desc, offsets);
    } else if let Some(tables) = debug_tables {
        cw.set_method_debug(&b.name, &erased_desc, tables.line, &tables.locals);
    }
}

/// What a bridge's `LineNumberTable` and `LocalVariableTable` hold.
struct BridgeDebugTables {
    line: Option<(u16, u32)>,
    locals: Vec<(String, String, u16)>,
}

/// kotlinc gives every bridge a `LineNumberTable` rooted at the CLASS declaration and a
/// `LocalVariableTable` naming its receiver and parameters.
///
/// The bridge carries the signature of the supertype declaration it overrides, so the NAMES come
/// from that declaration, while the descriptors are the ERASED ones the bridge actually receives
/// (`item Ljava/lang/Object;`, not `String`). A parameter the declaration does not name keeps the
/// JVM's positional spelling. A property-setter
/// bridge has no source function identity; its generated parameter uses kotlinc's accessor spelling.
/// Attached as each bridge is written, not in a pass afterwards: the local-variable table's
/// strings are interned when they are recorded, and kotlinc interns them with the method they
/// belong to. Deferring the whole set moved `Ljava/lang/Object;` past the next bridge's descriptor.
/// `None` for an interface entry, whose tables cover its own shape, and for a bridge without any.
fn bridge_debug_tables(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    bridge: &krusty::ir::Bridge,
    packs_arguments: bool,
) -> Option<BridgeDebugTables> {
    if bridge.kind == krusty::ir::BridgeKind::ValueClassInterfaceEntry {
        return None;
    }
    if packs_arguments {
        // kotlinc maps no line of the array bridge and names its one parameter `args`.
        let locals = vec![
            (String::from("this"), format!("L{};", c.fq_name()), 0u16),
            (
                String::from("args"),
                String::from("[Ljava/lang/Object;"),
                1u16,
            ),
        ];
        return Some(BridgeDebugTables { line: None, locals });
    }
    // A class with no declaration behind it has no line, but its bridges still have locals.
    if c.decl_line == 0 && ir.declarationless_class(c.fq_name_id()).is_none() {
        return None;
    }
    // Where the DECLARATION starts, annotations included — the same line the primary constructor's
    // `super()` maps to. The two coincide unless an annotation sits on its own line above the
    // header, which is exactly the shape a `@Serializable` class has.
    let line = match (c.decl_start_line, c.decl_line) {
        (_, 0) => None,
        (0, line) | (line, _) => Some(line),
    };
    assert_eq!(
        bridge.parameters.len(),
        bridge.erased_params.len(),
        "bridge debug parameters exactly match physical arity"
    );
    let mut locals = vec![(String::from("this"), format!("L{};", c.fq_name()), 0u16)];
    let mut slot = 1u16;
    // Named and labelled after the overridden declaration the bridge's signature comes from.
    let (identities, semantic_types): (Vec<_>, Vec<_>) = bridge
        .parameters
        .iter()
        .map(|parameter| (parameter.identity.clone(), parameter.semantic))
        .unzip();
    let parameter_names =
        crate::parameter_names::bridge_local_variables(&identities, &semantic_types, &bridge.name);
    for (parameter, spelling) in jvm_tys(&bridge.erased_params).iter().zip(parameter_names) {
        let descriptor = local_variable_desc(*parameter);
        if let Some(spelling) = spelling {
            locals.push((spelling, descriptor, slot));
        }
        slot += slot_words(*parameter);
    }
    Some(BridgeDebugTables {
        line: line.map(|line| (0, line)),
        locals,
    })
}

/// What an interface entry declares beyond its descriptor: its member's generic `Signature`,
/// nullability annotations and, under `-java-parameters`, `MethodParameters`, less the carrier the
/// member receives first.
struct EntryHeader {
    /// `ACC_PUBLIC`, with the member's `ACC_VARARGS`: the entry keeps its trailing vararg.
    access: u16,
    signature: Option<String>,
    result: Option<&'static str>,
    parameters: Vec<Option<&'static str>>,
    reflected: Vec<crate::method_parameters::MethodParameter>,
}

impl EntryHeader {
    fn of(
        ir: &IrFile,
        formatter: &JvmSignatureFormatter<'_>,
        member: u32,
        entry: &krusty::ir::Bridge,
        descriptor: &str,
        env: &EmitEnv<'_>,
    ) -> Self {
        // The entry stands for the lowered member less its leading carrier: its signature is the
        // member's declared whole-frame shape (a vararg at its position in that frame, a boxed
        // override result as its wrapper) without the carrier's element. The entry is the
        // override the member backs, so a collection declaration's signature policy shapes it.
        let signature = super::override_result_emission::value_class_entry_collection_signature(
            formatter,
            ir,
            env.override_results,
            member,
            descriptor,
        )
        .unwrap_or_else(|| {
            super::override_result_emission::declared_method_signature_parts(
                formatter,
                ir,
                env.override_results,
                member,
            )
            .map(|mut parts| {
                assert_eq!(
                    parts.parameters.len(),
                    entry.erased_params.len() + 1,
                    "a lowered value-class member signs its carrier ahead of the entry's parameters"
                );
                parts.parameters.remove(0);
                parts.render()
            })
            .filter(|signature| signature != descriptor)
        });
        let nullability = super::override_result_emission::declared_nullability(ir, env, member);
        let reflected = if env.java_parameters {
            crate::method_parameters::value_class_interface_entry(
                ir,
                member,
                &jvm_function_params(ir, member),
                &entry.name,
                entry.erased_params.len(),
            )
        } else {
            Vec::new()
        };
        Self {
            access: krusty::jvm::classfile::ACC_PUBLIC
                | super::method_access::varargs_access(ir, member),
            signature,
            result: nullability.result,
            parameters: nullability.parameters.get(1..).unwrap_or_default().to_vec(),
            reflected,
        }
    }

    /// The annotation types in kotlinc's header order: the result's, then each parameter's.
    fn annotation_types(&self) -> Vec<&'static str> {
        self.result
            .into_iter()
            .chain(self.parameters.iter().copied().flatten())
            .collect()
    }
}

/// Emit the interface entries standing for the value-class `member` on its box, right after the
/// member: kotlinc keeps each entry beside the static replacement it calls.
pub(super) fn emit_value_class_interface_entries(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    member: u32,
    formatter: &JvmSignatureFormatter<'_>,
    env: &EmitEnv<'_>,
) {
    for (bridge_index, b) in c.bridges.iter().enumerate() {
        if b.kind != krusty::ir::BridgeKind::ValueClassInterfaceEntry
            || b.target_function != Some(member)
        {
            continue;
        }
        let descriptor =
            method_descriptor(&jvm_tys(&b.erased_params), jvm_declared_ty(&b.erased_ret));
        let header = EntryHeader::of(ir, formatter, member, b, &descriptor, env);
        let class = ClassBridges::new(ir, c, env);
        emit_bridge(
            &class,
            cw,
            bridge_index,
            b,
            Some(&header),
            BridgeRealization::Planned,
        );
        cw.set_method_nullability(&b.name, &descriptor, header.result, &header.parameters);
    }
}

fn emit_inherited_collection_bridge(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    env: &EmitEnv<'_>,
    bridge: &crate::inherited_collection_bridges::InheritedCollectionBridge,
) {
    let params = jvm_tys(&bridge.parameters);
    let ret = jvm_declared_ty(&bridge.result);
    let descriptor = method_descriptor(&params, ret);
    if cw.has_method(&bridge.name, &descriptor) {
        return;
    }
    let signature = match &bridge.body {
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Abstract {
            signature,
        }
        | crate::inherited_collection_bridges::InheritedCollectionBridgeBody::SuperDelegate {
            signature,
            ..
        }
        | crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Checked {
            signature,
            ..
        } => signature.as_ref(),
    }
    .and_then(|signature| {
        JvmSignatureFormatter::new(ir, env)
            .method_positions(&signature.parameters, &signature.result)
    })
    .filter(|signature| *signature != descriptor);
    let signature = signature.as_deref();
    if let crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Abstract { .. } =
        &bridge.body
    {
        cw.add_abstract_method_sig(0x0401, &bridge.name, &descriptor, signature);
        return;
    }
    // ASM visits the method header before its body. Reserve it here so body references do not
    // precede the name, descriptor, and generic Signature in the constant pool.
    cw.reserve_method_pool(&bridge.name, &descriptor, signature, &[]);
    let words: u16 = params.iter().map(|ty| slot_words(*ty)).sum();
    let mut code = CodeBuilder::new(1 + words);
    match &bridge.body {
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Abstract { .. } => {
            unreachable!("an abstract member is written without code above")
        }
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::SuperDelegate {
            owner,
            name,
            descriptor: super_descriptor,
            delegate_result,
            boxed_parameters,
            boxed_result,
            signature: _,
        } => {
            // A Kotlin superclass's generic member takes a reference where the class's fake
            // override takes a scalar (`containsValue(int)` calling `containsValue(Object)`).
            let (super_params, _) = krusty::jvm::jvm_libraries::parse_method_desc(super_descriptor)
                .expect("an inherited superclass member has a valid descriptor");
            code.aload(0);
            let mut slot = 1u16;
            for (index, (ty, super_param)) in params.iter().zip(&super_params).enumerate() {
                load(*ty, slot, &mut code);
                if let Some(Some(value_class)) = boxed_parameters.get(index) {
                    // The carrier slot becomes the value class's box the superclass's erased slot holds.
                    let owner = krusty::jvm::names::owned_classfile_internal_name(*value_class);
                    let box_descriptor =
                        method_descriptor(&[*ty], krusty::types::Ty::obj_name(*value_class));
                    let method = cw.methodref(&owner, "box-impl", &box_descriptor);
                    code.invokestatic(method, i32::from(slot_words(*ty)), 1);
                } else if ty.is_jvm_scalar() && super_param.is_reference() {
                    emit_boxed_scalar_bridge_adapter(cw, &mut code, *ty, *super_param);
                }
                slot += slot_words(*ty);
            }
            let arg_words: i32 = super_params
                .iter()
                .map(|ty| i32::from(slot_words(*ty)))
                .sum();
            let owner = owner.render();
            let method = cw.methodref(&owner, name, super_descriptor);
            let delegate_result = jvm_declared_ty(delegate_result);
            code.invokespecial(method, arg_words, i32::from(slot_words(delegate_result)));
            if let Some(value_class) = boxed_result {
                // The superclass's erased result is the box; the specialization returns its carrier.
                let owner = krusty::jvm::names::owned_classfile_internal_name(*value_class);
                code.checkcast(cw.class_ref(&owner));
                let unbox = cw.methodref(&owner, "unbox-impl", &method_descriptor(&[], ret));
                code.invokevirtual(unbox, 0, i32::from(slot_words(ret)));
            } else {
                adapt_inherited_result(cw, &mut code, delegate_result, ret);
            }
            emit_return(ret, &mut code);
        }
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Checked {
            access: _,
            checks,
            failure,
            delegate_name,
            delegate_descriptor,
            delegate_result,
            boxed_result,
            cast_arguments,
            signature: _,
        } => {
            for check in checks {
                let pass = code.new_label();
                let slot = parameter_slot(&params, usize::from(check.parameter));
                // A nullable `Any?` check accepts every reference. Kotlinc still retains its
                // degenerate branch, with the target immediately following the branch, so keep
                // that bytecode shape without introducing an `instanceof Object` pool entry.
                if check.nullable && check.class_name == "java/lang/Object" {
                    code.aload(slot);
                    code.ifnonnull(pass);
                    code.bind(pass);
                    continue;
                }
                code.aload(slot);
                if check.nullable && check.jumps_past_type_test {
                    // kotlinc's null shortcut: a null argument passes before the type test.
                    let tested = code.new_label();
                    code.dup();
                    code.ifnonnull(tested);
                    code.pop();
                    code.goto(pass);
                    code.bind(tested);
                    emit_instance_test(
                        cw,
                        &mut code,
                        ir.type_check_role(check.tested),
                        &check.class_name,
                    );
                } else if check.nullable {
                    // kotlinc's `null || is T` test: a null argument yields `true` where the type
                    // test would, and both reach the one branch on that value.
                    let tested = code.new_label();
                    let joined = code.new_label();
                    code.dup();
                    code.ifnonnull(tested);
                    code.pop();
                    code.push_int(1, cw);
                    code.goto(joined);
                    code.bind(tested);
                    emit_instance_test(
                        cw,
                        &mut code,
                        ir.type_check_role(check.tested),
                        &check.class_name,
                    );
                    code.bind(joined);
                } else {
                    emit_instance_test(
                        cw,
                        &mut code,
                        ir.type_check_role(check.tested),
                        &check.class_name,
                    );
                }
                code.ifne(pass);
                emit_inherited_failure(
                    &mut code,
                    cw,
                    failure.expect("a checked inherited collection bridge has a failure result"),
                    &params,
                    ret,
                );
                code.bind(pass);
            }
            // The checked entry passes an erased argument to a scalar specialization unboxed
            // (`containsValue(Object)` calling `containsValue(int)`).
            let (delegate_params, _) =
                krusty::jvm::jvm_libraries::parse_method_desc(delegate_descriptor)
                    .expect("an inherited collection bridge delegate has a valid descriptor");
            code.aload(0);
            let mut slot = 1u16;
            for (index, (ty, delegate_param)) in params.iter().zip(&delegate_params).enumerate() {
                load(*ty, slot, &mut code);
                if let Some(cast) = cast_arguments
                    .iter()
                    .find(|cast| usize::from(cast.parameter) == index)
                {
                    code.checkcast(cw.class_ref(&cast.class_name));
                    if cast.unbox {
                        let descriptor = method_descriptor(&[], *delegate_param);
                        let method = cw.methodref(&cast.class_name, "unbox-impl", &descriptor);
                        code.invokevirtual(method, 0, i32::from(slot_words(*delegate_param)));
                    }
                } else if ty.is_reference() && delegate_param.is_jvm_scalar() {
                    unbox_prim_from(cw, &mut code, *ty, *delegate_param);
                }
                slot += slot_words(*ty);
            }
            let arg_words: i32 = delegate_params
                .iter()
                .map(|ty| i32::from(slot_words(*ty)))
                .sum();
            let owner = class.fq_name();
            let method = cw.methodref(&owner, delegate_name, delegate_descriptor);
            let delegate_result = jvm_declared_ty(delegate_result);
            code.invokevirtual(method, arg_words, i32::from(slot_words(delegate_result)));
            match boxed_result {
                Some(value_class) if ret.is_reference() => {
                    let owner = krusty::jvm::names::owned_classfile_internal_name(*value_class);
                    let box_descriptor = method_descriptor(
                        &[delegate_result],
                        krusty::types::Ty::obj_name(*value_class),
                    );
                    let method = cw.methodref(&owner, "box-impl", &box_descriptor);
                    code.invokestatic(method, i32::from(slot_words(delegate_result)), 1);
                }
                _ => adapt_inherited_result(cw, &mut code, delegate_result, ret),
            }
            emit_return(ret, &mut code);
        }
    }
    let access = match &bridge.body {
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Abstract { .. } => {
            0x0401
        }
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::SuperDelegate {
            ..
        } => 0x0041,
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Checked {
            access: crate::inherited_collection_bridges::InheritedCollectionBridgeAccess::Final,
            ..
        } => 0x0051,
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Checked {
            access:
                crate::inherited_collection_bridges::InheritedCollectionBridgeAccess::FinalSynthetic,
            ..
        } => 0x1051,
        crate::inherited_collection_bridges::InheritedCollectionBridgeBody::Checked {
            access: crate::inherited_collection_bridges::InheritedCollectionBridgeAccess::Synthetic,
            ..
        } => 0x1041,
    };
    // The local table is visited after the body and before the frames' classes.
    if let Some(locals) = inherited_bridge_locals(class, &params, &bridge.parameter_names) {
        cw.reserve_local_table_names(&locals);
    }
    finish_inherited(
        env.run,
        cw,
        InheritedBridgeMethod {
            name: &bridge.name,
            descriptor: &descriptor,
            signature,
            access,
        },
        &mut code,
        1 + words,
    );
    attach_inherited_bridge_debug(
        ir,
        class,
        cw,
        &bridge.name,
        &descriptor,
        &params,
        &bridge.parameter_names,
    );
}

/// Emit a `checkcast` from one reference bridge value to a distinct, non-`Object` reference
/// target, matching `kotlinc`'s `StackValue.coerce` rule for bridge parameters and returns. An
/// array already is an `Object[]`, so only that conversion is left uncast; an array of another
/// class (`HolderSlot[]` over `AbstractSlot[]`) is cast.
pub(super) fn emit_reference_bridge_cast(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    source: Ty,
    target: Ty,
) {
    if target.is_reference()
        && source.is_reference()
        && !krusty::jvm::names::same_type_descriptor(source, target)
        && match krusty::jvm::names::instanceof_internal_name(target).as_str() {
            "java/lang/Object" => false,
            "[Ljava/lang/Object;" => !source.is_array(),
            _ => true,
        }
    {
        let class_name = krusty::jvm::names::instanceof_internal_name(target);
        let class_ref = cw.class_ref(&class_name);
        code.checkcast(class_ref);
    }
}

/// Box a scalar bridge operand or result and cast the wrapper to a narrower non-`Object` reference
/// target (such as `Integer` to `Number` or `Comparable`). Unsigned scalars (`UInt.box-impl`)
/// keep the `box-impl` result without an extra cast, matching `kotlinc`.
pub(super) fn emit_boxed_scalar_bridge_adapter(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    scalar: Ty,
    target: Ty,
) {
    box_prim_free(cw, code, scalar);
    if !scalar.is_unsigned() {
        let boxed = jvm_declared_ty(&Ty::nullable(scalar));
        emit_reference_bridge_cast(cw, code, boxed, target);
    }
}

pub(super) fn adapt_inherited_result(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    source: Ty,
    target: Ty,
) {
    if source == target {
        return;
    }
    match (source.is_jvm_scalar(), target.is_jvm_scalar()) {
        (true, true) => emit_num_conv(source, target, code),
        (true, false) => emit_boxed_scalar_bridge_adapter(cw, code, source, target),
        (false, true) => unbox_prim_from(cw, code, source, target),
        (false, false) => emit_reference_bridge_cast(cw, code, source, target),
    }
}

fn attach_inherited_bridge_debug(
    _ir: &IrFile,
    class: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    name: &str,
    descriptor: &str,
    parameters: &[Ty],
    parameter_names: &[String],
) {
    let Some(locals) = inherited_bridge_locals(class, parameters, parameter_names) else {
        return;
    };
    let line = if class.decl_start_line == 0 {
        class.decl_line
    } else {
        class.decl_start_line
    };
    cw.set_method_debug(name, descriptor, Some((0, line)), &locals);
}

/// The `LocalVariableTable` rows of an inherited collection bridge: its receiver and every
/// physical parameter. A class with no declaration behind it has none.
fn inherited_bridge_locals(
    class: &krusty::ir::IrClass,
    parameters: &[Ty],
    parameter_names: &[String],
) -> Option<Vec<(String, String, u16)>> {
    if class.decl_line == 0 {
        return None;
    }
    assert_eq!(
        parameters.len(),
        parameter_names.len(),
        "an inherited collection bridge names every physical parameter"
    );
    let mut locals = vec![(String::from("this"), format!("L{};", class.fq_name()), 0)];
    let mut slot = 1u16;
    for (parameter, parameter_name) in parameters.iter().zip(parameter_names) {
        locals.push((
            parameter_name.clone(),
            local_variable_desc(*parameter),
            slot,
        ));
        slot += slot_words(*parameter);
    }
    Some(locals)
}

struct InheritedBridgeMethod<'a> {
    name: &'a str,
    descriptor: &'a str,
    signature: Option<&'a str>,
    access: u16,
}

fn finish_inherited(
    run: &EmitRun,
    cw: &mut ClassWriter,
    method: InheritedBridgeMethod<'_>,
    code: &mut CodeBuilder,
    locals: u16,
) {
    let InheritedBridgeMethod {
        name,
        descriptor,
        signature,
        access,
    } = method;
    match access {
        0x0041 => run.finish_code_sig::<0x0041>(cw, name, descriptor, code, locals, signature),
        0x0051 => run.finish_code_sig::<0x0051>(cw, name, descriptor, code, locals, signature),
        0x1041 => run.finish_code_sig::<0x1041>(cw, name, descriptor, code, locals, signature),
        0x1051 => run.finish_code_sig::<0x1051>(cw, name, descriptor, code, locals, signature),
        _ => unreachable!("unknown inherited collection bridge access {access:#06x}"),
    };
}

fn parameter_slot(params: &[Ty], index: usize) -> u16 {
    1 + params[..index]
        .iter()
        .map(|ty| slot_words(*ty))
        .sum::<u16>()
}

fn emit_inherited_failure(
    code: &mut CodeBuilder,
    cw: &mut ClassWriter,
    failure: krusty::jvm::mapped_builtin_declarations::CollectionBridgeFailure,
    params: &[Ty],
    result: Ty,
) {
    match failure {
        krusty::jvm::mapped_builtin_declarations::CollectionBridgeFailure::False => {
            code.push_int(0, cw);
            code.ireturn();
        }
        krusty::jvm::mapped_builtin_declarations::CollectionBridgeFailure::Null => {
            code.aconst_null();
            code.areturn();
        }
        krusty::jvm::mapped_builtin_declarations::CollectionBridgeFailure::NotFound => {
            code.push_int(-1, cw);
            code.ireturn();
        }
        krusty::jvm::mapped_builtin_declarations::CollectionBridgeFailure::Argument(index) => {
            let index = usize::from(index);
            let ty = params[index];
            load(ty, parameter_slot(params, index), code);
            // A scalar default answers the boxed result (`getOrDefault(Object, int): Integer`).
            if ty.is_jvm_scalar() && result.is_reference() {
                emit_boxed_scalar_bridge_adapter(cw, code, ty, result);
                emit_return(result, code);
            } else {
                emit_return(ty, code);
            }
        }
    }
}
