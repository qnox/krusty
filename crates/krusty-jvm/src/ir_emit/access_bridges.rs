//! The synthetic `access$…` methods a private declaration needs when something outside it calls it.
//!
//! Each one forwards to an already-selected declaration; nothing here looks a target up, and the
//! bridge's own shape follows that declaration's rather than the call site's.

use super::inherited_member_target::InheritedMemberTarget;
use super::*;

/// The `access$<name>` bridges the callable references to `class`'s private functions call, which
/// kotlinc appends to the class after its declared members. Each is the function the JVM lowered it
/// into, emitted as any other method.
pub(super) fn emit_function_reference_bridges(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    facade: &str,
    cw: &mut ClassWriter,
    env: &EmitEnv,
) {
    for &target in &class.methods {
        let Some(bridge) = env.generated_members.function_reference_bridge(target) else {
            continue;
        };
        emit_method(
            ir,
            bridge,
            MethodSlot {
                static_owner: StaticOwner::Class(class.fq_name),
                instance: false,
            },
            &class.fq_name(),
            facade,
            cw,
            env,
        );
    }
}

pub(super) fn emit_function_reference_access_bridge(
    ir: &IrFile,
    fid: u32,
    owner: &str,
    cw: &mut ClassWriter,
    owner_is_interface: bool,
    line: u32,
) {
    let function = &ir.functions[fid as usize];
    let parameters = jvm_function_params(ir, fid);
    let result = jvm_declared_ty(&function.ret);
    // A STATIC target — a value class's member accessor, realized over the carrier — is already
    // callable without an instance, so the bridge takes exactly its parameters and `invokestatic`s
    // it. An instance target keeps the owner ahead of them and a non-virtual call to the private
    // declaration.
    // A named object's `@JvmStatic` member is a static method too.
    let is_static =
        function.is_static || super::jvm_static_members::singleton_static_owner(ir, fid).is_some();
    let mut bridge_parameters = Vec::with_capacity(parameters.len() + 1);
    if !is_static {
        bridge_parameters.push(Ty::obj(owner));
    }
    bridge_parameters.extend(parameters.iter().copied());
    let name = format!("access${}", function.name);
    let bridge_descriptor = method_descriptor(&bridge_parameters, result);
    // kotlinc visits a method's name and descriptor before its body.
    cw.reserve_method_name(&name);
    cw.reserve_descriptor(&bridge_descriptor);
    let mut code = CodeBuilder::new(bridge_parameters.iter().map(|ty| slot_words(*ty)).sum());
    let suspend = ir.suspend_funs.contains(&fid);
    if suspend && line != 0 {
        code.mark_line(line);
    }
    let mut slot = 0u16;
    if !is_static {
        code.aload(0);
        slot = 1;
    }
    for &parameter in &parameters {
        load(parameter, slot, &mut code);
        slot += slot_words(parameter);
    }
    let descriptor = method_descriptor(&parameters, result);
    let method = if owner_is_interface {
        cw.interface_methodref(owner, &function.name, &descriptor)
    } else {
        cw.methodref(owner, &function.name, &descriptor)
    };
    let argument_words = parameters.iter().map(|ty| slot_words(*ty) as i32).sum();
    if !suspend && line != 0 {
        code.mark_line(line);
    }
    if is_static {
        code.invokestatic(method, argument_words, slot_words(result) as i32);
    } else {
        code.invokespecial(method, argument_words, slot_words(result) as i32);
    }
    emit_return(result, &mut code);
    code.ensure_locals(slot);
    code.link();
    let flags = 0x1019 | super::method_access::varargs_access(ir, fid);
    cw.add_method(
        flags, /* PUBLIC | STATIC | FINAL | SYNTHETIC | VARARGS? */
        &name,
        &bridge_descriptor,
        &code,
    );
    let receiver = (!is_static).then_some(owner);
    set_bridge_locals(
        ir,
        fid,
        receiver,
        &parameters,
        &name,
        &bridge_descriptor,
        cw,
    );
}

/// kotlinc's whole-method locals of an `access$…` bridge: `$this` for the `receiver` class of an
/// instance target, then the target's own parameter names over the slots they arrive in.
fn set_bridge_locals(
    ir: &IrFile,
    fid: u32,
    receiver: Option<&str>,
    parameters: &[Ty],
    name: &str,
    descriptor: &str,
    cw: &mut ClassWriter,
) {
    let names = crate::parameter_names::access_bridge_locals(ir, fid, parameters)
        .expect("an access bridge target carries exact parameter identities");
    let mut locals = Vec::with_capacity(parameters.len() + 1);
    let mut slot = 0u16;
    if let Some(owner) = receiver {
        locals.push(("$this".to_string(), format!("L{owner};"), 0));
        slot = 1;
    }
    for (name, &parameter) in names.into_iter().zip(parameters) {
        if let Some(name) = name {
            locals.push((name, local_variable_desc(parameter), slot));
        }
        slot += slot_words(parameter);
    }
    cw.set_method_debug(name, descriptor, None, &locals);
}

/// The member shape carried through an `access$<name>$jd` bridge. The vararg and suspend bits are
/// recorded declaration facts, not inferred from a descriptor or generated spelling.
pub(super) struct JdAccessBridgeMember<'a> {
    pub(super) name: &'a str,
    pub(super) param_tys: &'a [Ty],
    pub(super) parameter_names: &'a [Option<String>],
    pub(super) ret: Ty,
    pub(super) varargs: u16,
    pub(super) suspend: bool,
}

/// The result an `access$<name>$jd` bridge declares for a member whose Kotlin result is `declared`,
/// carried as `physical`. kotlinc declares the bridge as a function, so the one of a property typed
/// `Unit` returns nothing, though the getter it calls answers the singleton.
pub(super) fn jd_access_bridge_result(declared: &Ty, physical: Ty) -> Ty {
    if physical == Ty::obj("kotlin/Unit") && declared.canonical_semantic() == Ty::Unit {
        Ty::Unit
    } else {
        physical
    }
}

