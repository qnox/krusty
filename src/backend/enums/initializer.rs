//! The storage and functions one enum class is realized as.

use crate::ir::{
    Callee, ClassId, ExprId, FunId, IrAccessorLines, IrBinOp, IrCatch, IrCheckedSubstitution,
    IrConst, IrExpr, IrFile, IrFunction, IrIntrinsic, IrStatic, IrStaticAccessors,
};
use crate::types::{EqualityMode, Ty, TypeName, Visibility};

use super::{Contract, Realized};

/// How an enum's `entries` list is made.
#[derive(Clone, Copy, Debug)]
pub(super) enum EntriesList {
    /// The target's own list ([`IrExpr::EnumEntriesList`]), built by the initializer.
    Runtime,
    /// A call of the stdlib's `enumEntries(Array)`, made by the getter on its first read.
    Factory(super::EntriesFactory),
}

/// Build the slots, initializer, `values()`, `valueOf` and `entries` of the enum `class`.
pub(super) fn build(
    ir: &mut IrFile,
    class: ClassId,
    contract: Contract,
    entries_list: EntriesList,
) -> Realized {
    let declaration = &ir.classes[class as usize];
    let classifier = declaration.fq_name_id();
    let owner = declaration.fq_name();
    let names: Vec<String> = declaration
        .enum_entries
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    let enum_ty = Ty::obj_name(classifier);
    let slots: Vec<u32> = names
        .iter()
        .map(|name| static_slot(ir, format!("{owner}${name}"), Ty::nullable(enum_ty)))
        .collect();
    let flag = static_slot(ir, format!("{owner}$initialized"), Ty::Boolean);
    let entries_ty = entries_type(classifier);
    let list = static_slot(ir, format!("{owner}$entries"), Ty::nullable(entries_ty));
    let built_by_initializer = matches!(entries_list, EntriesList::Runtime);

    let (initializer, ready_flag) = initializer(
        ir,
        class,
        &slots,
        flag,
        built_by_initializer.then_some(list),
        contract,
    );
    let values = match contract {
        Contract::KotlinNative => values(ir, classifier, &owner, &names, &slots, initializer),
        Contract::KotlinWasm => current_values(ir, classifier, &owner, &slots, initializer),
    };
    let value_of = value_of(ir, classifier, &owner, &names, &slots, initializer);
    let entries = entries_getter(
        ir,
        classifier,
        &owner,
        EntriesStorage {
            slots: &slots,
            list,
            initializer,
        },
        entries_list,
    );
    Realized {
        slots,
        initializer,
        values,
        value_of,
        entries,
        ready_flag,
    }
}

/// Where an enum's `entries` getter reads the list and the constants it is made of.
struct EntriesStorage<'s> {
    slots: &'s [u32],
    list: u32,
    initializer: FunId,
}

