//! Constructor calls that leave arguments out, rewritten to reach their constructor's
//! default-argument entry with the whole frame: the compiler-supplied prefix as it was, each
//! supplied argument in its parameter's place, an [`IrExpr::AbsentArgument`] in each omitted one,
//! and the omission masks after them.
//!
//! A constructor is called four ways: a construction `C(…)`, a class's `super(…)` (an enum
//! constant with a body included, whose subclass passes the constant's arguments), a secondary
//! constructor's `this(…)` or `super(…)`, and an enum constant. Each already names the exact
//! constructor the checker selected; the rewrite names the entry's place instead.
//!
//! A construction of a class another file of the module declares calls the entry that file
//! publishes for its constructor's defaults, a [`Callee::ModuleConstructorDefaultEntry`].
//!
//! A call this lowering cannot realize keeps its checked form and its omitted ordinals, so the
//! backend's own decline names it: a delegation to a dependency's constructor.

use crate::ir::{Callee, ClassId, ExprId, IrConstructorTarget, IrExpr, IrFile};
use crate::types::Ty;

use super::call_sites::{arguments, frame, replace, Frame};
use super::constructor_entries::{declared, DeclaredConstructor};
use super::entries::Entries;

/// Rewrite `site` when it is a construction of a class of this file that leaves arguments out.
pub(super) fn rewrite(ir: &mut IrFile, entries: &mut Entries, site: ExprId) {
    let IrExpr::New {
        internal,
        args,
        ctor_desc: None,
        external_target,
        defaults,
        default_prefix_count,
        declared_params,
        ..
    } = ir.expr(site)
    else {
        return;
    };
    if defaults.is_empty() {
        return;
    }
    let has_declared_params = declared_params.is_some();
    let dependency = external_target.is_some();
    let (internal, default_prefix_count) = (*internal, *default_prefix_count);
    // A dependency's constructor is called through its own entry, unless this file materialized
    // its class: then the class's constructors, the entry among them, are this file's.
    let Some(class) = ir.class_id_by_name(internal) else {
        if !dependency {
            module_construction(ir, site);
        }
        return;
    };
    let Some(&target) = ir.construction_targets.get(&site) else {
        return;
    };
    let Some(constructor) = declared(ir, class, target.ordinal) else {
        return;
    };
    let prefix = constructor.prefix.len();
    if default_prefix_count as usize != prefix || args.len() < prefix {
        return;
    }
    let (leading, supplied) = args.split_at(prefix);
    let Some(frame) = frame(supplied, defaults, constructor.parameters.len()) else {
        return;
    };
    let mut args = leading.to_vec();
    let Some((entry, operands)) = reach(ir, entries, class, target, &constructor, frame) else {
        return;
    };
    args.extend(operands);
    let parameters = entry_parameters(ir, class, entry);
    let declared_params = has_declared_params.then(|| {
        constructor
            .prefix
            .iter()
            .copied()
            .chain(parameters.iter().copied())
            .collect()
    });
    ir.exprs[site as usize] = IrExpr::New {
        internal,
        args,
        ctor_params: Some(parameters),
        declared_params,
        ctor_desc: None,
        external_target: None,
        defaults: Box::new([]),
        default_prefix_count,
    };
    ir.construction_targets.insert(site, entry);
}

/// Rewrite the construction at `site` of a class another file declares, which leaves arguments
/// out, to call the entry that file publishes for the selected constructor's defaults: the
/// enclosing instance of an inner class, then the constructor's whole frame and the masks.
fn module_construction(ir: &mut IrFile, site: ExprId) {
    let IrExpr::New {
        internal,
        args,
        defaults,
        default_prefix_count,
        ..
    } = ir.expr(site)
    else {
        return;
    };
    let Some(&constructor) = ir.module_constructions.selected.get(&site) else {
        return;
    };
    let Some(record) = ir.module_constructions.records.get(&constructor) else {
        return;
    };
    let outer = record.outer.map(Ty::obj_name);
    let prefix = usize::from(outer.is_some());
    if *default_prefix_count as usize != prefix || args.len() < prefix {
        return;
    }
    let (leading, supplied) = args.split_at(prefix);
    let params = record.parameters.to_vec();
    let Some(frame) = frame(supplied, defaults, params.len()) else {
        return;
    };
    let internal = *internal;
    let mut operands = leading.to_vec();
    let result = ir
        .checked_type(site)
        .unwrap_or_else(|| Ty::obj_name(internal));
    operands.extend(arguments(ir, &params, frame));
    ir.module_constructions.selected.remove(&site);
    replace(
        ir,
        site,
        IrExpr::Call {
            callee: Box::new(Callee::ModuleConstructorDefaultEntry {
                constructor,
                outer,
                params,
                ret: result,
            }),
            dispatch_receiver: None,
            args: operands,
        },
        result,
    );
}