/// Emit an `enable`-mode interface's `access$<name>$jd` bridge: for its own default method, or the
/// one it republishes an inherited default under. The bridge declares `member`'s shape and calls
/// the default as `target` declares it; an ordinary bridge marks the non-virtual call, and
/// coroutine lowering gives a suspend bridge's whole generated body the declaration line.
pub(super) fn emit_specialized_jd_access_bridge(
    cw: &mut ClassWriter,
    interface: krusty::types::TypeName,
    decl_line: u32,
    member: JdAccessBridgeMember<'_>,
    target: InheritedMemberTarget<'_>,
) {
    let JdAccessBridgeMember {
        name: member_name,
        param_tys,
        parameter_names,
        ret,
        varargs,
        suspend,
    } = member;
    assert_eq!(
        parameter_names.len(),
        param_tys.len(),
        "an access bridge needs every declaration parameter identity"
    );
    let fq = interface.render();
    let member_desc = method_descriptor(target.params, target.ret);
    let mut with_receiver = vec![Ty::obj_name(interface)];
    with_receiver.extend_from_slice(param_tys);
    let bridge_desc = method_descriptor(&with_receiver, ret);
    let name = format!("access${member_name}$jd");
    cw.reserve_method_name(&name);
    cw.reserve_descriptor(&bridge_desc);
    let argument_words = 1 + param_tys.iter().map(|t| slot_words(*t)).sum::<u16>();
    let mut code = CodeBuilder::new(argument_words);
    if suspend && decl_line != 0 {
        code.mark_line(decl_line);
    }
    code.aload(0);
    target.load_arguments(cw, &mut code, 1, param_tys);
    if !suspend && decl_line != 0 {
        code.mark_line(decl_line);
    }
    let target_words = 1 + target.params.iter().map(|t| slot_words(*t)).sum::<u16>();
    let member = cw.interface_methodref(&fq, member_name, &member_desc);
    code.invokespecial(member, target_words as i32, slot_words(target.ret) as i32);
    target.cast_result(cw, &mut code, ret);
    emit_return(ret, &mut code);
    code.ensure_locals(argument_words);
    code.link();
    cw.add_method_sig(0x1009 | varargs, &name, &bridge_desc, &code, None);
    let mut locals = vec![("$this".to_string(), format!("L{fq};"), 0)];
    let mut slot = 1u16;
    for (index, parameter) in param_tys.iter().enumerate() {
        if let Some(parameter_name) = &parameter_names[index] {
            locals.push((
                parameter_name.clone(),
                local_variable_desc(*parameter),
                slot,
            ));
        }
        slot += slot_words(*parameter);
    }
    cw.set_method_debug(&name, &bridge_desc, None, &locals);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ProtectedMemberAccessBridge {
    pub owner: krusty::types::TypeName,
    name: String,
    target_parameters: Vec<Ty>,
    pub bridge_parameters: Vec<Ty>,
    result: Ty,
    parameter_names: Vec<Option<String>>,
    /// The instance field a protected `@JvmField` property's bridge reads or writes in place of
    /// an accessor, which such a property does not have.
    field: Option<String>,
    /// The backing field a default accessor's bridge reads or writes in the bridge owner's own
    /// class, as kotlinc's accessor inlines the default accessor it stands for. The use site still
    /// calls the accessor-named bridge.
    backing_field: Option<String>,
    /// `ACC_VARARGS` when the bridged target function ends in a non-suspend `vararg`.
    varargs: u16,
}

impl ProtectedMemberAccessBridge {
    /// The accessor of a protected property accessor that a reference carrier calls: named after
    /// the accessor, over its own erased descriptor.
    pub(super) fn of_reference(
        bridge: &crate::property_references::ProtectedReferenceBridgeMethod,
    ) -> Self {
        let (parameters, result) = parse_physical_method_desc(&bridge.target_descriptor)
            .expect("a protected reference bridge retains a selected accessor descriptor");
        let target_parameters = parameters.iter().map(ir_ty_to_jvm).collect::<Vec<_>>();
        Self {
            owner: bridge.owner,
            name: bridge.target_name.clone(),
            parameter_names: bridge.target_parameter_names.clone(),
            bridge_parameters: target_parameters.clone(),
            target_parameters,
            result: ir_ty_to_jvm(&result),
            field: None,
            backing_field: None,
            varargs: 0,
        }
    }

    /// The accessor's name and descriptor, which identify it in its owner.
    pub(super) fn signature(&self) -> (String, String) {
        let mut parameters = Vec::with_capacity(self.bridge_parameters.len() + 1);
        parameters.push(Ty::obj_name(self.owner));
        parameters.extend(self.bridge_parameters.iter().copied());
        (
            format!("access${}", self.name),
            method_descriptor(&parameters, self.result),
        )
    }
}

#[derive(Clone, Default)]
pub(super) struct MemberAccessBridges {
    pub private: krusty::fx_hash::HashSet<u32>,
    /// Each call that reaches a bridged private member, with that member's class and function.
    pub private_calls: krusty::fx_hash::HashMap<krusty::ir::ExprId, (u32, u32)>,
    pub protected: krusty::fx_hash::HashMap<krusty::ir::ExprId, ProtectedMemberAccessBridge>,
}

impl MemberAccessBridges {
    /// Hand the planned bridges to the emit run for the emitters that consult them.
    pub(super) fn install(&self, run: &super::EmitRun) {
        run.private_member_access_bridges
            .borrow_mut()
            .clone_from(&self.private);
        run.protected_member_access_bridges
            .borrow_mut()
            .clone_from(&self.protected);
        run.private_member_bridge_calls
            .borrow_mut()
            .clone_from(&self.private_calls);
    }
}

fn protected_bridge_owner(
    ir: &IrFile,
    expression: krusty::ir::ExprId,
    receiver: Option<krusty::ir::ExprId>,
    physical_owner: &str,
    target_owner: krusty::types::TypeName,
) -> Option<krusty::types::TypeName> {
    let receiver_owner = receiver
        .and_then(|receiver| ir.logical_type(receiver))
        .and_then(krusty::types::Ty::kotlin_class_internal);
    receiver_owner
        .filter(|receiver| *receiver != target_owner && ir.class_id_by_name(*receiver).is_some())
        .or_else(|| {
            std::iter::successors(
                ir.expression_owners.get(&expression).copied(),
                |enclosing| enclosing.nested_owner(),
            )
            .find(|enclosing| {
                !enclosing.matches(physical_owner) && ir.class_id_by_name(*enclosing).is_some()
            })
        })
        .filter(|bridge_owner| {
            !bridge_owner.matches(physical_owner)
                && bridge_owner.namespace() != target_owner.namespace()
        })
}

/// The class whose `access$` bridge a protected member read from a non-private inline function's
/// body goes through. The body is copied into other classes, which may not be subclasses of the
/// member's owner, so kotlinc routes every such access through an accessor on the class that
/// declares the inline function, even when the member lives in that class itself.
fn exported_protected_bridge_owner(
    ir: &IrFile,
    caller: Option<krusty::ir::ClassId>,
    exports: ProtectedExport,
    target_owner: krusty::types::TypeName,
) -> Option<krusty::types::TypeName> {
    let caller = caller?;
    let owner = ir.classes.get(caller as usize)?.fq_name;
    match exports {
        ProtectedExport::InlineBody => Some(owner),
        // A `crossinline` literal of an ordinary function moves into an object of the function's own
        // package, which reaches a package-visible member directly; from another package kotlinc
        // goes through the accessor.
        ProtectedExport::CrossinlineLiteral if owner.namespace() != target_owner.namespace() => {
            Some(owner)
        }
        ProtectedExport::CrossinlineLiteral | ProtectedExport::NotExported => None,
    }
}

/// What copies the code of a protected member's use into other classes.
#[derive(Clone, Copy)]
enum ProtectedExport {
    /// The use stands in a non-private inline function's own body, copied into callers anywhere.
    InlineBody,
    /// The use stands in a `crossinline` literal the callee may move into an object of its own.
    CrossinlineLiteral,
    /// The use stands in code no other class receives a copy of.
    NotExported,
}

/// The bridge a protected property of this module's class goes through when a non-private inline
/// function of `caller` reads or writes it. The property is the declaration the frontend selected
/// for the operation. The accessor body of a default, final accessor in the bridge owner's own
/// class is the backing field access; any other accessor, including an open or `lateinit`
/// property's, is called on `$this`, so a subclass override still runs.
fn exported_source_property_bridge(
    ir: &IrFile,
    realizations: &crate::property_realizations::PropertyRealizations,
    expression: krusty::ir::ExprId,
    caller: Option<krusty::ir::ClassId>,
    exports: ProtectedExport,
) -> Option<ProtectedMemberAccessBridge> {
    let caller = caller?;
    let (operation, write) = match ir.expr(expression) {
        IrExpr::PropertyRead { operation, .. } => (operation.unwrap_or(expression), false),
        IrExpr::PropertyWrite { operation, .. } => (operation.unwrap_or(expression), true),
        _ => return None,
    };
    let crate::property_realizations::PropertyRealization::Local(target) =
        realizations.get(operation)?
    else {
        return None;
    };
    let krusty::ir::IrLocalPropertyLayout::Member {
        class: declaring,
        property: index,
        ..
    } = ir.property_layout_at(operation, *target).ok()??
    else {
        return None;
    };
    let class = ir.classes.get(declaring as usize)?;
    let in_declaring_package = ir
        .classes
        .get(caller as usize)
        .is_some_and(|caller| caller.fq_name_id().namespace() == class.fq_name_id().namespace());
    match exports {
        ProtectedExport::InlineBody => {}
        ProtectedExport::CrossinlineLiteral if !in_declaring_package => {}
        ProtectedExport::CrossinlineLiteral | ProtectedExport::NotExported => return None,
    }
    let property = class.properties.get(index as usize)?;
    let visibility = if write {
        property.setter_visibility
    } else {
        property.visibility
    };
    if visibility != krusty::types::Visibility::Protected {
        return None;
    }
    let accessor = if write {
        krusty::names::property_setter_name(&property.name)
    } else {
        krusty::names::property_getter_name(&property.name)
    };
    let value = jvm_declared_ty(&property.ty);
    let declared_accessor = if write {
        property.setter
    } else {
        property.getter
    };
    let backing_field = (declaring == caller
        && declared_accessor.is_none()
        && property.delegate_field.is_none()
        && !super::declared_property_access::keeps_accessor_in_class(class, property, write))
    .then_some(property.backing_field)
    .flatten()
    .map(|field| super::instance_field_names::backing_field_name(ir, declaring, field as usize));
    Some(ProtectedMemberAccessBridge {
        owner: ir.classes.get(caller as usize)?.fq_name,
        name: accessor,
        target_parameters: if write { vec![value] } else { Vec::new() },
        bridge_parameters: if write { vec![value] } else { Vec::new() },
        result: if write { Ty::Unit } else { value },
        parameter_names: if write {
            vec![Some("<set-?>".to_owned())]
        } else {
            Vec::new()
        },
        field: None,
        backing_field,
        varargs: 0,
    })
}

/// The source class that encloses `caller` and may call protected `target`.
///
/// A nested class does not carry the receiver's classifier on every classpath call, and it is not
/// itself a subclass. The class it is declared in is, when that class extends the member's owner
/// and lives in another package.
fn enclosing_protected_subclass(
    ir: &IrFile,
    classifiers: &crate::member_dispatch::CheckedDispatchClassifiers<'_>,
    caller: krusty::ir::ClassId,
    target: krusty::types::TypeName,
) -> Result<Option<krusty::types::TypeName>, crate::member_dispatch::MissingClassifier> {
    let mut pending = std::collections::VecDeque::from([caller]);
    let mut seen = krusty::fx_hash::HashSet::default();
    seen.insert(caller);
    while let Some(current) = pending.pop_front() {
        for next in enclosing_classes(ir, current) {
            if !seen.insert(next) {
                continue;
            }
            let Some(next_name) = ir.classes.get(next as usize).map(|class| class.fq_name) else {
                return Ok(None);
            };
            if next_name != target
                && next_name.namespace() != target.namespace()
                && crate::member_dispatch::inherits(classifiers, next_name, target)?
            {
                return Ok(Some(next_name));
            }
            pending.push_back(next);
        }
    }
    Ok(None)
}

/// Every exact classifier edge out of `class`'s lexical enclosure. A function can be attached to
/// several specialized class copies, so this returns the recorded set instead of choosing one by
/// whether it happens to inherit the protected target.
pub(super) fn enclosing_classes(
    ir: &IrFile,
    class: krusty::ir::ClassId,
) -> Vec<krusty::ir::ClassId> {
    let Some(enclosure) = ir
        .classes
        .get(class as usize)
        .and_then(|declared| declared.enclosure)
    else {
        return Vec::new();
    };
    match enclosure {
        krusty::ir::IrEnclosure::Function(function)
        | krusty::ir::IrEnclosure::DefaultFunction(function)
        | krusty::ir::IrEnclosure::VersionWrapper { function, .. }
        | krusty::ir::IrEnclosure::Lambda(function) => ir
            .class_method_owners
            .get(&function)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&owner| owner != class)
            .collect(),
        krusty::ir::IrEnclosure::ClassInitializer(owner)
        | krusty::ir::IrEnclosure::Constructor { class: owner, .. }
        | krusty::ir::IrEnclosure::DefaultConstructor { class: owner, .. }
        | krusty::ir::IrEnclosure::Classifier(owner) => vec![owner],
        krusty::ir::IrEnclosure::PropertyAccessor { property, setter } => {
            let function = super::property_accessor_function(ir, property, setter);
            ir.class_method_owners
                .get(&function)
                .into_iter()
                .flatten()
                .copied()
                .filter(|&owner| owner != class)
                .collect()
        }
        krusty::ir::IrEnclosure::File => Vec::new(),
    }
}