/// The `entries` getter: run the initializer, then answer the list. Under
/// [`EntriesList::Factory`] the getter makes it on its first read, `enumEntries(arrayOf(...))` of
/// the constants as they stand, as kotlinc-js/wasm do, so a read from inside a constant's
/// construction already finds a list.
fn entries_getter(
    ir: &mut IrFile,
    classifier: TypeName,
    owner: &str,
    storage: EntriesStorage<'_>,
    entries_list: EntriesList,
) -> FunId {
    let name = format!("{owner}$entries");
    let entries_ty = entries_type(classifier);
    let mut stmts = vec![call(ir, storage.initializer, Vec::new(), Ty::Unit)];
    if let EntriesList::Factory(factory) = entries_list {
        let current = read_slot(ir, storage.list, Ty::nullable(entries_ty));
        let null = constant(ir, IrConst::Null, Ty::Null);
        let missing = ir.add_expr(IrExpr::Equality {
            op: IrBinOp::Eq,
            mode: EqualityMode::Structural,
            lhs: current,
            rhs: null,
        });
        ir.set_logical_type(missing, Ty::Boolean);
        let values = values_array(ir, classifier, storage.slots);
        let list = factory_call(ir, factory, classifier, values);
        let store = ir.add_expr(IrExpr::SetStatic {
            index: storage.list,
            value: list,
        });
        ir.set_logical_type(store, Ty::Unit);
        let when = ir.add_expr(IrExpr::When {
            branches: vec![(Some(missing), store)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        ir.set_logical_type(when, Ty::Unit);
        stmts.push(when);
    }
    let list = read_slot(ir, storage.list, entries_ty);
    let answer = ir.add_expr(IrExpr::Return(Some(list)));
    ir.set_logical_type(answer, Ty::Nothing);
    stmts.push(answer);
    let body = unit_block(ir, stmts);
    function(ir, name, Vec::new(), entries_ty, body)
}

/// `enumEntries<E>(values)`: the selected stdlib declaration, applied to the enum, or this unit's
/// own function lowering its body.
fn factory_call(
    ir: &mut IrFile,
    factory: super::EntriesFactory,
    classifier: TypeName,
    values: ExprId,
) -> ExprId {
    let enum_ty = Ty::obj_name(classifier);
    let entries_ty = entries_type(classifier);
    let callee = match factory {
        super::EntriesFactory::Selected(factory) => Callee::External {
            delegated_forwarder: None,
            target: factory.function,
            default_provider: None,
            params: vec![array_type(classifier)],
            ret: entries_ty,
            substitutions: vec![IrCheckedSubstitution {
                parameter: crate::fir::FirTypeParameterRef::External {
                    callable: factory.function,
                    ordinal: 0,
                },
                reified: false,
                value: enum_ty,
                reified_runtime: enum_ty,
                additional_bounds: Vec::new(),
            }],
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        },
        super::EntriesFactory::Own(function) => Callee::local(function),
    };
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(callee),
        dispatch_receiver: None,
        args: vec![values],
    });
    ir.set_logical_type(call, entries_ty);
    call
}

/// `kotlin.enums.EnumEntries<E>`.
pub(super) fn entries_type(classifier: TypeName) -> Ty {
    Ty::obj_args("kotlin/enums/EnumEntries", &[Ty::obj_name(classifier)])
}

/// A compiler-internal static of this file: no accessor, no initializer of its own.
fn static_slot(ir: &mut IrFile, name: String, ty: Ty) -> u32 {
    let index = u32::try_from(ir.statics.len()).expect("too many statics");
    ir.statics.push(IrStatic {
        name,
        ty,
        init: None,
        is_var: true,
        is_const: false,
        is_lateinit: false,
        owner: None,
        visibility: Visibility::Private,
        erased_declared_ty: None,
        accessors: IrStaticAccessors::ABSENT,
        line: 0,
        accessor_lines: IrAccessorLines::default(),
        source_order: u32::MAX,
        property_delegate: false,
        deferred: false,
        phase: crate::ir::IrStaticPhases::default(),
    });
    index
}

/// The enum's initializer: when the enum is not built yet, allocate and publish every constant,
/// then construct each in declaration order, then build `entries`, then the companion.
///
/// Under [`Contract::KotlinNative`] every constant is allocated and published before the first is
/// constructed. Under [`Contract::KotlinWasm`] each is published once constructed (a constant with
/// a body right after its super call). `entries` is the slot the initializer builds the list in,
/// when the getter does not build it on its first read instead.
fn initializer(
    ir: &mut IrFile,
    class: ClassId,
    slots: &[u32],
    flag: u32,
    entries: Option<u32>,
    contract: Contract,
) -> (FunId, Option<u32>) {
    let declaration = &ir.classes[class as usize];
    let classifier = declaration.fq_name_id();
    let name = format!("{}$initEntries", declaration.fq_name());
    let companion = declaration.companion_class;
    let constants = declaration.enum_entries.clone();
    let steps = match contract {
        Contract::KotlinNative => &declaration.activation.native.on_static_use,
        Contract::KotlinWasm => &declaration.activation.wasm.on_static_use,
    };
    use crate::ir::IrClassActivationStep::{OwnStatics, OwnStaticsAfterCompanion};
    let own_statics = OwnStatics(classifier);
    let after_companion = OwnStaticsAfterCompanion(classifier);
    let has_own_statics = steps.contains(&own_statics);
    let has_after_companion = steps.contains(&after_companion);
    let inherited: Box<[_]> = steps
        .iter()
        .copied()
        .filter(|&step| step != own_statics && step != after_companion)
        .collect();

    let mut build = vec![write(ir, flag, IrConst::Boolean(true))];
    if !inherited.is_empty() {
        build.push(ir.add_expr(IrExpr::RunClassActivation(inherited)));
    }
    let published_first = contract == Contract::KotlinNative;
    for (entry, &slot) in constants.iter().zip(slots).filter(|_| published_first) {
        let instance = entry.subclass.unwrap_or(classifier);
        let allocation = ir.add_expr(IrExpr::EnumAllocation {
            classifier,
            instance,
        });
        ir.set_logical_type(allocation, Ty::obj_name(instance));
        build.push(ir.add_expr(IrExpr::SetStatic {
            index: slot,
            value: allocation,
        }));
    }
    for (ordinal, entry) in constants.iter().enumerate() {
        // The entry's checked argument evaluation, in source order, before its constructor.
        build.extend(entry.argument_prelude.iter().copied());
        // A constant with a body is an instance of its synthesized subclass, whose bare primary
        // constructor carries the constant's arguments to the enum's. An ordinary constant calls
        // the constructor checked FIR selected for it.
        let construction = match entry.subclass {
            Some(subclass) => IrExpr::New {
                internal: subclass,
                args: Vec::new(),
                ctor_params: None,
                // The bare generated subclass constructor has no checked source declaration.
                declared_params: None,
                ctor_desc: None,
                external_target: None,
                defaults: Box::default(),
                default_prefix_count: 0,
            },
            None => {
                let mut defaults = entry.default_parameters.clone();
                defaults.sort_unstable();
                IrExpr::New {
                    internal: classifier,
                    args: entry.args.clone(),
                    ctor_params: (!entry.constructor.primary())
                        .then(|| entry.constructor_parameter_types.clone()),
                    declared_params: Some(
                        entry.constructor_parameter_types.clone().into_boxed_slice(),
                    ),
                    ctor_desc: None,
                    external_target: None,
                    defaults: defaults.into(),
                    default_prefix_count: 0,
                }
            }
        };
        let constructed = match &construction {
            IrExpr::New { internal, .. } => Ty::obj_name(*internal),
            _ => unreachable!("a constant is a construction"),
        };
        let construction = ir.add_expr(construction);
        ir.set_logical_type(construction, constructed);
        // The selected constructor travels with the construction, so the default-argument lowering
        // can reach its entry when the constant leaves arguments out.
        if entry.subclass.is_none() {
            ir.construction_targets
                .insert(construction, entry.constructor);
        }
        let constant = ir.add_expr(IrExpr::EnumConstant {
            classifier,
            name: entry.name.as_str().into(),
            ordinal: u32::try_from(ordinal).expect("too many enum constants"),
            construction,
            published: published_first.then_some(slots[ordinal]),
        });
        ir.set_logical_type(constant, Ty::obj_name(classifier));
        if published_first {
            build.push(constant);
        } else {
            build.push(ir.add_expr(IrExpr::SetStatic {
                index: slots[ordinal],
                value: constant,
            }));
            if let Some(subclass) = entry.subclass {
                publish_after_super_call(ir, subclass, slots[ordinal]);
            }
        }
    }
    if let Some(entries) = entries {
        let array = values_array(ir, classifier, slots);
        let list = ir.add_expr(IrExpr::EnumEntriesList {
            classifier,
            values: array,
        });
        build.push(ir.add_expr(IrExpr::SetStatic {
            index: entries,
            value: list,
        }));
    }
    if has_own_statics {
        build.push(ir.add_expr(IrExpr::RunClassActivation(Box::new([own_statics]))));
    }
    if let Some(companion) = companion {
        let instance = ir.add_expr(IrExpr::SingletonValue {
            classifier: companion,
        });
        build.push(instance);
    }
    if has_after_companion {
        build.push(ir.add_expr(IrExpr::RunClassActivation(Box::new([after_companion]))));
    }
    let build = unit_block(ir, build);

    // A constant that throws leaves the enum unbuilt, every constant withdrawn: the next access
    // builds it again and throws again, rather than handing out the constants that did get made.
    let caught = next_free_value(ir, build);
    let mut reset = vec![write(ir, flag, IrConst::Boolean(false))];
    for &slot in slots.iter().chain(entries.as_ref()) {
        reset.push(write(ir, slot, IrConst::Null));
    }
    let exception = ir.add_expr(IrExpr::GetValue(caught));
    ir.set_logical_type(exception, throwable());
    let rethrow = ir.add_expr(IrExpr::Throw { operand: exception });
    ir.set_logical_type(rethrow, Ty::Nothing);
    reset.push(rethrow);
    let reset = unit_block(ir, reset);
    let guarded = ir.add_expr(IrExpr::Try {
        body: build,
        catches: vec![IrCatch {
            var: caught,
            binding: None,
            ty: throwable(),
            body: reset,
            line: None,
        }],
        finally: None,
        result: Ty::Unit,
    });
    ir.set_logical_type(guarded, Ty::Unit);

    let when = when_unbuilt(ir, flag, guarded);
    let mut steps = Vec::new();
    // A class-static phase owns the sticky failure flag. An enum without those phases has
    // no class-static flag to inspect before its entry construction.
    let checks_failure = (has_own_statics || has_after_companion)
        && super::super::class_statics::remembers_initialization_failure(ir);
    if checks_failure {
        use crate::ir::IrClassActivationStep::CheckFailure;
        steps.push(
            ir.add_expr(IrExpr::RunClassActivation(Box::new([CheckFailure(
                classifier,
            )]))),
        );
    }
    steps.push(when);
    let body = unit_block(ir, steps);
    let initializer = function(ir, name, Vec::new(), Ty::Unit, body);
    // With nothing but the flag consulted, a set flag is a call that returns at once.
    (initializer, (!checks_failure).then_some(flag))
}

/// `when (flag == false) { run }`: `run` only while the enum at `flag` is not built.
fn when_unbuilt(ir: &mut IrFile, flag: u32, run: ExprId) -> ExprId {
    let ready = ir.add_expr(IrExpr::GetStatic(flag));
    ir.set_logical_type(ready, Ty::Boolean);
    let unset = constant(ir, IrConst::Boolean(false), Ty::Boolean);
    let pending = ir.add_expr(IrExpr::Equality {
        op: IrBinOp::Eq,
        mode: EqualityMode::Primitive,
        lhs: ready,
        rhs: unset,
    });
    ir.set_logical_type(pending, Ty::Boolean);
    let when = ir.add_expr(IrExpr::When {
        branches: vec![(Some(pending), run)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    ir.set_logical_type(when, Ty::Unit);
    when
}

/// A use of the enum whose initializer is `initializer`: the call, made only while the enum is
/// not built when `ready` names the flag that is all the initializer consults before it returns.
/// A use that runs the call every time pays for a call whose answer is already known.
pub(super) fn initialize(ir: &mut IrFile, initializer: FunId, ready: Option<u32>) -> ExprId {
    let build = call(ir, initializer, Vec::new(), Ty::Unit);
    match ready {
        Some(flag) => when_unbuilt(ir, flag, build),
        None => build,
    }
}

/// `values()`: run the initializer, then answer a fresh array of the constants.
///
/// Each constant goes at its current `ordinal`, visiting them in name order: Kotlin/Native's
/// `valuesForEnum` over its name-sorted `VALUES`. Once the enum is built that is declaration
/// order; read from inside a constant's construction, every constant not constructed yet still
/// has ordinal 0, so the last of them by name lands at 0 and their own places stay `null`.
fn values(
    ir: &mut IrFile,
    classifier: TypeName,
    owner: &str,
    names: &[String],
    slots: &[u32],
    initializer: FunId,
) -> FunId {
    let name = format!("{owner}$values");
    let enum_ty = Ty::obj_name(classifier);
    let array_ty = array_type(classifier);
    let build = call(ir, initializer, Vec::new(), Ty::Unit);
    let size = constant(
        ir,
        IrConst::Int(i32::try_from(slots.len()).expect("too many enum constants")),
        Ty::Int,
    );
    let array = ir.add_expr(IrExpr::NewArray {
        array_type: array_ty,
        size,
    });
    ir.set_logical_type(array, array_ty);
    let result = 0;
    let declaration = ir.add_expr(IrExpr::Variable {
        index: result,
        ty: array_ty,
        init: Some(array),
        named: false,
    });
    ir.set_logical_type(declaration, Ty::Unit);
    let mut stmts = vec![build, declaration];
    for index in name_order(names) {
        let constant = read_slot(ir, slots[index], enum_ty);
        let ordinal = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::EnumOrdinal,
                ret: Ty::Int,
            }),
            dispatch_receiver: Some(constant),
            args: Vec::new(),
        });
        ir.set_logical_type(ordinal, Ty::Int);
        let target = ir.add_expr(IrExpr::GetValue(result));
        ir.set_logical_type(target, array_ty);
        let element = read_slot(ir, slots[index], enum_ty);
        let store = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::ArraySet,
                ret: Ty::Unit,
            }),
            dispatch_receiver: Some(target),
            args: vec![ordinal, element],
        });
        ir.set_logical_type(store, Ty::Unit);
        stmts.push(store);
    }
    let answer = ir.add_expr(IrExpr::GetValue(result));
    ir.set_logical_type(answer, array_ty);
    let answer = ir.add_expr(IrExpr::Return(Some(answer)));
    ir.set_logical_type(answer, Ty::Nothing);
    stmts.push(answer);
    let body = unit_block(ir, stmts);
    function(ir, name, Vec::new(), array_ty, body)
}