/// Rewrite every delegation and enum constant of this file's classes that leaves arguments out.
pub(super) fn rewrite_delegations(ir: &mut IrFile, entries: &mut Entries) {
    for class in 0..ir.classes.len() {
        let class = ClassId::try_from(class).expect("too many classes");
        super_call(ir, entries, class);
        for ordinal in 0..ir.classes[class as usize].secondary_ctors.len() {
            delegation(ir, entries, class, ordinal);
        }
        for constant in 0..ir.classes[class as usize].enum_entries.len() {
            enum_constant(ir, entries, class, constant);
        }
    }
}

/// The primary constructor's `super(…)` of `class`. Its operands are the superclass
/// constructor's whole frame, with a placeholder in each omitted parameter.
fn super_call(ir: &mut IrFile, entries: &mut Entries, class: ClassId) {
    let declaration = &ir.classes[class as usize];
    let name = declaration.fq_name_id();
    let Some(omitted) = ir.super_constructor_default_arguments.get(&name) else {
        return;
    };
    if ir.external_super_constructors.contains_key(&name) {
        external_super_call(ir, name, omitted.clone());
        return;
    }
    let Some(parent) = ir.class_id_by_name(declaration.superclass) else {
        return;
    };
    let target = declaration.super_ctor;
    let Some(constructor) = declared(ir, parent, target.ordinal) else {
        return;
    };
    let prefix = constructor.prefix.len();
    let declaration = &ir.classes[class as usize];
    if declaration.super_ctor_params.len() != declaration.super_args.len() {
        return;
    }
    let Some(frame) = omitting(&declaration.super_args, prefix, &constructor, omitted) else {
        return;
    };
    let Some((entry, operands)) = reach(ir, entries, parent, target, &constructor, frame) else {
        return;
    };
    let parameters = entry_parameters(ir, parent, entry);
    let declaration = &mut ir.classes[class as usize];
    declaration.super_args.truncate(prefix);
    declaration.super_args.extend(operands);
    declaration.super_ctor_params.truncate(prefix);
    declaration.super_ctor_params.extend(parameters);
    declaration.super_ctor = entry;
    ir.super_constructor_default_arguments.remove(&name);
}