/// The local-variable names of a protected property accessor's parameters: the setter's value is
/// named as its declaration names it.
fn protected_property_parameter_names(
    property: &krusty::ir::IrModuleProperty,
    write: bool,
    accessor: &str,
) -> Vec<Option<String>> {
    let mut names = vec![None; property.context_parameters.len()];
    names.extend(property.extension_receiver.map(|_| None));
    if write {
        let setter = property.setter_parameter.as_ref().map(std::slice::from_ref);
        names.push(setter.and_then(|identity| {
            crate::parameter_names::resolved_local_variables(identity, &[property.ty], accessor)
                .pop()
                .flatten()
        }));
    }
    names
}

/// Plan the private and protected member bridges.
///
/// Both emission passes read the same IR and the bridges depend on neither dead nor rescued
/// lambdas, so they are planned once, before any pass.
pub(super) fn plan_member_bridges(
    ir: &IrFile,
    facade: &str,
    jvm_default: JvmDefaultMode,
    realizations: &crate::property_realizations::PropertyRealizations,
    contexts: &[static_accessors::EmissionContext],
    classifiers: &crate::member_dispatch::CheckedDispatchClassifiers<'_>,
) -> Result<MemberAccessBridges, crate::member_dispatch::MissingClassifier> {
    cross_owner_member_calls(
        ir,
        facade,
        contexts,
        jvm_default != JvmDefaultMode::Disable,
        realizations,
        classifiers,
    )
}