/// `values()` as kotlinc-js/wasm builds it: run the initializer, then answer a fresh array of the
/// constants' slots as they stand, in declaration order (`arrayOf` of each entry's instance).
fn current_values(
    ir: &mut IrFile,
    classifier: TypeName,
    owner: &str,
    slots: &[u32],
    initializer: FunId,
) -> FunId {
    let name = format!("{owner}$values");
    let build = call(ir, initializer, Vec::new(), Ty::Unit);
    let array = values_array(ir, classifier, slots);
    let result = ir.add_expr(IrExpr::Return(Some(array)));
    ir.set_logical_type(result, Ty::Nothing);
    let body = unit_block(ir, vec![build, result]);
    function(ir, name, Vec::new(), array_type(classifier), body)
}

/// Publish a constant with a body from its subclass's constructor, right after the super call:
/// kotlinc-js/wasm's `EnumEntryInstancesBodyLowering`, so the body's own initializers already
/// find the constant.
fn publish_after_super_call(ir: &mut IrFile, subclass: TypeName, slot: u32) {
    let Some(class) = ir.class_id_by_name(subclass) else {
        return;
    };
    let this = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(this, Ty::obj_name(subclass));
    let publish = ir.add_expr(IrExpr::SetStatic {
        index: slot,
        value: this,
    });
    ir.set_logical_type(publish, Ty::Unit);
    let body = match ir.classes[class as usize].init_body {
        Some(body) => {
            let IrExpr::Block { stmts, .. } = &mut ir.exprs[body as usize] else {
                unreachable!("a constructor body is an effect block");
            };
            stmts.insert(0, publish);
            body
        }
        None => unit_block(ir, vec![publish]),
    };
    ir.classes[class as usize].init_body = Some(body);
}