/// The `this(…)` or `super(…)` of secondary constructor `ordinal` of `class`. Its operands are the
/// target's whole frame, with a placeholder in each omitted parameter; a `this(…)` leaves the
/// prefix out, passing on its own.
fn delegation(ir: &mut IrFile, entries: &mut Entries, class: ClassId, ordinal: usize) {
    let declaration = &ir.classes[class as usize];
    let secondary = &declaration.secondary_ctors[ordinal];
    if secondary.default_parameters.is_empty() {
        return;
    }
    let (owner, target, passes_prefix) = match &secondary.delegate {
        crate::ir::CtorDelegateTarget::This { target, .. } => (Some(class), *target, false),
        crate::ir::CtorDelegateTarget::Super { owner, target, .. } => {
            let key = (declaration.fq_name_id(), ordinal as u32);
            if ir.external_secondary_super_constructors.contains_key(&key) {
                external_delegation(ir, class, ordinal, key);
                return;
            }
            (ir.class_id_by_name(*owner), *target, true)
        }
        crate::ir::CtorDelegateTarget::ImplicitEnumBase => return,
    };
    let Some(owner) = owner else { return };
    let Some(constructor) = declared(ir, owner, target.ordinal) else {
        return;
    };
    let prefix = if passes_prefix {
        constructor.prefix.len()
    } else {
        0
    };
    let secondary = &ir.classes[class as usize].secondary_ctors[ordinal];
    let Some(frame) = omitting(
        &secondary.delegate_args,
        prefix,
        &constructor,
        &secondary.default_parameters,
    ) else {
        return;
    };
    let Some((entry, operands)) = reach(ir, entries, owner, target, &constructor, frame) else {
        return;
    };
    let parameters = entry_parameters(ir, owner, entry);
    let secondary = &mut ir.classes[class as usize].secondary_ctors[ordinal];
    let target_params = match &mut secondary.delegate {
        crate::ir::CtorDelegateTarget::This {
            target_params,
            target,
            ..
        }
        | crate::ir::CtorDelegateTarget::Super {
            target_params,
            target,
            ..
        } => {
            *target = entry;
            target_params
        }
        crate::ir::CtorDelegateTarget::ImplicitEnumBase => unreachable!("checked above"),
    };
    target_params.truncate(prefix);
    target_params.extend(parameters);
    secondary.delegate_args.truncate(prefix);
    secondary.delegate_args.extend(operands);
    secondary.default_parameters.clear();
}

/// Enum constant `constant` of `class`, which supplies only the arguments it writes. A constant
/// with a body is constructed through its subclass, whose `super(…)` carries its arguments.
fn enum_constant(ir: &mut IrFile, entries: &mut Entries, class: ClassId, constant: usize) {
    let entry = &ir.classes[class as usize].enum_entries[constant];
    if entry.default_parameters.is_empty() || entry.subclass.is_some() {
        return;
    }
    let target = entry.constructor;
    let mut omitted = entry.default_parameters.clone();
    omitted.sort_unstable();
    let Some(constructor) = declared(ir, class, target.ordinal) else {
        return;
    };
    if !constructor.prefix.is_empty() {
        return;
    }
    let entry = &ir.classes[class as usize].enum_entries[constant];
    let Some(frame) = frame(&entry.args, &omitted, constructor.parameters.len()) else {
        return;
    };
    let Some((reached, operands)) = reach(ir, entries, class, target, &constructor, frame) else {
        return;
    };
    let parameters = entry_parameters(ir, class, reached);
    let entry = &mut ir.classes[class as usize].enum_entries[constant];
    entry.args = operands;
    entry.constructor_parameter_types = parameters;
    entry.constructor = reached;
    entry.default_parameters.clear();
}

/// The frame of a delegation whose `operands` are `prefix` compiler-supplied ones and then one per
/// source parameter, with a placeholder at each of the `omitted` source ordinals.
fn omitting(
    operands: &[ExprId],
    prefix: usize,
    constructor: &impl SourceParameters,
    omitted: &[u32],
) -> Option<Frame> {
    let supplied = operands.get(prefix..)?;
    if supplied.len() != constructor.source_parameter_count()
        || omitted
            .iter()
            .any(|&ordinal| ordinal as usize >= supplied.len())
    {
        return None;
    }
    Some(
        supplied
            .iter()
            .enumerate()
            .map(|(ordinal, &operand)| (!omitted.contains(&(ordinal as u32))).then_some(operand))
            .collect(),
    )
}

/// The source parameters of a constructor a delegation passes arguments to.
trait SourceParameters {
    fn source_parameter_count(&self) -> usize;
}

impl SourceParameters for DeclaredConstructor {
    fn source_parameter_count(&self) -> usize {
        self.parameters.len()
    }
}

impl SourceParameters for Vec<Ty> {
    fn source_parameter_count(&self) -> usize {
        self.len()
    }
}