/// Find private instance calls whose caller and declaration are different JVM classes, and
/// protected calls physically emitted outside the checked receiver subclass that grants access.
///
/// FIR/common IR retain Kotlin ownership and the selected member identity only. The Java-8 access
/// bridge is a physical realization, so this whole-file reachability walk belongs at the backend
/// boundary and runs once per emission pass, never once per method candidate.
pub(super) fn cross_owner_member_calls(
    ir: &IrFile,
    facade: &str,
    contexts: &[static_accessors::EmissionContext],
    private_interface_bodies_are_members: bool,
    realizations: &crate::property_realizations::PropertyRealizations,
    classifiers: &crate::member_dispatch::CheckedDispatchClassifiers<'_>,
) -> Result<MemberAccessBridges, crate::member_dispatch::MissingClassifier> {
    let exporting = static_accessors::inline_functions_exporting_private_access(ir, contexts);
    let mut private = krusty::fx_hash::HashSet::default();
    let mut private_calls = krusty::fx_hash::HashMap::default();
    let mut protected = krusty::fx_hash::HashMap::default();
    let mut missing = None;
    let mut scan = |owner: &str,
                    caller: Option<krusty::ir::ClassId>,
                    root: krusty::ir::ExprId,
                    export_private: bool| {
        let mut seen = krusty::fx_hash::HashSet::default();
        let mut crossinline = crate::inline_parameters::CrossinlineBodies::default();
        // A protected member is bridged for the callee's own inline body, which is copied into
        // classes of other packages. A `crossinline` literal in an ordinary function moves into an
        // object of the function's own package, which reaches a package-visible member directly.
        let body_exports = export_private;
        let mut stack = vec![(root, export_private)];
        while let Some((expression, export_private)) = stack.pop() {
            if !seen.insert(expression) {
                continue;
            }
            let exports = if body_exports {
                ProtectedExport::InlineBody
            } else if export_private {
                ProtectedExport::CrossinlineLiteral
            } else {
                ProtectedExport::NotExported
            };
            stack.extend(crossinline.children(ir, expression, export_private));
            // Local members carry a `FunId`; sibling-source members carry the exact stable module
            // declaration selected by FIR. Neither path reconstructs identity from owner/name. A
            // call inlined from its callee's compiled body never invokes that member, so it needs
            // no bridge; the body's own private reads export through its class's accessors.
            let (local_target, calls_default) = match ir.expr(expression) {
                _ if ir.compiled_inline_call(expression).is_some() => (None, false),
                IrExpr::MethodCall {
                    class,
                    index,
                    receiver,
                    args,
                    ..
                } => (
                    Some((
                        *class,
                        ir.classes[*class as usize].methods[*index as usize],
                        Some(*receiver),
                    )),
                    args.iter().any(Option::is_none),
                ),
                IrExpr::Call {
                    callee: call_callee,
                    ..
                } if let Callee::Static { owner, .. } = &**call_callee => (
                    ir.jvm_member_targets.get(&expression).map(|&function| {
                        let class = ir.class_id_by_name(*owner);
                        (
                            class.expect("a realized member's owner is in this file"),
                            function,
                            None,
                        )
                    }),
                    false,
                ),
                IrExpr::Call {
                    callee: call_callee,
                    dispatch_receiver: Some(receiver),
                    ..
                } if let Callee::Virtual { owner, .. } = &**call_callee => (
                    ir.jvm_member_targets.get(&expression).map(|&function| {
                        let class = ir.class_id_by_name(*owner);
                        (
                            class.expect("a realized member's owner is in this file"),
                            function,
                            Some(*receiver),
                        )
                    }),
                    false,
                ),
                IrExpr::PropertyRead {
                    owner,
                    receiver,
                    operation,
                    ..
                } => (
                    realized_property_accessor(ir, expression, *operation, *owner, *receiver),
                    false,
                ),
                IrExpr::PropertyWrite {
                    owner,
                    receiver,
                    operation,
                    ..
                } => (
                    realized_property_accessor(ir, expression, *operation, *owner, *receiver),
                    false,
                ),
                _ => (None, false),
            };
            if let Some((class, target, receiver)) = local_target {
                let target_class = &ir.classes[class as usize];
                let visibility = ir.method_visibility(target);
                let crosses_owner = target_class.fq_name() != owner;
                // A non-private inline function's own body is copied into other classes, so a
                // private method of this same class still needs a public accessor.
                let export_same_owner =
                    export_private && !crosses_owner && !ir.lifted_functions.contains_key(&target);
                if !calls_default
                    && (crosses_owner || export_same_owner)
                    && (private_interface_bodies_are_members || !target_class.is_interface)
                    && visibility.is_private()
                {
                    private.insert(target);
                    private_calls.insert(expression, (class, target));
                }
                if visibility == krusty::types::Visibility::Protected {
                    let receiver_owner = receiver
                        .and_then(|receiver| ir.logical_type(receiver))
                        .and_then(krusty::types::Ty::kotlin_class_internal);
                    // Prefer the checked receiver classifier. Generic member selection may have
                    // already coerced that receiver to the declaring superclass; in that case the
                    // semantic containment edge identifies the enclosing source subclass. Walking
                    // `nested_owner` follows typed name-tree identity, never rendered JVM `$` text.
                    let bridge_owner = receiver_owner
                        .filter(|receiver| {
                            *receiver != target_class.fq_name_id()
                                && ir.class_id_by_name(*receiver).is_some()
                        })
                        .or_else(|| {
                            std::iter::successors(
                                ir.expression_owners.get(&expression).copied(),
                                |enclosing| enclosing.nested_owner(),
                            )
                            .find(|enclosing| {
                                !enclosing.matches(owner)
                                    && ir.class_id_by_name(*enclosing).is_some()
                            })
                        });
                    let bridge_owner = bridge_owner
                        .filter(|bridge_owner| {
                            !bridge_owner.matches(owner)
                                && bridge_owner.namespace() != target_class.fq_name_id().namespace()
                        })
                        .or_else(|| {
                            exported_protected_bridge_owner(
                                ir,
                                caller,
                                exports,
                                target_class.fq_name_id(),
                            )
                        });
                    if let Some(bridge_owner) = bridge_owner {
                        let function = &ir.functions[target as usize];
                        let target_parameters = jvm_function_params(ir, target);
                        let bridge_parameters = ir
                            .module_member_accesses
                            .get(&expression)
                            .map(|access| match access {
                                krusty::ir::IrModuleMemberAccess::Callable {
                                    selected_parameters,
                                    ..
                                } => selected_parameters
                                    .iter()
                                    .map(jvm_declared_ty)
                                    .collect::<Vec<_>>(),
                                krusty::ir::IrModuleMemberAccess::Property {
                                    selected_parameters,
                                    ..
                                } => selected_parameters
                                    .iter()
                                    .map(jvm_declared_ty)
                                    .collect::<Vec<_>>(),
                            })
                            .unwrap_or_else(|| target_parameters.clone());
                        let parameter_names =
                            crate::parameter_names::function_locals(ir, target, &bridge_parameters)
                                .expect(
                                    "an access bridge target carries exact parameter identities",
                                );
                        let varargs = super::method_access::varargs_access(ir, target);
                        protected.insert(
                            expression,
                            ProtectedMemberAccessBridge {
                                owner: bridge_owner,
                                name: function.name.clone(),
                                target_parameters,
                                bridge_parameters,
                                result: jvm_declared_ty(&function.ret),
                                parameter_names,
                                field: None,
                                backing_field: None,
                                varargs,
                            },
                        );
                    }
                }
            }
            if let Some(krusty::ir::IrModuleMemberAccess::Callable {
                target,
                selected_parameters,
            }) = ir.module_member_accesses.get(&expression)
            {
                krusty::trace_compiler!(
                    "emit",
                    "module member access expression={expression} target={target:?} physical_owner={owner} local={}",
                    local_target.is_some()
                );
                if local_target.is_none() {
                    let Some(callable) = ir.referenced_module_callables.get(target) else {
                        continue;
                    };
                    let Some(target_owner) = callable.owner else {
                        continue;
                    };
                    krusty::trace_compiler!(
                        "emit",
                        "module member declaration expression={expression} owner={} visibility={:?}",
                        target_owner,
                        callable.visibility
                    );
                    let (name, target_parameters, result, receiver) = match ir.expr(expression) {
                        IrExpr::Call {
                            callee: call_callee,
                            dispatch_receiver: Some(receiver),
                            ..
                        } if let Callee::Virtual {
                            name,
                            params: Some((parameters, result)),
                            ..
                        } = &**call_callee =>
                        {
                            (
                                name.clone(),
                                parameters.iter().map(jvm_declared_ty).collect(),
                                jvm_declared_ty(result),
                                Some(*receiver),
                            )
                        }
                        _ => {
                            continue;
                        }
                    };
                    if callable.visibility == krusty::types::Visibility::Protected {
                        if let Some(bridge_owner) =
                            protected_bridge_owner(ir, expression, receiver, owner, target_owner)
                                .or_else(|| {
                                    exported_protected_bridge_owner(
                                        ir,
                                        caller,
                                        exports,
                                        target_owner,
                                    )
                                })
                        {
                            krusty::trace_compiler!(
                                "emit",
                                "protected member bridge expression={expression} owner={} target_owner={}",
                                bridge_owner,
                                target_owner
                            );
                            protected.insert(
                                expression,
                                ProtectedMemberAccessBridge {
                                    owner: bridge_owner,
                                    name,
                                    target_parameters,
                                    bridge_parameters: selected_parameters
                                        .iter()
                                        .map(jvm_declared_ty)
                                        .collect(),
                                    result,
                                    parameter_names: callable
                                        .parameter_identities
                                        .iter()
                                        .map(|identity| identity.source_name.clone())
                                        .collect(),
                                    field: None,
                                    backing_field: None,
                                    varargs: 0,
                                },
                            );
                        }
                    }
                }
            }
            if let Some(krusty::ir::IrModuleMemberAccess::Property {
                target,
                write,
                selected_parameters,
            }) = ir.module_member_accesses.get(&expression)
            {
                let Some(property) = ir.referenced_module_properties.get(target) else {
                    continue;
                };
                let Some(target_owner) = property.owner else {
                    continue;
                };
                let visibility = if *write {
                    property.setter_visibility
                } else {
                    property.visibility
                };
                if visibility == krusty::types::Visibility::Protected {
                    let (name, result, receiver) = match ir.expr(expression) {
                        IrExpr::Call {
                            callee: call_callee,
                            dispatch_receiver: Some(receiver),
                            ..
                        } if let Callee::Virtual { name, .. } = &**call_callee => (
                            name.clone(),
                            if *write { Ty::Unit } else { property.ty },
                            Some(*receiver),
                        ),
                        IrExpr::PropertyRead { receiver, .. } => (
                            krusty::names::property_getter_name(&property.name),
                            property.ty,
                            *receiver,
                        ),
                        IrExpr::PropertyWrite { receiver, .. } => (
                            krusty::names::property_setter_name(&property.name),
                            Ty::Unit,
                            *receiver,
                        ),
                        _ => {
                            continue;
                        }
                    };
                    if let Some(bridge_owner) =
                        protected_bridge_owner(ir, expression, receiver, owner, target_owner)
                            .or_else(|| {
                                exported_protected_bridge_owner(ir, caller, exports, target_owner)
                            })
                    {
                        let mut target_parameters = property.context_parameters.clone();
                        if let Some(extension) = property.extension_receiver {
                            target_parameters.push(extension);
                        }
                        if *write {
                            target_parameters.push(property.ty);
                        }
                        let parameter_names =
                            protected_property_parameter_names(property, *write, &name);
                        // A `@JvmField` property has no accessor: kotlinc's bridge reads or writes
                        // the field itself and is named after the accessor with a `$p` suffix.
                        let field = crate::module_calls::instance_jvm_field_owner(property)
                            .map(|_| property.name.clone());
                        let name = match field {
                            Some(_) => format!("{name}$p"),
                            None => name,
                        };
                        protected.insert(
                            expression,
                            ProtectedMemberAccessBridge {
                                owner: bridge_owner,
                                field,
                                name,
                                target_parameters: target_parameters
                                    .iter()
                                    .map(jvm_declared_ty)
                                    .collect(),
                                bridge_parameters: selected_parameters
                                    .iter()
                                    .map(jvm_declared_ty)
                                    .collect(),
                                result: jvm_declared_ty(&result),
                                parameter_names,
                                backing_field: None,
                                varargs: 0,
                            },
                        );
                    }
                }
            }
            if let std::collections::hash_map::Entry::Vacant(vacant) = protected.entry(expression) {
                if let Some(bridge) =
                    exported_source_property_bridge(ir, realizations, expression, caller, exports)
                {
                    vacant.insert(bridge);
                }
            }
            if let std::collections::hash_map::Entry::Vacant(e) = protected.entry(expression) {
                if let Some(dependency) =
                    ir.jvm_protected_dependency_calls.get(&expression).cloned()
                {
                    if let IrExpr::Call {
                        callee: call_callee,
                        dispatch_receiver: Some(_),
                        ..
                    } = ir.expr(expression)
                    {
                        if let Callee::Virtual { .. } = &**call_callee {
                            // A dependency member's protected accessor belongs to the lexical source
                            // subclass. The receiver's realized JVM type may be the dependency owner,
                            // and expression-owner spellings may name the anonymous caller; neither is
                            // an alternate source of subclass identity.
                            let bridge_owner = caller.and_then(|caller| {
                                enclosing_protected_subclass(
                                    ir,
                                    classifiers,
                                    caller,
                                    dependency.owner,
                                )
                                .unwrap_or_else(|unknown| {
                                    missing = Some(unknown);
                                    None
                                })
                            });
                            if let Some(bridge_owner) = bridge_owner {
                                krusty::trace_compiler!(
                                "emit",
                                "protected dependency bridge expression={expression} owner={} target_owner={}",
                                bridge_owner,
                                dependency.owner
                            );
                                let parameters = dependency
                                    .parameters
                                    .iter()
                                    .map(jvm_declared_ty)
                                    .collect::<Vec<_>>();
                                e.insert(ProtectedMemberAccessBridge {
                                    owner: bridge_owner,
                                    name: dependency.name,
                                    target_parameters: parameters.clone(),
                                    bridge_parameters: parameters,
                                    result: jvm_declared_ty(&dependency.result),
                                    parameter_names: dependency.parameter_names.into_vec(),
                                    field: None,
                                    backing_field: None,
                                    varargs: 0,
                                });
                            }
                        }
                    }
                }
            }
        }
    };

    for context in contexts {
        let owner = context.owner.internal_name(facade);
        for &root in &context.roots {
            scan(
                &owner,
                context.class.map(|class| class as krusty::ir::ClassId),
                root,
                static_accessors::body_exports_private_access(ir, &exporting, root),
            );
        }
    }
    match missing {
        Some(unknown) => Err(unknown),
        None => Ok(MemberAccessBridges {
            private,
            private_calls,
            protected,
        }),
    }
}