/// The constants' declaration indices in Kotlin's name order: `String.compareTo`, which compares
/// UTF-16 units.
fn name_order(names: &[String]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by(|&a, &b| names[a].encode_utf16().cmp(names[b].encode_utf16()));
    order
}

/// `valueOf(name)`: run the initializer, then answer the first constant whose name is `name`, in
/// declaration order, or fail.
fn value_of(
    ir: &mut IrFile,
    classifier: TypeName,
    owner: &str,
    names: &[String],
    slots: &[u32],
    initializer: FunId,
) -> FunId {
    let name = format!("{owner}$valueOf");
    let enum_ty = Ty::obj_name(classifier);
    let build = call(ir, initializer, Vec::new(), Ty::Unit);
    let mut branches = Vec::with_capacity(names.len() + 1);
    for (constant_name, &slot) in names.iter().zip(slots) {
        let argument = read_parameter(ir);
        let candidate = constant(
            ir,
            IrConst::String(constant_name.as_str().into()),
            Ty::String,
        );
        let same = ir.add_expr(IrExpr::Equality {
            op: IrBinOp::Eq,
            mode: EqualityMode::Structural,
            lhs: argument,
            rhs: candidate,
        });
        ir.set_logical_type(same, Ty::Boolean);
        let found = read_slot(ir, slot, enum_ty);
        branches.push((Some(same), found));
    }
    let argument = read_parameter(ir);
    let missing = ir.add_expr(IrExpr::NoSuchEnumConstant {
        classifier,
        name: argument,
    });
    ir.set_logical_type(missing, Ty::Nothing);
    branches.push((None, missing));
    let selected = ir.add_expr(IrExpr::When {
        branches,
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    ir.set_logical_type(selected, enum_ty);
    let result = ir.add_expr(IrExpr::Return(Some(selected)));
    ir.set_logical_type(result, Ty::Nothing);
    let body = unit_block(ir, vec![build, result]);
    function(ir, name, vec![Ty::String], enum_ty, body)
}

/// A fresh `Array<E>` of the constants' slots as they stand.
pub(super) fn values_array(ir: &mut IrFile, classifier: TypeName, slots: &[u32]) -> ExprId {
    let enum_ty = Ty::obj_name(classifier);
    let elements: Vec<ExprId> = slots
        .iter()
        .map(|&slot| read_slot(ir, slot, enum_ty))
        .collect();
    let array_type = array_type(classifier);
    let array = ir.add_expr(IrExpr::Vararg {
        array_type,
        spreads: vec![false; elements.len()],
        elements,
        spreads_read_when_filled: Default::default(),
    });
    ir.set_logical_type(array, array_type);
    array
}

fn array_type(classifier: TypeName) -> Ty {
    Ty::obj_args("kotlin/Array", &[Ty::obj_name(classifier)])
}

fn throwable() -> Ty {
    Ty::obj_name(crate::types::wk::kotlin_throwable())
}

/// Read the static at `slot` as a value of type `ty`.
pub(super) fn read_slot(ir: &mut IrFile, slot: u32, ty: Ty) -> ExprId {
    let read = ir.add_expr(IrExpr::GetStatic(slot));
    ir.set_logical_type(read, ty);
    read
}

/// Call the function `function` of this file.
pub(super) fn call(ir: &mut IrFile, function: FunId, args: Vec<ExprId>, ty: Ty) -> ExprId {
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(function)),
        dispatch_receiver: None,
        args,
    });
    ir.set_logical_type(call, ty);
    call
}