/// The entry of the constructor `target` of `class` selects, and its operands for `frame` after
/// the prefix, when every parameter `frame` leaves out has a default.
fn reach(
    ir: &mut IrFile,
    entries: &mut Entries,
    class: ClassId,
    target: IrConstructorTarget,
    constructor: &DeclaredConstructor,
    frame: Frame,
) -> Option<(IrConstructorTarget, Vec<ExprId>)> {
    let omits_only_defaults = frame
        .iter()
        .zip(&constructor.defaults)
        .all(|(argument, default)| argument.is_some() || default.is_some());
    if frame.len() != constructor.parameters.len() || !omits_only_defaults {
        return None;
    }
    let entry = entries.constructor_entry(ir, class, target)?;
    Some((entry, arguments(ir, &constructor.parameters, frame)))
}

/// The parameters after the prefix of the entry `entry` reaches in `class`: the source
/// parameters, then the mask words.
fn entry_parameters(ir: &IrFile, class: ClassId, entry: IrConstructorTarget) -> Vec<Ty> {
    ir.classes[class as usize].secondary_ctors[entry.ordinal as usize - 1]
        .params
        .clone()
}

/// The `super(…)` of `class` to a dependency's constructor, which leaves arguments out: the
/// dependency's own default-argument entry fills them, so the call passes the enclosing instance
/// of an inner superclass as it was, then the constructor's whole frame with a placeholder in each
/// omitted parameter, and the omission masks after it.
fn external_super_call(ir: &mut IrFile, name: crate::types::TypeName, omitted: Vec<u32>) {
    let Some(class) = ir.class_id_by_name(name) else {
        return;
    };
    let Some(prefix) = ir
        .external_super_constructors
        .get(&name)
        .map(|target| target.prefix as usize)
    else {
        return;
    };
    let declaration = &ir.classes[class as usize];
    let Some(parameters) = declaration
        .super_ctor_params
        .get(prefix..)
        .map(<[Ty]>::to_vec)
    else {
        return;
    };
    let Some(frame) = omitting(&declaration.super_args, prefix, &parameters, &omitted) else {
        return;
    };
    let operands = arguments(ir, &parameters, frame);
    let declaration = &mut ir.classes[class as usize];
    declaration.super_args.truncate(prefix);
    declaration.super_args.extend(operands);
    declaration
        .super_ctor_params
        .splice(prefix.., with_mask_words(parameters));
    if let Some(target) = ir.external_super_constructors.get_mut(&name) {
        target.default_entry = true;
    }
    ir.super_constructor_default_arguments.remove(&name);
}

/// The `super(…)` of secondary constructor `ordinal` of `class` to a dependency's constructor,
/// which leaves arguments out; see [`external_super_call`].
fn external_delegation(
    ir: &mut IrFile,
    class: ClassId,
    ordinal: usize,
    key: (crate::types::TypeName, u32),
) {
    let Some(prefix) = ir
        .external_secondary_super_constructors
        .get(&key)
        .map(|target| target.prefix as usize)
    else {
        return;
    };
    let secondary = &ir.classes[class as usize].secondary_ctors[ordinal];
    let crate::ir::CtorDelegateTarget::Super { target_params, .. } = &secondary.delegate else {
        return;
    };
    let Some(parameters) = target_params.get(prefix..).map(<[Ty]>::to_vec) else {
        return;
    };
    let Some(frame) = omitting(
        &secondary.delegate_args,
        prefix,
        &parameters,
        &secondary.default_parameters,
    ) else {
        return;
    };
    let operands = arguments(ir, &parameters, frame);
    let secondary = &mut ir.classes[class as usize].secondary_ctors[ordinal];
    secondary.delegate_args.truncate(prefix);
    secondary.delegate_args.extend(operands);
    secondary.default_parameters.clear();
    if let crate::ir::CtorDelegateTarget::Super { target_params, .. } = &mut secondary.delegate {
        target_params.splice(prefix.., with_mask_words(parameters));
    }
    if let Some(target) = ir.external_secondary_super_constructors.get_mut(&key) {
        target.default_entry = true;
    }
}

/// `parameters` followed by the `Int` mask words an entry for them takes.
fn with_mask_words(mut parameters: Vec<Ty>) -> Vec<Ty> {
    let words = super::masks::mask_words(parameters.len());
    parameters.extend(std::iter::repeat_n(Ty::Int, words));
    parameters
}