/// Emit protected-member accessor `bridge` into its owner `owner`'s class: load `$this` and each
/// parameter, adapt each to the member's own descriptor, and call the member on `$this`.
pub(super) fn emit_protected_member_access_bridge(
    bridge: &ProtectedMemberAccessBridge,
    owner: &str,
    cw: &mut ClassWriter,
    line: u32,
) {
    let target_descriptor = method_descriptor(&bridge.target_parameters, bridge.result);
    let mut bridge_parameters = Vec::with_capacity(bridge.bridge_parameters.len() + 1);
    bridge_parameters.push(Ty::obj_name(bridge.owner));
    bridge_parameters.extend(bridge.bridge_parameters.iter().copied());
    let bridge_descriptor = method_descriptor(&bridge_parameters, bridge.result);
    let bridge_name = format!("access${}", bridge.name);
    if cw.declares_method(&bridge_name, &bridge_descriptor) {
        return;
    }
    // A method's name and descriptor join the pool as it is visited, before its body.
    cw.reserve_method_name(&bridge_name);
    cw.reserve_descriptor(&bridge_descriptor);
    let mut code = CodeBuilder::new(
        bridge_parameters
            .iter()
            .map(|parameter| slot_words(*parameter))
            .sum(),
    );
    if let Some(field) = &bridge.field {
        emit_protected_field_access(bridge, field, owner, cw, line, code);
        set_protected_bridge_locals(bridge, owner, &bridge_name, &bridge_descriptor, cw);
        return;
    }
    if let Some(field) = &bridge.backing_field {
        emit_protected_field_access(bridge, field, owner, cw, line, code);
        set_protected_bridge_locals(bridge, owner, &bridge_name, &bridge_descriptor, cw);
        return;
    }
    code.aload(0);
    let mut slot = 1;
    for (&bridge_parameter, &target_parameter) in bridge
        .bridge_parameters
        .iter()
        .zip(&bridge.target_parameters)
    {
        load(bridge_parameter, slot, &mut code);
        slot += slot_words(bridge_parameter);
        if bridge_parameter != target_parameter {
            if bridge_parameter.is_jvm_scalar() && target_parameter.is_reference() {
                box_prim_free(cw, &mut code, bridge_parameter);
            } else if bridge_parameter.is_reference() && target_parameter.is_jvm_scalar() {
                unbox_prim_from(cw, &mut code, bridge_parameter, target_parameter);
            } else if bridge_parameter.is_jvm_scalar() && target_parameter.is_jvm_scalar() {
                emit_num_conv(bridge_parameter, target_parameter, &mut code);
            } else if bridge_parameter.is_reference() && target_parameter.is_reference() {
                let class = cw.class_ref(&krusty::jvm::names::instanceof_internal_name(
                    target_parameter,
                ));
                code.checkcast(class);
            }
        }
    }
    let target = cw.methodref(owner, &bridge.name, &target_descriptor);
    if line != 0 {
        code.mark_line(line);
    }
    let argument_words = bridge
        .target_parameters
        .iter()
        .map(|parameter| slot_words(*parameter) as i32)
        .sum();
    code.invokevirtual(target, argument_words, slot_words(bridge.result) as i32);
    emit_return(bridge.result, &mut code);
    code.ensure_locals(slot);
    code.link();
    cw.add_method(
        0x1019 | bridge.varargs, /* PUBLIC | STATIC | FINAL | SYNTHETIC | VARARGS? */
        &bridge_name,
        &bridge_descriptor,
        &code,
    );
    set_protected_bridge_locals(bridge, owner, &bridge_name, &bridge_descriptor, cw);
}