fn read_parameter(ir: &mut IrFile) -> ExprId {
    let read = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(read, Ty::String);
    read
}

fn constant(ir: &mut IrFile, value: IrConst, ty: Ty) -> ExprId {
    let constant = ir.add_expr(IrExpr::Const(value));
    ir.set_logical_type(constant, ty);
    constant
}

fn write(ir: &mut IrFile, slot: u32, value: IrConst) -> ExprId {
    let ty = match value {
        IrConst::Boolean(_) => Ty::Boolean,
        _ => Ty::Null,
    };
    let value = constant(ir, value, ty);
    let write = ir.add_expr(IrExpr::SetStatic { index: slot, value });
    ir.set_logical_type(write, Ty::Unit);
    write
}

fn unit_block(ir: &mut IrFile, stmts: Vec<ExprId>) -> ExprId {
    let block = ir.add_expr(IrExpr::Block { stmts, value: None });
    ir.set_logical_type(block, Ty::Unit);
    block
}

/// A compiler-generated static function of this file.
fn function(ir: &mut IrFile, name: String, params: Vec<Ty>, ret: Ty, body: ExprId) -> FunId {
    let function = ir.add_fun(IrFunction {
        name,
        params,
        ret,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    // Compiler-generated: no source declaration of its own, and no public name.
    ir.synthetic_methods.insert(function);
    function
}

/// The first value index no expression under `root` declares or reads: the constants' argument
/// preludes declare their own locals in the initializer's frame.
fn next_free_value(ir: &IrFile, root: ExprId) -> u32 {
    crate::ir::value_namespace_expressions(ir, root)
        .into_iter()
        .filter_map(|expression| match ir.expr(expression) {
            IrExpr::GetValue(index)
            | IrExpr::SetValue { var: index, .. }
            | IrExpr::Variable { index, .. } => Some(*index + 1),
            IrExpr::Try { catches, .. } => catches.iter().map(|catch| catch.var + 1).max(),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}