/// The body of a protected `@JvmField` property's bridge: `$this`'s field, read or written with
/// the bridge's one value parameter.
fn emit_protected_field_access(
    bridge: &ProtectedMemberAccessBridge,
    field: &str,
    owner: &str,
    cw: &mut ClassWriter,
    line: u32,
    mut code: CodeBuilder,
) {
    let (name, descriptor) = bridge.signature();
    if line != 0 {
        code.mark_line(line);
    }
    code.aload(0);
    let value = match bridge.bridge_parameters.as_slice() {
        [] => None,
        [value] => Some(*value),
        _ => unreachable!("a field bridge takes at most the written value"),
    };
    let slot_ty = value.unwrap_or(bridge.result);
    let field_ref = cw.fieldref(owner, field, &type_descriptor(slot_ty));
    let slot = match value {
        Some(value) => {
            load(value, 1, &mut code);
            code.putfield(field_ref, slot_words(value) as i32);
            1 + slot_words(value)
        }
        None => {
            code.getfield(field_ref, slot_words(bridge.result) as i32);
            1
        }
    };
    emit_return(bridge.result, &mut code);
    code.ensure_locals(slot);
    code.link();
    cw.add_method(
        0x1019, /* PUBLIC | STATIC | FINAL | SYNTHETIC */
        &name,
        &descriptor,
        &code,
    );
}

fn set_protected_bridge_locals(
    bridge: &ProtectedMemberAccessBridge,
    owner: &str,
    name: &str,
    descriptor: &str,
    cw: &mut ClassWriter,
) {
    let mut locals = vec![("$this".to_string(), format!("L{owner};"), 0)];
    let mut slot = 1u16;
    for (source_name, &parameter) in bridge.parameter_names.iter().zip(&bridge.bridge_parameters) {
        if let Some(source_name) = source_name {
            locals.push((source_name.clone(), local_variable_desc(parameter), slot));
        }
        slot += slot_words(parameter);
    }
    cw.set_method_debug(name, descriptor, None, &locals);
}

/// Redirect a selected property accessor through its protected bridge when this exact operation's
/// physical owner is outside the checked receiver subclass.
pub(super) fn protected_property_access(
    run: &EmitRun,
    expression: krusty::ir::ExprId,
    access: krusty::jvm::inline::PropertyAccess,
) -> krusty::jvm::inline::PropertyAccess {
    use krusty::jvm::inline::PropertyAccess;
    let Some(bridge) = run
        .protected_member_access_bridges
        .borrow()
        .get(&expression)
        .cloned()
    else {
        return access;
    };
    // An accessor's bridge calls it; a `@JvmField`'s bridge reads or writes the field itself.
    let bridged = match &access {
        PropertyAccess::Accessor {
            is_static: false, ..
        } => bridge.field.is_none(),
        PropertyAccess::Field {
            is_static: false, ..
        } => bridge.field.is_some(),
        PropertyAccess::Accessor { .. }
        | PropertyAccess::Field { .. }
        | PropertyAccess::AccessBridge { .. } => false,
    };
    if !bridged {
        return access;
    }
    let (name, descriptor) = bridge.signature();
    PropertyAccess::AccessBridge {
        owner: bridge.owner,
        name,
        descriptor,
        takes_receiver: true,
        inline_uninitialized_guard: None,
    }
}

/// The getter or setter recorded for this property operation.
///
/// The record is the declaration's function, attached when the operation is realized or when a
/// companion initializer moves onto another class. A missing record stays missing: the accessor
/// is not chosen by scanning the owner's properties for the source spelling.
fn realized_property_accessor(
    ir: &IrFile,
    expression: krusty::ir::ExprId,
    operation: Option<u32>,
    owner: krusty::types::TypeName,
    receiver: Option<krusty::ir::ExprId>,
) -> Option<(krusty::ir::ClassId, u32, Option<krusty::ir::ExprId>)> {
    let function = ir
        .jvm_member_targets
        .get(&operation.unwrap_or(expression))
        .copied()?;
    let class = ir.class_id_by_name(owner)?;
    Some((class, function, receiver))
}

/// How another class reaches a private accessor through `access$<name>`: a static value-class
/// `-impl` bridge takes the same carrier, and an instance accessor's takes the owner.
pub(super) fn private_member_accessor_access(
    ir: &IrFile,
    getter: u32,
    owner: TypeName,
) -> krusty::jvm::inline::PropertyAccess {
    use krusty::jvm::inline::PropertyAccess;
    let function = &ir.functions[getter as usize];
    let parameters = jvm_function_params(ir, getter);
    let result = jvm_declared_ty(&function.ret);
    let name = format!("access${}", function.name);
    if function.is_static {
        return PropertyAccess::Accessor {
            is_private: false,
            owner,
            name,
            descriptor: method_descriptor(&parameters, result),
            is_static: true,
            is_interface: false,
            static_receiver: (function.dispatch_receiver == Some(owner))
                .then(|| parameters.first().copied())
                .flatten(),
        };
    }
    let mut bridge_parameters = vec![Ty::obj_name(owner)];
    bridge_parameters.extend(parameters);
    PropertyAccess::AccessBridge {
        owner,
        name,
        descriptor: method_descriptor(&bridge_parameters, result),
        takes_receiver: true,
        inline_uninitialized_guard: None,
    }
}

/// A private declaration referenced from another file of this module. Its only legal cross-file
/// use is the body of a non-private `inline` function, which the caller expands into its own class.
pub(super) fn private_module_callable(
    ir: &IrFile,
    target: Option<krusty::fir::CallableId>,
) -> bool {
    target.is_some_and(|target| {
        ir.referenced_module_callables
            .get(&target)
            .is_some_and(|callable| callable.visibility.is_private())
    })
}

/// An already-selected member call: a protected or private access bridge, a same-owner private
/// accessor, or the ordinary interface or class invocation.
pub(super) struct SelectedMemberCall<'a> {
    pub(super) expression: krusty::ir::ExprId,
    pub(super) owner_identity: TypeName,
    pub(super) owner: &'a str,
    pub(super) name: &'a str,
    pub(super) descriptor: &'a str,
    pub(super) parameters: &'a [Ty],
    pub(super) result: Ty,
    pub(super) interface_owner: bool,
    pub(super) argument_words: i32,
    pub(super) protected: Option<&'a ProtectedMemberAccessBridge>,
    /// The caller is a non-private `inline` function, so a same-class private member goes through
    /// its accessor: the copied body must not name the private method.
    pub(super) export_private_calls: bool,
}

/// The physical invocation shape the selected declaration needs.
///
/// Only [`MemberInvocation::Virtual`] dispatches on the call-site spelling, so only it may carry a
/// call-site retarget (the special-builtin rename): every other shape names something derived from
/// the DECLARED member — an `access$` bridge or the private accessor itself — and bridge bodies
/// always forward to the declared name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MemberInvocation {
    ProtectedBridge,
    PrivateExtensionBridge,
    DirectPrivateAccessor,
    Virtual,
}

/// Select the [`MemberInvocation`] for an already-resolved member call. No lookup or overload
/// selection happens here: `protected` reports the caller's recorded bridge, and the private
/// shapes read the selected declaration's visibility.
pub(super) fn select_member_invocation(
    ir: &IrFile,
    run: &EmitRun,
    source_owner: Option<StaticOwner>,
    expression: krusty::ir::ExprId,
    owner_identity: TypeName,
    protected: bool,
    export_private_calls: bool,
) -> MemberInvocation {
    let member_target = ir.jvm_member_targets.get(&expression).copied();
    let private_extension_bridge = member_target.is_some_and(|function| {
        (source_owner != Some(StaticOwner::Class(owner_identity)) || export_private_calls)
            && run
                .private_member_access_bridges
                .borrow()
                .contains(&function)
    });
    let same_owner_private = !private_extension_bridge
        && source_owner == Some(StaticOwner::Class(owner_identity))
        && member_target.is_some_and(|function| ir.method_visibility(function).is_private());
    if protected {
        MemberInvocation::ProtectedBridge
    } else if private_extension_bridge {
        MemberInvocation::PrivateExtensionBridge
    } else if same_owner_private {
        MemberInvocation::DirectPrivateAccessor
    } else {
        MemberInvocation::Virtual
    }
}

/// Emit [`SelectedMemberCall`]. The exact selected declaration determines whether the physical
/// invocation goes through its access bridge; descriptors and owners are built here too.
pub(super) fn emit_selected_member_call(
    ir: &IrFile,
    run: &EmitRun,
    source_owner: Option<StaticOwner>,
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    call: &SelectedMemberCall<'_>,
) -> Option<u16> {
    match select_member_invocation(
        ir,
        run,
        source_owner,
        call.expression,
        call.owner_identity,
        call.protected.is_some(),
        call.export_private_calls,
    ) {
        MemberInvocation::ProtectedBridge => {
            emit_protected_member_invocation(
                cw,
                code,
                call.protected
                    .expect("a protected-bridge invocation carries its bridge"),
                call,
            );
            None
        }
        MemberInvocation::PrivateExtensionBridge => {
            emit_private_member_extension_call(cw, code, call);
            None
        }
        MemberInvocation::DirectPrivateAccessor => {
            Some(emit_direct_private_accessor_call(cw, code, call))
        }
        MemberInvocation::Virtual if call.interface_owner => {
            let method = cw.interface_methodref(call.owner, call.name, call.descriptor);
            code.invokeinterface(
                method,
                call.argument_words,
                physical_call_result_words(call.result),
            );
            Some(method)
        }
        MemberInvocation::Virtual => {
            let method = cw.methodref(call.owner, call.name, call.descriptor);
            code.invokevirtual(
                method,
                call.argument_words,
                physical_call_result_words(call.result),
            );
            Some(method)
        }
    }
}

fn emit_protected_member_invocation(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    bridge: &ProtectedMemberAccessBridge,
    call: &SelectedMemberCall<'_>,
) {
    let mut bridge_parameters = Vec::with_capacity(bridge.bridge_parameters.len() + 1);
    bridge_parameters.push(Ty::obj_name(bridge.owner));
    bridge_parameters.extend(bridge.bridge_parameters.iter().copied());
    let bridge_descriptor = method_descriptor(&bridge_parameters, call.result);
    let bridge_name = format!("access${}", call.name);
    let method = cw.methodref(&bridge.owner.render(), &bridge_name, &bridge_descriptor);
    code.invokestatic(
        method,
        call.argument_words + 1,
        physical_call_result_words(call.result),
    );
}

/// `invokespecial` of a private accessor from its declaring class.
fn emit_direct_private_accessor_call(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    call: &SelectedMemberCall<'_>,
) -> u16 {
    let method = if call.interface_owner {
        cw.interface_methodref(call.owner, call.name, call.descriptor)
    } else {
        cw.methodref(call.owner, call.name, call.descriptor)
    };
    code.invokespecial(
        method,
        call.argument_words,
        physical_call_result_words(call.result),
    );
    method
}

/// `invokestatic access$<name>(Owner, …)` for a private member reached from another class.
///
/// An interface owner is an `InterfaceMethodref`; a class owner is a `Methodref`. The bridge method
/// itself, including its `invokespecial` of the accessor, is emitted with the other access bridges.
pub(super) fn emit_private_member_extension_call(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    call: &SelectedMemberCall<'_>,
) {
    let mut bridge_parameters = Vec::with_capacity(call.parameters.len() + 1);
    bridge_parameters.push(Ty::obj(call.owner));
    bridge_parameters.extend(call.parameters.iter().copied());
    let descriptor = method_descriptor(&bridge_parameters, call.result);
    let name = format!("access${}", call.name);
    let method = if call.interface_owner {
        cw.interface_methodref(call.owner, &name, &descriptor)
    } else {
        cw.methodref(call.owner, &name, &descriptor)
    };
    code.invokestatic(
        method,
        call.argument_words + 1,
        physical_call_result_words(call.result),
    );
}

/// Emit the Java-8 realization of a Kotlin private member used by a lexically related class.
/// The bridge takes the semantic dispatch receiver as its leading static operand, then forwards to
/// the already-selected declaration. No lookup or overload selection occurs here.
pub(super) fn emit_private_member_access_bridge(
    ir: &IrFile,
    fid: u32,
    owner: &str,
    cw: &mut ClassWriter,
    owner_is_interface: bool,
    line: u32,
) {
    let function = &ir.functions[fid as usize];
    debug_assert!(!function.is_static);
    let parameters = jvm_function_params(ir, fid);
    let result = jvm_declared_ty(&function.ret);
    let target_descriptor = method_descriptor(&parameters, result);
    let mut bridge_parameters = Vec::with_capacity(parameters.len() + 1);
    bridge_parameters.push(Ty::obj(owner));
    bridge_parameters.extend(parameters.iter().copied());
    let bridge_descriptor = method_descriptor(&bridge_parameters, result);
    let bridge_name = format!("access${}", function.name);
    // kotlinc visits a method's name and descriptor before its body.
    cw.reserve_method_name(&bridge_name);
    cw.reserve_descriptor(&bridge_descriptor);
    let mut code = CodeBuilder::new(
        bridge_parameters
            .iter()
            .map(|parameter| slot_words(*parameter))
            .sum(),
    );
    // kotlinc's bridge to a suspend member is itself a suspend call, whose line starts with its
    // receiver; an ordinary bridge's line marks the call.
    let suspend = ir.suspend_funs.contains(&fid);
    if suspend && line != 0 {
        code.mark_line(line);
    }
    code.aload(0);
    let mut slot = 1;
    for parameter in &parameters {
        load(*parameter, slot, &mut code);
        slot += slot_words(*parameter);
    }
    let target = if owner_is_interface {
        cw.interface_methodref(owner, &function.name, &target_descriptor)
    } else {
        cw.methodref(owner, &function.name, &target_descriptor)
    };
    let argument_words = parameters
        .iter()
        .map(|parameter| slot_words(*parameter) as i32)
        .sum();
    if !suspend && line != 0 {
        code.mark_line(line);
    }
    code.invokespecial(target, argument_words, slot_words(result) as i32);
    emit_return(result, &mut code);
    code.ensure_locals(slot);
    code.link();
    let base_flags = if owner_is_interface {
        0x1009 // PUBLIC | STATIC | SYNTHETIC (FINAL is illegal on an interface method)
    } else {
        0x1019 // PUBLIC | STATIC | FINAL | SYNTHETIC
    };
    cw.add_method(
        base_flags | super::method_access::varargs_access(ir, fid),
        &bridge_name,
        &bridge_descriptor,
        &code,
    );
    set_bridge_locals(
        ir,
        fid,
        Some(owner),
        &parameters,
        &bridge_name,
        &bridge_descriptor,
        cw,
    );
}
