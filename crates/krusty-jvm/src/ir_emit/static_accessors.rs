//! kotlinc's synthetic accessors for PRIVATE static declarations used from another JVM class.
//!
//! A private top-level function or property is a static member of its file facade, and a private
//! `companion { … }` block member one of the class that declared the block: its static placement.
//! Kotlin lets any code of the file use it, while a JVM class may not reach another class's private
//! member. kotlinc's `SyntheticAccessorLowering` therefore gives the static owner one `public static
//! final synthetic` forwarder per target — `access$<name>` for a function, `access$get<X>$p` and
//! `access$set<X>$p` for a property's field — and every use from another class calls it instead.
//! A nested class, a callable-reference carrier and a lambda class are all such other classes.
//! A private member property's field is reached the same way. A class declares
//! `access$get<X>$p(<owner>)` and `access$set<X>$p(<owner>, value)` for the uses that need them.
//! A named object's backing field is itself static, so its bridge is `access$get<X>$p()` /
//! `access$set<X>$p(value)` and reads or writes that field with `getstatic` / `putstatic`. A
//! `field` use inside a declared accessor is that same field access when it is lowered into
//! another class: the accessor reads or writes the field and does not call the accessor that
//! contains the use. A declared accessor stays an instance method, and its bridge still takes
//! the object.
//!
//! The owner appends its accessors after every declared and lifted member, ahead of `<clinit>`, in
//! the order the file first uses them. [`plan`] finds those uses once per emission pass; each use
//! site routes itself through [`routes_through_accessor`], the same rule the plan applies. Owners
//! are [`StaticOwner`] identities throughout; an interface owner's accessors are not `final` and
//! are named by `InterfaceMethodref`s.

mod outer_instance_accessor;
#[cfg(test)]
mod tests;

use super::access_bridges::ProtectedMemberAccessBridge;
use super::*;
use crate::private_static_access::{
    bridged_getter_read, bridged_setter, declared_backing_getter, declared_backing_setter,
    member_property_accessor_name, StaticOwner,
};
use krusty::fx_hash::{HashMap, HashSet};
use std::cell::RefCell;

/// One synthetic accessor a static owner declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum StaticAccessor {
    /// `access$<name>`, forwarding to a private static function.
    Function(u32),
    /// `access$<name>$default`, forwarding to a private declaration's `$default` bridge.
    DefaultBridge(u32),
    /// `access$get<X>$p`, reading static storage `index`.
    Getter(u32),
    /// `access$set<X>$p`, writing static storage `index`.
    Setter(u32),
    /// `access$<name>(<receiver>, …)`, calling a protected member of a class in another package:
    /// an index into the plan's protected accessors.
    Protected(u32),
    /// `access$get<X>(<owner>)`, calling the private source-declared getter of member property
    /// `property` of class `class`.
    MemberGetter { class: u32, property: u32 },
    /// `access$set<X>(<owner>, value)`, calling the private source-declared setter of member
    /// property `property` of `class`.
    MemberSetter { class: u32, property: u32 },
    /// `access$get<X>$p(<owner>)` that reads the backing field, including when the property
    /// declares a getter. A [`Self::MemberGetter`] of that property calls the getter instead.
    FieldGetter { class: u32, property: u32 },
    /// `access$set<X>$p(<owner>, value)` that writes the backing field, including when the
    /// property declares a setter.
    FieldSetter { class: u32, property: u32 },
    /// `access$<name>(<owner>, …)`, calling private member function `function` of a class for
    /// code emitted in another class.
    PrivateMember(u32),
    /// `<init>(…, DefaultConstructorMarker)`, calling private constructor `ordinal` of `class` for
    /// code in another class.
    Constructor { class: u32, ordinal: u32 },
    /// `access$get<X>$cp`, reading hoisted companion field `index` on the outer class that holds it.
    HoistedGetter(u32),
    /// `access$set<X>$cp`, writing hoisted companion field `index`.
    HoistedSetter(u32),
    /// `access$get<Companion>$p()` (or `…$p$s<hash>()` on a class other than `holder`), reading
    /// `holder`'s `Companion` field that holds singleton `companion`.
    CompanionInstance {
        companion: TypeName,
        holder: TypeName,
    },
    /// `access$getThis$0$p(<inner>)`, reading inner class `inner`'s outer instance of class
    /// `outer` for a body a caller may splice into another class.
    OuterInstance { inner: TypeName, outer: TypeName },
}

/// Every static owner's accessors, in first-use order.
#[derive(Clone, Default)]
pub(super) struct StaticAccessorPlan {
    by_owner: HashMap<StaticOwner, Vec<StaticAccessor>>,
    companion_initializer_bridges: HashSet<(StaticOwner, StaticAccessor)>,
    protected: Vec<ProtectedMemberAccessBridge>,
    /// The field each planned companion accessor reads, by (holder, companion), as the holder's
    /// classifier record declares it.
    companion_fields: HashMap<(TypeName, TypeName), Box<str>>,
    /// Inline functions whose private reads and calls are published through accessors.
    exporting_private_access: HashSet<u32>,
    /// Top-level `lateinit` statics whose `isInitialized` some class other than the facade probes.
    foreign_initialization_probes: HashSet<u32>,
}

impl StaticAccessorPlan {
    /// The plan without the forwarders to functions `elision` writes no method for: a function
    /// with no method of its own has nothing to forward to, such as the continuation of a suspend
    /// lambda every inline call places, which re-enters a method that is never written.
    fn select(
        &self,
        ir: &IrFile,
        elision: super::lambda_implementation_placement::LambdaElision,
    ) -> Self {
        let kept = |accessor: &StaticAccessor| match *accessor {
            StaticAccessor::Function(function) => !elision.elides(ir, function),
            _ => true,
        };
        Self {
            by_owner: self
                .by_owner
                .iter()
                .map(|(&owner, accessors)| {
                    (
                        owner,
                        accessors.iter().copied().filter(|a| kept(a)).collect(),
                    )
                })
                .collect(),
            companion_initializer_bridges: self
                .companion_initializer_bridges
                .iter()
                .filter(|(_, accessor)| kept(accessor))
                .copied()
                .collect(),
            ..self.clone()
        }
    }

    fn accessors_of(&self, owner: StaticOwner) -> &[StaticAccessor] {
        self.by_owner.get(&owner).map_or(&[], Vec::as_slice)
    }

    /// Whether `owner` declares `accessor`, so a use site may call it.
    pub(super) fn declares(&self, owner: StaticOwner, accessor: StaticAccessor) -> bool {
        self.accessors_of(owner).contains(&accessor)
    }

    /// Whether emitting `function` must route private access through public accessors.
    pub(super) fn exports_private_access(&self, function: u32) -> bool {
        self.exporting_private_access.contains(&function)
    }

    /// Whether a class other than the facade probes top-level `lateinit` static `index` with
    /// `isInitialized`. kotlinc then emits that property's default getter without its guard.
    pub(super) fn probed_from_another_class(&self, index: u32) -> bool {
        self.foreign_initialization_probes.contains(&index)
    }
}

/// A method the bytecode splicer copies must call public accessors for private callees and
/// private properties. That is every non-private inline function, and every private inline
/// function such a function expands.
pub(super) fn method_exports_private_calls(
    ir: &IrFile,
    plan: &StaticAccessorPlan,
    fid: u32,
) -> bool {
    (ir.inline_fns.contains(&fid) && !ir.method_visibility(fid).is_private())
        || plan.exports_private_access(fid)
}

/// A JVM class whose code this file emits, with the IR roots of that code.
pub(super) struct EmissionContext {
    pub(super) owner: StaticOwner,
    /// The source class represented by this context, if it has an IR declaration.
    pub(super) class: Option<usize>,
    pub(super) roots: Vec<krusty::ir::ExprId>,
    /// The roots among `roots` that run in the class's primary constructor: its initializer
    /// blocks, property initializers and superclass arguments.
    pub(super) initializer_roots: Vec<krusty::ir::ExprId>,
}

/// The code of each class the file emits, the facade's first. `class_member_fids` are the
/// functions some class lists as its methods; every other receiverless body is the facade's.
pub(super) fn emission_contexts(
    ir: &IrFile,
    class_member_fids: &HashSet<u32>,
) -> Vec<EmissionContext> {
    let facade_roots = ir
        .functions
        .iter()
        .enumerate()
        .filter(|(fid, function)| {
            !class_member_fids.contains(&(*fid as u32)) && function.dispatch_receiver.is_none()
        })
        .filter_map(|(_, function)| function.body)
        .chain(
            ir.functions
                .iter()
                .enumerate()
                .filter(|(fid, function)| {
                    !class_member_fids.contains(&(*fid as u32))
                        && function.dispatch_receiver.is_none()
                })
                .flat_map(|(fid, _)| default_expression_roots(ir, fid as u32)),
        )
        .chain(
            ir.statics
                .iter()
                .filter(|property| property.owner.is_none())
                .filter_map(|property| property.init),
        )
        .collect();
    let mut contexts = vec![EmissionContext {
        owner: StaticOwner::Facade,
        class: None,
        roots: facade_roots,
        initializer_roots: Vec::new(),
    }];
    for (index, class) in ir.classes.iter().enumerate() {
        let mut roots = class
            .methods
            .iter()
            .filter_map(|fid| {
                ir.functions
                    .get(*fid as usize)
                    .and_then(|function| function.body)
            })
            .collect::<Vec<_>>();
        for fid in &class.methods {
            if let Some(defaults) = ir
                .facts(*fid)
                .params
                .as_ref()
                .and_then(|parameters| parameters.defaults.as_ref())
            {
                roots.extend(defaults.iter().flatten().copied());
            }
        }
        // The primary constructor's defaults run in this class's `$default` stub.
        roots.extend(
            ir.class_ctor_defaults_name(class.fq_name)
                .into_iter()
                .flatten()
                .flatten()
                .copied(),
        );
        roots.extend(class.init_body);
        roots.extend(ir.companion_clinit_body(class.fq_name));
        roots.extend(class.super_arg_prelude.iter().copied());
        roots.extend(class.super_args.iter().copied());
        let unhoisted_property_initializers = class
            .properties
            .iter()
            .enumerate()
            .filter(|&(property_index, _)| {
                let property_index = property_index as u32;
                ir.jvm_companion_property_static(class.fq_name, property_index)
                    .is_none()
                    && ir
                        .jvm_companion_delegate_static(class.fq_name, property_index)
                        .is_none()
            })
            .filter_map(|(_, property)| property.initializer);
        roots.extend(unhoisted_property_initializers.clone());
        let initializer_roots = class
            .init_body
            .into_iter()
            .chain(class.super_arg_prelude.iter().copied())
            .chain(class.super_args.iter().copied())
            .chain(unhoisted_property_initializers)
            // Without a primary constructor the initializers run in each secondary constructor,
            // which keeps its declaration position among the members.
            .filter(|_| class.has_primary_ctor)
            .collect::<Vec<_>>();
        for constructor in &class.secondary_ctors {
            roots.extend(constructor.body);
            roots.extend(constructor.defaults.iter().flatten().copied());
            roots.extend(constructor.delegate_prelude.iter().copied());
            roots.extend(constructor.delegate_args.iter().copied());
        }
        for entry in &class.enum_entries {
            roots.extend(entry.args.iter().copied());
        }
        roots.extend(
            ir.statics
                .iter()
                .enumerate()
                .filter(|&(index, property)| {
                    property.owner == Some(class.fq_name)
                        && !super::companion_blocks::in_interface_storage_class(ir, index as u32)
                })
                .filter_map(|(_, property)| property.init),
        );
        contexts.push(EmissionContext {
            owner: StaticOwner::Class(class.fq_name),
            class: Some(index),
            roots,
            initializer_roots,
        });
        if class.is_interface {
            contexts.extend(
                super::companion_blocks::interface_storage_initializer_contexts(ir, class).map(
                    |(owner, roots)| EmissionContext {
                        owner,
                        class: None,
                        roots,
                        initializer_roots: Vec::new(),
                    },
                ),
            );
        }
    }
    contexts
}

/// The local or anonymous classes constructed inside the body of a lambda that is not inlined, at
/// any depth: the lambda becomes a method kotlinc lifts into its class, and its synthetic-accessor
/// lowering visits what the body declares there. A member class the body only constructs stays
/// where its declaration is.
fn classes_declared_in_lifted_lambdas(ir: &IrFile) -> HashSet<TypeName> {
    let mut classes = HashSet::default();
    for expression in &ir.exprs {
        let krusty::ir::IrExpr::Lambda { impl_fn, .. } = expression else {
            continue;
        };
        if ir.facts(*impl_fn).inlined_by_callee {
            continue;
        }
        let Some(body) = ir.functions[*impl_fn as usize].body else {
            continue;
        };
        let mut pending = vec![body];
        while let Some(current) = pending.pop() {
            let declared = match ir.expr(current) {
                krusty::ir::IrExpr::New { internal, .. } => Some(*internal),
                krusty::ir::IrExpr::StaticInstance { owner, .. } => {
                    Some(ir.classes[*owner as usize].fq_name)
                }
                _ => None,
            };
            if let Some(class) = declared.filter(|&class| {
                ir.classes
                    .iter()
                    .any(|c| c.fq_name == class && c.enclosure.is_some())
            }) {
                classes.insert(class);
            }
            krusty::ir::for_each_child(&ir.exprs, current, &mut |child| pending.push(child));
        }
    }
    classes
}

/// Whether a private static field needs its interface or class's bridge from this emitted class.
pub(super) fn routes_through_field_accessor(
    ir: &IrFile,
    storage: crate::private_static_access::BridgedStorage,
    context: Option<StaticOwner>,
    export_private: bool,
) -> bool {
    export_private
        || context.is_none_or(|context| {
            context != storage.owner
                && !super::companion_blocks::in_storage_holder(ir, storage.index, context)
        })
}

/// Whether code reaches a private static `function` through its owner's accessor: another class
/// needs access, and an inline declaration's delegated helper exports the same boundary to copies.
pub(super) fn routes_through_accessor(
    ir: &IrFile,
    helper_access: &crate::local_delegate_accessors::HelperAccess,
    emitted_by_owner: bool,
    function: u32,
) -> bool {
    (!emitted_by_owner || helper_access.requires_accessor(function))
        && ir.method_visibility(function).is_private()
}

/// Inline functions whose bodies are copied into a non-private `inline` function.
///
/// The seed is every non-private inline function, and every private inline function that
/// publishes a `$default` stub. A private inline function also joins the set when one of those
/// bodies calls it or contains a copy of it, directly or through other inline functions. The
/// published bytecode of every function in the set calls `access$` for a private callee and
/// `access$get<X>$p` / `access$set<X>$p` for a private property, including the private inline
/// function's own method: the splicer copies that method, and it copies the non-private
/// `$default` stub. A private inline function whose compiled body another class of the file
/// inlines (a nested class calling its outer class's private inline member) is seeded too, as
/// kotlinc does: that body runs in the calling class. A private inline function that is
/// expanded only into non-inline callers of its own class, and that declares no default, stays
/// out of the set and keeps direct access.
pub(super) fn inline_functions_exporting_private_access(
    ir: &IrFile,
    contexts: &[EmissionContext],
) -> HashSet<u32> {
    let mut exporting = HashSet::default();
    let mut stack = Vec::new();
    for index in 0..ir.functions.len() {
        let function = index as u32;
        if ir.inline_fns.contains(&function)
            && (!ir.method_visibility(function).is_private() || ir.has_param_defaults(function))
        {
            exporting.insert(function);
            stack.push(function);
        }
    }
    for function in compiled_inline_callees_of_other_classes(ir, contexts) {
        if exporting.insert(function) {
            stack.push(function);
        }
    }
    while let Some(function) = stack.pop() {
        let Some(body) = ir.functions[function as usize].body else {
            continue;
        };
        for callee in inline_template_dependencies(ir, body) {
            if ir.inline_fns.contains(&callee) && exporting.insert(callee) {
                stack.push(callee);
            }
        }
    }
    exporting
}

/// The inline functions of this file whose body some other JVM class of the file inlines: a call
/// recorded as inlined from a compiled body, or an expansion copied from the declaration, in a
/// context whose owner is not the context declaring the callee.
fn compiled_inline_callees_of_other_classes(
    ir: &IrFile,
    contexts: &[EmissionContext],
) -> HashSet<u32> {
    let declaring_owner = |function: u32| {
        let body = ir.functions.get(function as usize)?.body?;
        contexts
            .iter()
            .find(|context| context.roots.contains(&body))
            .map(|context| context.owner)
    };
    let mut callees = HashSet::default();
    for context in contexts {
        let mut stack = context.roots.clone();
        let mut seen = HashSet::default();
        while let Some(expression) = stack.pop() {
            if !seen.insert(expression) {
                continue;
            }
            if let Some(callee) = ir.compiled_inline_call(expression) {
                if declaring_owner(callee).is_some_and(|owner| owner != context.owner) {
                    callees.insert(callee);
                }
            }
            // A same-module expansion copies the declaration's body into this class too.
            for frame in ir.inline_copy_provenance(expression).into_iter().flatten() {
                if declaring_owner(frame.function).is_some_and(|owner| owner != context.owner) {
                    callees.insert(frame.function);
                }
            }
            krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| stack.push(child));
        }
    }
    callees
}

/// Whether `root` is the body of a function in `exporting`.
pub(super) fn body_exports_private_access(
    ir: &IrFile,
    exporting: &HashSet<u32>,
    root: krusty::ir::ExprId,
) -> bool {
    exporting.iter().any(|&function_id| {
        ir.functions
            .get(function_id as usize)
            .is_some_and(|function| {
                function.body == Some(root)
                    || default_expression_roots(ir, function_id).any(|default| default == root)
            })
    })
}

/// The default-argument expressions of `function`: the `$default` stub evaluates them, and an
/// inline function's copies re-evaluate them in the caller.
fn default_expression_roots(
    ir: &IrFile,
    function: u32,
) -> impl Iterator<Item = krusty::ir::ExprId> + '_ {
    ir.facts(function)
        .params
        .as_ref()
        .and_then(|parameters| parameters.defaults.as_ref())
        .into_iter()
        .flat_map(|defaults| defaults.iter().flatten().copied())
}

/// Inline functions whose code `root` publishes: a direct call, or a same-module expansion
/// whose copied expressions name the declaration.
fn inline_template_dependencies(ir: &IrFile, root: krusty::ir::ExprId) -> Vec<u32> {
    let mut targets = Vec::new();
    let mut stack = vec![root];
    let mut seen = HashSet::default();
    while let Some(expression) = stack.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let Some(frames) = ir.inline_copy_provenance(expression) {
            targets.extend(frames.iter().map(|frame| frame.function));
        }
        match ir.expr(expression) {
            IrExpr::Call { callee, .. } => {
                if let Some(function) = local_callee_function(callee) {
                    targets.push(function);
                }
            }
            IrExpr::MethodCall { class, index, .. } => {
                if let Some(function) = ir
                    .classes
                    .get(*class as usize)
                    .and_then(|class| class.methods.get(*index as usize))
                    .copied()
                {
                    targets.push(function);
                }
            }
            _ => {}
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| stack.push(child));
    }
    targets
}

fn local_callee_function(callee: &krusty::ir::Callee) -> Option<u32> {
    match callee {
        krusty::ir::Callee::Local { function, .. }
        | krusty::ir::Callee::LocalDefault(function)
        | krusty::ir::Callee::LocalWithDefaults { function, .. }
        | krusty::ir::Callee::ClassStatic { function, .. }
        | krusty::ir::Callee::ClassStaticDefault { function, .. }
        | krusty::ir::Callee::ClassStaticWithDefaults { function, .. } => Some(*function),
        _ => None,
    }
}

/// A non-private `inline` function exports a same-owner private call. A lifted local function
/// keeps its own name: this boundary is for a source-declared private function.
pub(super) fn inline_exports_private_call(
    ir: &IrFile,
    export_private: bool,
    function: u32,
) -> bool {
    export_private
        && ir.method_visibility(function).is_private()
        && !ir.lifted_functions.contains_key(&function)
}

/// The constant naming static method `name` of `owner`: an interface's through an
/// `InterfaceMethodref`, as `invokestatic` requires.
pub(super) fn static_methodref(
    cw: &mut ClassWriter,
    ir: &IrFile,
    facade: &str,
    owner: StaticOwner,
    name: &str,
    descriptor: &str,
) -> u16 {
    let internal = owner.internal_name(facade);
    if owner.is_interface(ir) {
        cw.interface_methodref(&internal, name, descriptor)
    } else {
        cw.methodref(&internal, name, descriptor)
    }
}

/// Plan every static accessor the file may need, whichever lambda implementations a pass emits.
/// [`select_for_pass`] narrows the result for each pass. It reads the bridges
/// [`access_bridges::plan_member_bridges`] planned, so it runs after them.
pub(super) fn plan_candidates(
    ir: &IrFile,
    facts: &super::access_plan::AccessPlanFacts,
    bridges: &access_bridges::MemberAccessBridges,
    contexts: &[EmissionContext],
    class_member_fids: &HashSet<u32>,
) -> StaticAccessorPlan {
    plan(
        ir,
        &PlanInputs {
            classifiers: facts.signature_symbols,
            property_realizations: facts.property_realizations,
            local_delegate_access: facts.local_delegate_access,
            property_reference_realizations: facts.property_reference_realizations,
            protected_calls: &bridges.protected,
            private_member_bridges: &bridges.private,
        },
        contexts,
        class_member_fids,
        &bridges.private_calls,
    )
}

/// Publish the accessors the pass in progress needs: the planned candidates less the forwarders
/// of lambda implementations it writes no method for.
pub(super) fn select_for_pass(ir: &IrFile, env: &EmitEnv) {
    let (dead, rescued) = (
        env.run.dead_lambdas.borrow(),
        env.run.rescued_lambdas.borrow(),
    );
    let selected = env.access_plan.candidates.select(
        ir,
        super::lambda_implementation_placement::LambdaElision {
            dead: &dead,
            rescued: &rescued,
        },
    );
    *env.run.static_accessor_plan.borrow_mut() = selected;
}

/// Everything besides the IR the accessor plan reads, so it can be computed without an emit
/// environment.
pub(super) struct PlanInputs<'a> {
    pub(super) classifiers: &'a dyn krusty::backend::BackendClassifierSource,
    pub(super) property_realizations: &'a crate::property_realizations::PropertyRealizations,
    pub(super) local_delegate_access: &'a crate::local_delegate_accessors::HelperAccess,
    pub(super) property_reference_realizations:
        &'a crate::property_references::PropertyReferenceRealizations,
    /// The protected member calls that need a bridge, by call.
    pub(super) protected_calls: &'a HashMap<krusty::ir::ExprId, ProtectedMemberAccessBridge>,
    /// The private members whose bridges private-member bridge emission already writes.
    pub(super) private_member_bridges: &'a HashSet<u32>,
}

/// Whether `class` is lowered with a facade function: written in one, directly or through the
/// members of the local classes between. `None` is the facade itself.
fn in_facade_function_code(ir: &IrFile, class: Option<usize>) -> bool {
    let mut class = class;
    for _ in 0..=ir.classes.len() {
        let Some(index) = class else {
            return true;
        };
        let Some(
            krusty::ir::IrEnclosure::Function(function) | krusty::ir::IrEnclosure::Lambda(function),
        ) = ir.classes[index].enclosure
        else {
            return false;
        };
        match ir.class_method_owners.get(&function) {
            None => return true,
            Some(owners) => match owners.first() {
                Some(&owner) => class = Some(owner as usize),
                None => return false,
            },
        }
    }
    false
}

/// Find every accessor the file's code needs, ordered by the source position of its first use,
/// the order kotlinc's lowering meets them in. A reference carrier's uses count where the
/// reference is written, since that is where kotlinc lowers its body.
pub(super) fn plan(
    ir: &IrFile,
    inputs: &PlanInputs,
    contexts: &[EmissionContext],
    class_member_fids: &HashSet<u32>,
    private_calls: &HashMap<krusty::ir::ExprId, (u32, u32)>,
) -> StaticAccessorPlan {
    let exporting_private_access = inline_functions_exporting_private_access(ir, contexts);
    let private_member_bridges = inputs.private_member_bridges;
    let walk = Walk {
        ir,
        classifiers: inputs.classifiers,
        companion_fields: RefCell::default(),
        class_member_fids,
        property_realizations: inputs.property_realizations,
        protected_calls: inputs.protected_calls,
        protected: RefCell::default(),
        private_calls,
        helper_access: inputs.local_delegate_access,
        foreign_initialization_probes: RefCell::default(),
    };
    let mut carriers: HashMap<TypeName, Vec<Use>> = HashMap::default();
    for context in contexts {
        let Some(class) = context
            .class
            .map(|index| &ir.classes[index])
            .filter(|class| class.func_ref.is_some() || class.prop_ref.is_some())
        else {
            continue;
        };
        let mut uses = Vec::new();
        for &root in &context.roots {
            walk.collect(
                context.owner,
                root,
                0,
                &HashMap::default(),
                body_exports_private_access(ir, &exporting_private_access, root),
                &mut uses,
            );
        }
        uses.extend(synthesized_carrier_uses(&walk, inputs, class));
        carriers.insert(class.fq_name, uses);
    }
    let reference_lines = ir
        .callable_reference_names
        .iter()
        .filter_map(|(expression, class)| ir.source_line(*expression).map(|line| (*class, line)))
        .collect::<HashMap<_, _>>();
    let root_lines = synthesized_companion_accessor_lines(ir);
    // A constructor delegation is no expression the walk meets; kotlinc meets it at its call.
    let mut uses = super::constructor_accessors::private_delegations(ir)
        .map(|(line, class, ordinal)| Use {
            line,
            owner: StaticOwner::Class(ir.classes[class as usize].fq_name),
            accessor: StaticAccessor::Constructor { class, ordinal },
        })
        .collect::<Vec<_>>();
    // The launcher class of a private `suspend fun main` calls it from outside its facade.
    uses.extend(
        ir.entry_point
            .map(|entry| entry.function)
            .filter(|function| {
                ir.suspend_funs.contains(function) && ir.method_visibility(*function).is_private()
            })
            .map(|function| Use {
                line: u32::MAX,
                owner: StaticOwner::Facade,
                accessor: StaticAccessor::Function(function),
            }),
    );
    // An inline declaration exports its private helper even when this module has no caller in
    // another class: compiled clients must have the same public synthetic access boundary.
    uses.extend(
        inputs
            .local_delegate_access
            .exported()
            .map(|(function, owner)| Use {
                line: ir.function_position(function).decl_line.unwrap_or(0),
                owner: StaticOwner::of(owner),
                accessor: StaticAccessor::Function(function),
            }),
    );
    // Uses that lead the other uses of their line: a continuation's, placed at its function's start.
    let mut leading = HashSet::default();
    // The uses of the file facade's own functions: kotlinc lowers the classes a file declares
    // before its facade, which `FileClassLowering` appends after them, so their accessors follow
    // every class's.
    let mut facade_functions = HashSet::default();
    let mut companion_initializer_uses = HashSet::default();
    let mut companion_initializers = HashMap::default();
    for class in &ir.classes {
        if let (Some(companion), Some(body)) = (
            class.companion_class,
            ir.companion_clinit_body(class.fq_name),
        ) {
            companion_initializers.insert(body, companion);
        }
        if !class.is_companion {
            continue;
        }
        for (index, _) in class.properties.iter().enumerate() {
            let index = index as u32;
            for storage in [
                ir.jvm_companion_property_static(class.fq_name, index),
                ir.jvm_companion_delegate_static(class.fq_name, index),
            ]
            .into_iter()
            .flatten()
            {
                if let Some(init) = ir.statics[storage as usize].init {
                    companion_initializers.insert(init, class.fq_name);
                }
            }
        }
    }
    // Where each lifted function's continuation use falls among the others at the end of the
    // container: kotlinc lifts local functions in postfix order, deepest first.
    let mut lifted_rank: HashMap<usize, usize> = HashMap::default();
    // kotlinc appends each lambda it lifts to its class after the members the source wrote, and
    // reaches an accessor only when its synthetic-accessor lowering visits that method, so a use
    // inside a lifted lambda follows every use of the class's other members, whatever line the
    // lambda stands on.
    let lifted_bodies = ir
        .lifted_functions
        .keys()
        .filter_map(|&function| ir.functions[function as usize].body)
        .collect::<HashSet<_>>();
    let classes_in_lifted_lambdas = classes_declared_in_lifted_lambdas(ir);
    let mut lifted_uses: HashSet<usize> = HashSet::default();
    // kotlinc moves a class's initializers into its constructor, and the classes they declare are
    // lifted after the class's members, so their uses come after every use the members make.
    let mut initializer_declared_uses: HashSet<usize> = HashSet::default();
    let lifted_order = {
        let mut lifted: Vec<u32> = ir.lifted_functions.keys().copied().collect();
        lifted.sort_unstable();
        super::member_schedule::order_lifted_functions(ir, &mut lifted);
        lifted
            .into_iter()
            .enumerate()
            .map(|(rank, function)| (function, rank))
            .collect::<HashMap<_, _>>()
    };
    // kotlinc lowers a class written inside a facade function with that function, so such a class
    // is part of the facade's own code, and so is a class written in a member of that class; a
    // class the file declares at the top, or in another class, is lowered before it.
    let in_facade_code = |class: Option<usize>| in_facade_function_code(ir, class);
    // A reference carrier is lowered where its reference is written, whatever its own enclosure:
    // the class of that code, and whether it stands in a lifted body.
    let mut reference_sites: HashMap<TypeName, (Option<usize>, bool)> = HashMap::default();
    for context in contexts {
        for &root in &context.roots {
            let lifted = lifted_bodies.contains(&root);
            let mut pending = vec![root];
            while let Some(expression) = pending.pop() {
                if let Some(&carrier) = ir.callable_reference_names.get(&expression) {
                    reference_sites.insert(carrier, (context.class, lifted));
                }
                krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
            }
        }
    }
    for context in contexts {
        let owner = context.class.map(|index| ir.classes[index].fq_name);
        let reference_site = owner.and_then(|owner| reference_sites.get(&owner));
        let facade_context = match reference_site {
            Some(&(site, _)) => in_facade_code(site),
            None => in_facade_code(context.class),
        };
        match owner.and_then(|owner| carriers.get(&owner).map(|uses| (owner, uses))) {
            // A carrier constructed nowhere this walk sees counts at its reference's line.
            Some((owner, carrier_uses)) => {
                let line = reference_lines.get(&owner).copied().unwrap_or(0);
                let added = uses.len()..uses.len() + carrier_uses.len();
                if facade_context {
                    facade_functions.extend(added.clone());
                }
                if reference_site.is_some_and(|&(_, lifted)| lifted) {
                    lifted_uses.extend(added);
                }
                uses.extend(carrier_uses.iter().map(|found| Use {
                    line,
                    ..found.clone()
                }));
            }
            None => {
                let context_start = uses.len();
                let mut initializer_uses = Vec::new();
                for &root in &context.roots {
                    let first_use = uses.len();
                    let synthesized_line = root_lines.get(&root).copied();
                    walk.collect(
                        context.owner,
                        root,
                        synthesized_line.unwrap_or(0),
                        &carriers,
                        body_exports_private_access(ir, &exporting_private_access, root),
                        &mut uses,
                    );
                    if context.class.is_some_and(|class| {
                        matches!(
                            ir.classes[class].enclosure,
                            Some(krusty::ir::IrEnclosure::ClassInitializer(_))
                        )
                    }) {
                        initializer_declared_uses.extend(first_use..uses.len());
                    }
                    if facade_context {
                        facade_functions.extend(first_use..uses.len());
                    }
                    // A lifted body follows the members wherever it stands. A class written in a
                    // lifted lambda follows them only outside the facade's own code, whose
                    // classes are all lowered in source order.
                    if lifted_bodies.contains(&root)
                        || (!facade_context
                            && owner
                                .is_some_and(|owner| classes_in_lifted_lambdas.contains(&owner)))
                    {
                        lifted_uses.extend(first_use..uses.len());
                    }
                    // A synthesized accessor's uses stand at its line as a whole, whatever line
                    // its code marks.
                    if let Some(line) = synthesized_line {
                        for found in &mut uses[first_use..] {
                            found.line = line;
                        }
                    }
                    // A continuation class has no source position of its own. kotlinc adds a
                    // declared function's continuation at the start of that function's body, so its
                    // re-entry accessor leads the uses the body writes. A local function is lifted to
                    // the end of its container first, so its continuation follows every use the
                    // source wrote.
                    if let Some(function) = context.class.and_then(|class| {
                        ir.jvm_continuation_functions.get(&(class as u32)).copied()
                    }) {
                        let line = if ir.lifted_functions.contains_key(&function) {
                            u32::MAX
                        } else {
                            let position = ir.function_position(function);
                            position.signature_line.or(position.decl_line).unwrap_or(0)
                        };
                        if let Some(&rank) = lifted_order.get(&function) {
                            lifted_rank.extend((first_use..uses.len()).map(|index| (index, rank)));
                        }
                        leading.extend(first_use..uses.len());
                        if !ir.class_method_owners.contains_key(&function) {
                            facade_functions.extend(first_use..uses.len());
                        }
                        for found in &mut uses[first_use..] {
                            found.line = line;
                        }
                    }
                    if let Some(&companion) = companion_initializers.get(&root) {
                        companion_initializer_uses.extend((first_use..uses.len()).filter(
                            |&index| {
                                let found = &uses[index];
                                found.owner == StaticOwner::Class(companion)
                                    && matches!(found.accessor, StaticAccessor::PrivateMember(_))
                            },
                        ));
                    }
                    if context.initializer_roots.contains(&root) {
                        initializer_uses.extend(first_use..uses.len());
                    }
                }
                // kotlinc lowers a class's initializers into its constructor, which it visits
                // before the members: they lead the class's first member use.
                let member_line = (context_start..uses.len())
                    .filter(|index| !initializer_uses.contains(index))
                    .map(|index| uses[index].line)
                    .min();
                if let Some(member_line) = member_line {
                    for index in initializer_uses {
                        uses[index].line = uses[index].line.min(member_line);
                        leading.insert(index);
                    }
                }
            }
        }
    }
    // The sort is stable, so uses on one source line retain the lowering walk's order. In
    // particular, `collect` places an assignment target before its value without moving that
    // setter ahead of unrelated reads elsewhere on the line.
    let mut uses = uses.into_iter().enumerate().collect::<Vec<_>>();
    uses.sort_by_key(|(index, found)| {
        (
            facade_functions.contains(index),
            lifted_uses.contains(index) || lifted_rank.contains_key(index),
            initializer_declared_uses.contains(index),
            found.line,
            !leading.contains(index),
            lifted_rank.get(index).copied(),
        )
    });
    let early_bridges = uses
        .iter()
        .filter(|(index, found)| {
            matches!(found.accessor, StaticAccessor::PrivateMember(_))
                && !companion_initializer_uses.contains(index)
        })
        .map(|(_, found)| (found.owner, found.accessor))
        .collect::<HashSet<_>>();
    let mut plan = StaticAccessorPlan {
        protected: walk.protected.into_inner(),
        companion_fields: walk.companion_fields.into_inner(),
        exporting_private_access,
        foreign_initialization_probes: walk.foreign_initialization_probes.into_inner(),
        ..StaticAccessorPlan::default()
    };
    let mut seen = HashSet::default();
    for (
        index,
        Use {
            owner, accessor, ..
        },
    ) in uses
    {
        let from_companion_initializer = companion_initializer_uses.contains(&index);
        if from_companion_initializer && early_bridges.contains(&(owner, accessor)) {
            continue;
        }
        // A source-declared getter or setter already has one `access$get<X>` / `access$set<X>`
        // from private-member bridge emission (`invokespecial` of that accessor). Planning the
        // same method here emits a second copy and the JVM rejects the class.
        if declared_member_accessor_is_bridged(ir, private_member_bridges, accessor) {
            continue;
        }
        if seen.insert((owner, accessor)) {
            plan.by_owner.entry(owner).or_default().push(accessor);
            if from_companion_initializer {
                plan.companion_initializer_bridges.insert((owner, accessor));
            }
        }
    }
    plan
}

/// The line each synthesized accessor of a hoisted companion property takes as a whole, by body.
///
/// kotlinc creates synthetic accessors as it visits the file's declarations. A compiler-supplied
/// accessor has no source line of its own; it stands at its property, after the accessor the
/// source declared, whose uses kotlinc meets first.
fn synthesized_companion_accessor_lines(ir: &IrFile) -> HashMap<krusty::ir::ExprId, u32> {
    let mut lines = HashMap::default();
    for class in ir.classes.iter().filter(|class| class.is_companion) {
        for (index, property) in class.properties.iter().enumerate() {
            let Some(storage) = ir.jvm_companion_property_static(class.fq_name, index as u32)
            else {
                continue;
            };
            let declared_line = |declared: bool, accessor: Option<u32>| {
                accessor
                    .filter(|_| declared)
                    .and_then(|function| ir.function_position(function).decl_line)
            };
            let line = [
                Some(ir.statics[storage as usize].line),
                declared_line(property.modifiers.declared_getter, property.getter),
                declared_line(property.modifiers.declared_setter, property.setter),
            ]
            .into_iter()
            .flatten()
            .max()
            .unwrap_or(0);
            let synthesized = [
                (property.modifiers.declared_getter, property.getter),
                (property.modifiers.declared_setter, property.setter),
            ];
            for (_, function) in synthesized.iter().filter(|(declared, _)| !declared) {
                if let Some(body) =
                    function.and_then(|function| ir.functions[function as usize].body)
                {
                    lines.insert(body, line);
                }
            }
        }
    }
    lines
}

/// Whether another identity-based bridge inventory already emits the private-member bridge that
/// calls this getter or setter. Ordinary cross-owner calls and value-class property references
/// record the same accessor function in separate inventories; neither needs a second static plan.
fn declared_member_accessor_is_bridged(
    ir: &IrFile,
    bridged: &HashSet<u32>,
    accessor: StaticAccessor,
) -> bool {
    let (class, property, setter) = match accessor {
        StaticAccessor::MemberGetter { class, property } => (class, property, false),
        StaticAccessor::MemberSetter { class, property } => (class, property, true),
        _ => return false,
    };
    let Some(declared) = ir
        .classes
        .get(class as usize)
        .and_then(|class| class.properties.get(property as usize))
    else {
        return false;
    };
    let function = if setter {
        declared.setter
    } else {
        declared.getter
    };
    function.is_some_and(|function| {
        bridged.contains(&function) || ir.function_reference_access_bridges.contains(&function)
    })
}

/// One use of another class's private static declaration: the accessor it needs and its line.
#[derive(Clone)]
struct Use {
    line: u32,
    owner: StaticOwner,
    accessor: StaticAccessor,
}

/// The uses a carrier's synthesized body makes: a function reference whose `invoke` is not
/// lowered calls its target itself, and a property reference reads and writes bridged storage or
/// calls protected accessors.
fn synthesized_carrier_uses(walk: &Walk, inputs: &PlanInputs, class: &IrClass) -> Vec<Use> {
    let ir = walk.ir;
    let context = StaticOwner::Class(class.fq_name);
    let mut uses = Vec::new();
    if let Some(reference) = class.func_ref.as_ref().filter(|reference| {
        reference.invoke.is_none()
            && matches!(
                reference.dispatch,
                krusty::ir::FrDispatch::Static | krusty::ir::FrDispatch::StaticBound
            )
    }) {
        let owner = StaticOwner::of(reference.call_owner);
        if let Some(target) = function_reference_target(ir, reference).filter(|target| {
            routes_through_accessor(ir, inputs.local_delegate_access, context == owner, *target)
        }) {
            uses.push(Use {
                line: 0,
                owner,
                accessor: StaticAccessor::Function(target),
            });
        }
    }
    let realization = class.prop_ref.as_ref().and_then(|reference| {
        inputs
            .property_reference_realizations
            .get(class.fq_name)
            .map(|realization| (reference.mutable, realization))
    });
    if let Some((mutable, realization)) = realization {
        if let Some(storage) = realization.bridged_getter {
            uses.push(Use {
                line: 0,
                owner: storage.owner,
                accessor: StaticAccessor::Getter(storage.index),
            });
        }
        if let Some(storage) = realization.bridged_setter.filter(|_| mutable) {
            uses.push(Use {
                line: 0,
                owner: storage.owner,
                accessor: StaticAccessor::Setter(storage.index),
            });
        }
    }
    if let Some(realization) = class
        .prop_ref
        .as_ref()
        .and_then(|_| inputs.property_reference_realizations.get(class.fq_name))
    {
        for bridge in [
            &realization.protected_getter_bridge,
            &realization.protected_setter_bridge,
        ]
        .into_iter()
        .flatten()
        {
            uses.push(walk.protected_use(0, ProtectedMemberAccessBridge::of_reference(bridge)));
        }
        // A private companion property's compiler-supplied accessor reaches its hoisted field
        // through the outer class's `$cp` accessor. A source-declared accessor remains a call to
        // that accessor and is planned independently below.
        if let Some(index) = realization.hoisted_companion_getter {
            let owner = ir.statics[index as usize]
                .owner
                .map(StaticOwner::Class)
                .expect("a hoisted companion field has an outer class");
            uses.push(Use {
                line: 0,
                owner,
                accessor: StaticAccessor::HoistedGetter(index),
            });
        }
        if let Some(index) = realization.hoisted_companion_setter {
            let owner = ir.statics[index as usize]
                .owner
                .map(StaticOwner::Class)
                .expect("a hoisted companion field has an outer class");
            uses.push(Use {
                line: 0,
                owner,
                accessor: StaticAccessor::HoistedSetter(index),
            });
        }
        // A private member property's carrier reads, and a mutable one writes, through the
        // owner's field accessors; a property without a field has no such accessor.
        if let Some(krusty::ir::IrLocalPropertyLayout::Member {
            class: declaring,
            property,
            backing_field,
            ..
        }) = realization
            .member_access_bridge
            .and_then(|target| ir.local_property_layouts.get(&target))
        {
            let owner = StaticOwner::Class(ir.classes[*declaring as usize].fq_name);
            let (declaring, property) = (*declaring, *property);
            let declared = &ir.classes[declaring as usize].properties[property as usize];
            let getter = if declared.modifiers.declared_getter {
                Some(StaticAccessor::MemberGetter {
                    class: declaring,
                    property,
                })
            } else {
                backing_field.map(|_| StaticAccessor::FieldGetter {
                    class: declaring,
                    property,
                })
            };
            if let Some(accessor) = getter {
                uses.push(Use {
                    line: 0,
                    owner,
                    accessor,
                });
            }
            if class
                .prop_ref
                .as_ref()
                .is_some_and(|reference| reference.mutable)
            {
                let setter = if declared.modifiers.declared_setter {
                    Some(StaticAccessor::MemberSetter {
                        class: declaring,
                        property,
                    })
                } else {
                    backing_field.map(|_| StaticAccessor::FieldSetter {
                        class: declaring,
                        property,
                    })
                };
                if let Some(accessor) = setter {
                    uses.push(Use {
                        line: 0,
                        owner,
                        accessor,
                    });
                }
            }
        }
    }
    uses
}

struct Walk<'a> {
    ir: &'a IrFile,
    classifiers: &'a dyn krusty::backend::BackendClassifierSource,
    /// The field of each companion read routed through an accessor.
    companion_fields: RefCell<HashMap<(TypeName, TypeName), Box<str>>>,
    class_member_fids: &'a HashSet<u32>,
    property_realizations: &'a crate::property_realizations::PropertyRealizations,
    /// The protected member calls emitted outside the class that may make them, by call.
    protected_calls: &'a HashMap<krusty::ir::ExprId, ProtectedMemberAccessBridge>,
    /// Each protected-member accessor found, once per owner and signature.
    protected: RefCell<Vec<ProtectedMemberAccessBridge>>,
    /// The calls reaching a private member of another class, with that member's class and
    /// function.
    private_calls: &'a HashMap<krusty::ir::ExprId, (u32, u32)>,
    helper_access: &'a crate::local_delegate_accessors::HelperAccess,
    /// Top-level `lateinit` statics probed with `isInitialized` outside the facade.
    foreign_initialization_probes: RefCell<HashSet<u32>>,
}

impl Walk<'_> {
    /// The use of protected-member accessor `bridge`, which its owner declares once whichever
    /// call or reference carrier needs it.
    fn protected_use(&self, line: u32, bridge: ProtectedMemberAccessBridge) -> Use {
        let owner = StaticOwner::Class(bridge.owner);
        let signature = bridge.signature();
        let mut known = self.protected.borrow_mut();
        let index = known
            .iter()
            .position(|found| found.owner == bridge.owner && found.signature() == signature)
            .unwrap_or_else(|| {
                known.push(bridge);
                known.len() - 1
            });
        Use {
            line,
            owner,
            accessor: StaticAccessor::Protected(index as u32),
        }
    }
}

impl Walk<'_> {
    /// Record, in evaluation order, each use under `root` that code of `context` makes of another
    /// class's private static declaration. A use without a source line takes its parent's; the
    /// construction of a carrier in `carriers` stands for that carrier's own uses. `export_private`
    /// is set when `root` is a non-private `inline` function: that body is copied into other
    /// classes, so its private calls need accessors even when `context` is their owner. The body
    /// of a literal passed to a `crossinline` parameter exports its private access the same way,
    /// wherever it stands.
    fn collect(
        &self,
        context: StaticOwner,
        root: krusty::ir::ExprId,
        line: u32,
        carriers: &HashMap<TypeName, Vec<Use>>,
        export_private: bool,
        uses: &mut Vec<Use>,
    ) {
        let ir = self.ir;
        // Pre-order: a call's use precedes the uses of its receiver and arguments; a store
        // discovers its target after its receiver and before its value.
        let mut crossinline = crate::inline_parameters::CrossinlineBodies::default();
        let mut stack = vec![(root, line, false, export_private)];
        while let Some((expression, inherited, expanded, export_private)) = stack.pop() {
            let line = ir.source_line(expression).unwrap_or(inherited);
            if !expanded {
                // Kotlin discovers a store's target after its receiver but before its assigned
                // value. Keep that local lowering order instead of globally preferring every
                // same-line setter, which would reorder independent expressions.
                match ir.expr(expression) {
                    IrExpr::PropertyWrite {
                        receiver, value, ..
                    } => {
                        stack.push((*value, line, false, export_private));
                        stack.push((expression, inherited, true, export_private));
                        if let Some(receiver) = receiver {
                            stack.push((*receiver, line, false, export_private));
                        }
                    }
                    IrExpr::SetField {
                        receiver, value, ..
                    } => {
                        stack.push((*value, line, false, export_private));
                        stack.push((expression, inherited, true, export_private));
                        stack.push((*receiver, line, false, export_private));
                    }
                    IrExpr::SetStatic { value, .. } => {
                        stack.push((*value, line, false, export_private));
                        stack.push((expression, inherited, true, export_private));
                    }
                    _ => {
                        // kotlinc creates a call's accessor when it visits the call, before the
                        // accessors of its receiver and arguments.
                        let consumer = (expression, inherited, true, export_private);
                        // A lambda the callee does not inline becomes a method of its own, whose
                        // body is a root of the class: its uses are collected there, in the
                        // order kotlinc visits lifted lambdas, not where the literal is written.
                        let lifted_body = match ir.expr(expression) {
                            IrExpr::Lambda {
                                impl_fn,
                                inline_body,
                                ..
                            } if !ir.facts(*impl_fn).inlined_by_callee => *inline_body,
                            _ => None,
                        };
                        stack.extend(
                            crossinline
                                .children(ir, expression, export_private)
                                .into_iter()
                                .rev()
                                .filter(|(child, _)| Some(*child) != lifted_body)
                                .map(|(child, exports)| (child, line, false, exports)),
                        );
                        stack.push(consumer);
                    }
                }
                continue;
            }
            if let IrExpr::GetStatic(index) = ir.expr(expression) {
                if context != StaticOwner::Facade
                    && ir.statics[*index as usize].owner.is_none()
                    && ir.lateinit_initialization_probes.contains(&expression)
                {
                    self.foreign_initialization_probes
                        .borrow_mut()
                        .insert(*index);
                }
            }
            let carrier = match ir.expr(expression) {
                IrExpr::StaticInstance { owner, .. } => Some(ir.classes[*owner as usize].fq_name),
                IrExpr::New { internal, .. } => Some(*internal),
                _ => None,
            };
            if let Some(carrier_uses) = carrier.and_then(|carrier| carriers.get(&carrier)) {
                uses.extend(carrier_uses.iter().map(|found| Use {
                    line,
                    ..found.clone()
                }));
                continue;
            }
            if let Some(bridge) = self.protected_calls.get(&expression) {
                uses.push(self.protected_use(line, bridge.clone()));
                continue;
            }
            if let Some(&(class, function)) = self.private_calls.get(&expression) {
                let class = &ir.classes[class as usize];
                if class.methods.contains(&function) {
                    uses.push(Use {
                        line,
                        owner: StaticOwner::Class(class.fq_name),
                        accessor: StaticAccessor::PrivateMember(function),
                    });
                }
                continue;
            }
            if let Some((class, ordinal)) =
                super::constructor_accessors::private_construction(ir, expression)
            {
                uses.push(Use {
                    line,
                    owner: StaticOwner::Class(ir.classes[class as usize].fq_name),
                    accessor: StaticAccessor::Constructor { class, ordinal },
                });
                continue;
            }
            if let Some(read) = super::companion_field::companion_field_read(
                ir,
                self.classifiers,
                ir.expr(expression),
            ) {
                // A read with no access path is reported where the emitter meets it.
                if let Ok(Some((owner, accessor))) =
                    super::companion_field::companion_field_accessor(
                        ir,
                        context,
                        export_private,
                        &read,
                    )
                {
                    self.companion_fields
                        .borrow_mut()
                        .insert((read.holder, read.companion), read.field);
                    uses.push(Use {
                        line,
                        owner: StaticOwner::Class(owner),
                        accessor,
                    });
                }
                continue;
            }
            let Some((owner, accessor)) = self.target(expression) else {
                continue;
            };
            let needed = match accessor {
                // A call inlined from the callee's compiled body runs no invoke of the callee,
                // so another class reaches a private inline function without an accessor, as
                // kotlinc's `SyntheticAccessorLowering` leaves an inline callee alone.
                StaticAccessor::Function(function) => {
                    ir.compiled_inline_call(expression).is_none()
                        && (routes_through_accessor(
                            ir,
                            self.helper_access,
                            context == owner,
                            function,
                        ) || inline_exports_private_call(ir, export_private, function))
                }
                StaticAccessor::MemberGetter { .. } | StaticAccessor::MemberSetter { .. } => {
                    context != owner
                }
                // A private field read inside an inline template is copied into other classes,
                // so the template calls the accessor even when this class owns the field.
                StaticAccessor::Getter(index) | StaticAccessor::Setter(index) => {
                    routes_through_field_accessor(
                        ir,
                        crate::private_static_access::BridgedStorage { index, owner },
                        Some(context),
                        export_private,
                    )
                }
                StaticAccessor::FieldGetter { .. } | StaticAccessor::FieldSetter { .. } => {
                    context != owner || export_private
                }
                // The outer class reads and writes its own field; every other class, the companion
                // included, uses the bridge.
                StaticAccessor::HoistedGetter(_) | StaticAccessor::HoistedSetter(_) => {
                    context != owner
                }
                // Placed by `companion_field_accessor`, which already decided it is needed.
                StaticAccessor::CompanionInstance { .. } => true,
                // Every class of the file may read the package-private field; a copied body may not.
                StaticAccessor::OuterInstance { .. } => export_private,
                StaticAccessor::Protected(_)
                | StaticAccessor::PrivateMember(_)
                | StaticAccessor::Constructor { .. } => true,
                // A call inlined from the compiled `$default` stub runs no invoke of the bridge.
                StaticAccessor::DefaultBridge(function) => {
                    ir.compiled_inline_call(expression).is_none()
                        && inline_exports_private_call(ir, export_private, function)
                }
            };
            if needed {
                uses.push(Use {
                    line,
                    owner,
                    accessor,
                });
            }
        }
    }

    /// The private static declaration `expression` uses, with its static owner, if any.
    fn target(&self, expression: krusty::ir::ExprId) -> Option<(StaticOwner, StaticAccessor)> {
        match self.ir.expr(expression) {
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Local { function, .. } = &**call_callee
                && self.helper_access.foreign_owner(*function).is_none() =>
            {
                self.local_function_owner(*function)
                    .map(|owner| (owner, StaticAccessor::Function(*function)))
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::LocalDefault(function)
            | Callee::LocalWithDefaults { function, .. } = &**call_callee
                && self.helper_access.foreign_owner(*function).is_none() =>
            {
                self.local_function_owner(*function)
                    .map(|owner| (owner, StaticAccessor::DefaultBridge(*function)))
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::ClassStatic { owner, function } = &**call_callee => Some((
                StaticOwner::Class(*owner),
                StaticAccessor::Function(*function),
            )),
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::ClassStaticDefault { owner, function }
            | Callee::ClassStaticWithDefaults {
                owner, function, ..
            } = &**call_callee =>
            {
                Some((
                    StaticOwner::Class(*owner),
                    StaticAccessor::DefaultBridge(*function),
                ))
            }
            IrExpr::MethodCall {
                class, index, args, ..
            } if args.iter().any(Option::is_none) => {
                let owner_class = self.ir.classes.get(*class as usize)?;
                let function = *owner_class.methods.get(*index as usize)?;
                Some((
                    StaticOwner::Class(owner_class.fq_name),
                    StaticAccessor::DefaultBridge(function),
                ))
            }
            IrExpr::GetStatic(index) => bridged_getter_read(self.ir, *index, expression)
                .or_else(|| declared_backing_getter(self.ir, *index))
                .map(|storage| (storage.owner, StaticAccessor::Getter(*index)))
                .or_else(|| hoisted_field_accessor(self.ir, *index, false)),
            IrExpr::SetStatic { index, .. } => bridged_setter(self.ir, *index)
                .or_else(|| declared_backing_setter(self.ir, *index))
                .map(|storage| (storage.owner, StaticAccessor::Setter(*index)))
                .or_else(|| hoisted_field_accessor(self.ir, *index, true)),
            IrExpr::GetField { class, index, .. } => {
                self.backing_field_accessor(*class, *index, false)
            }
            IrExpr::SetField { class, index, .. } => {
                self.backing_field_accessor(*class, *index, true)
            }
            IrExpr::EnclosingInstance { inner, outer, .. } => Some((
                StaticOwner::Class(*inner),
                StaticAccessor::OuterInstance {
                    inner: *inner,
                    outer: *outer,
                },
            )),
            IrExpr::PropertyRead { .. } => self
                .hoisted_companion_property(expression, false)
                .or_else(|| self.cross_class_member_property(expression, true)),
            IrExpr::PropertyWrite { .. } => self
                .hoisted_companion_property(expression, true)
                .or_else(|| self.cross_class_member_property(expression, false)),
            _ => None,
        }
    }

    fn local_function_owner(&self, function: u32) -> Option<StaticOwner> {
        self.ir
            .class_static_local_functions
            .get(&function)
            .copied()
            .map(StaticOwner::Class)
            .or_else(|| {
                (!self.class_member_fids.contains(&function)).then_some(StaticOwner::Facade)
            })
    }

    /// The `$cp` accessor a read or write of a private companion property uses when its field
    /// moved to the outer class. The operation's realization names the exact active-source
    /// declaration; a physically realized access names its own member.
    fn hoisted_companion_property(
        &self,
        expression: krusty::ir::ExprId,
        write: bool,
    ) -> Option<(StaticOwner, StaticAccessor)> {
        let operation = match self.ir.expr(expression) {
            IrExpr::PropertyRead { operation, .. } | IrExpr::PropertyWrite { operation, .. } => {
                operation.unwrap_or(expression)
            }
            _ => return None,
        };
        let crate::property_realizations::PropertyRealization::Local(target) =
            self.property_realizations.get(operation)?
        else {
            return None;
        };
        let krusty::ir::IrLocalPropertyLayout::Member {
            class, property, ..
        } = self
            .ir
            .property_layout_at(operation, *target)
            .expect("a realized property retains its checked specialization")?
        else {
            return None;
        };
        let owner = self.ir.classes.get(class as usize)?.fq_name;
        let storage = super::declared_property_access::hoisted_companion_storage(
            self.ir, owner, property, write,
        )
        .filter(|storage| storage.bridged)?;
        let accessor = if write {
            StaticAccessor::HoistedSetter(storage.index)
        } else {
            StaticAccessor::HoistedGetter(storage.index)
        };
        Some((StaticOwner::Class(storage.owner), accessor))
    }

    /// The field accessor a read or write of a private property side uses, when common lowering
    /// marked the exact declaration as reached from another class. A read of a private property that
    /// declares its getter calls that getter instead; a public property with only a private default
    /// setter needs a field bridge for writes and keeps its public getter for reads.
    fn cross_class_member_property(
        &self,
        expression: krusty::ir::ExprId,
        read: bool,
    ) -> Option<(StaticOwner, StaticAccessor)> {
        // A backend pass that moved the read into a new slot keeps its stable operation identity,
        // which is what the realization is recorded under: a suspend lambda's body is rebuilt
        // into its class's `invokeSuspend`.
        let operation = match self.ir.expr(expression) {
            IrExpr::PropertyRead { operation, .. } | IrExpr::PropertyWrite { operation, .. } => {
                operation.unwrap_or(expression)
            }
            _ => expression,
        };
        let crate::property_realizations::PropertyRealization::Local(target) =
            self.property_realizations.get(operation)?
        else {
            return None;
        };
        let krusty::ir::IrLocalPropertyLayout::Member {
            class,
            property,
            private,
            ..
        } = self
            .ir
            .property_layout_at(operation, *target)
            .expect("a realized property retains its checked specialization")?
        else {
            return None;
        };
        let owner = &self.ir.classes[class as usize];
        let declared = owner.properties.get(property as usize)?;
        // A setter narrower than its property is private on its own. A declared one is a method,
        // so it is bridged like any private accessor; a default one is a write of the field,
        // which a hoisted companion property reaches through the outer class's `$cp` accessor.
        let private_setter_write = !read
            && declared.has_private_setter()
            && (declared.modifiers.declared_setter
                || self
                    .ir
                    .jvm_companion_property_static(owner.fq_name, property)
                    .is_none());
        if !private && !private_setter_write {
            return None;
        }
        // A same-class read still needs the accessor when an inline template is copied out.
        // `collect` keeps it only for another class or such a template.
        let accessor = match (read, declared.getter.is_some(), declared.setter.is_some()) {
            (true, true, _) => return None,
            (true, false, _) => {
                declared.backing_field?;
                StaticAccessor::FieldGetter { class, property }
            }
            (false, _, true) => StaticAccessor::MemberSetter { class, property },
            (false, _, false) => {
                declared.backing_field?;
                StaticAccessor::FieldSetter { class, property }
            }
        };
        Some((StaticOwner::Class(owner.fq_name), accessor))
    }

    /// The field accessor a `field` read or write uses when the backing field is private and the
    /// use is lowered as a direct field operation. The accessor always touches the field: a
    /// declared getter or setter is what contains the use, so calling it would re-enter it.
    fn backing_field_accessor(
        &self,
        class: u32,
        field: u32,
        write: bool,
    ) -> Option<(StaticOwner, StaticAccessor)> {
        let class_decl = self.ir.classes.get(class as usize)?;
        let field_decl = class_decl.fields.get(field as usize)?;
        if !field_decl.is_private() || field_decl.is_interface_delegate() {
            return None;
        }
        let property = class_decl
            .properties
            .iter()
            .position(|property| property.backing_field == Some(field))?
            as u32;
        let accessor = if write {
            StaticAccessor::FieldSetter { class, property }
        } else {
            StaticAccessor::FieldGetter { class, property }
        };
        Some((StaticOwner::Class(class_decl.fq_name), accessor))
    }
}

/// The outer class's `$cp` accessor for a `getstatic` / `putstatic` of hoisted companion field
/// `index` emitted in another class. A `@JvmField` field is public and is reached directly.
fn hoisted_field_accessor(
    ir: &IrFile,
    index: u32,
    write: bool,
) -> Option<(StaticOwner, StaticAccessor)> {
    if !ir.is_jvm_companion_hoisted_static(index) || ir.is_jvm_field_static(index) {
        return None;
    }
    if ir.statics[index as usize].is_lateinit {
        // A hoisted lateinit property has one physical outer field. Its JVM visibility follows
        // the setter, so reads need the same bridge decision as writes even when the Kotlin getter
        // is public (for example, `public lateinit var value private set`).
        let visibility = super::static_fields::hoisted_lateinit_field_visibility(ir, index)?;
        if matches!(
            visibility,
            krusty::types::Visibility::Public
                | krusty::types::Visibility::Internal
                | krusty::types::Visibility::Protected
        ) {
            return None;
        }
    }
    let owner = ir.statics[index as usize].owner?;
    let accessor = if write {
        StaticAccessor::HoistedSetter(index)
    } else {
        StaticAccessor::HoistedGetter(index)
    };
    Some((StaticOwner::Class(owner), accessor))
}

/// The line a class's synthetic accessors map their bodies to: kotlinc's declaration start, which
/// includes the class's annotations.
pub(super) fn class_declaration_line(class: &krusty::ir::IrClass) -> u32 {
    if class.decl_start_line == 0 {
        class.decl_line
    } else {
        class.decl_start_line
    }
}

/// Append `owner`'s planned accessors to its class, with kotlinc's debug tables: each maps its
/// body to the line the owner is declared on (a facade's is the file's first) and names the
/// parameters it forwards. An interface's accessors are `public static synthetic`, every other
/// owner's `public static final synthetic`.
pub(super) fn emit(
    ir: &IrFile,
    run: &EmitRun,
    plan: &StaticAccessorPlan,
    owner: StaticOwner,
    facade: &str,
    declaration_line: u32,
    cw: &mut ClassWriter,
) {
    emit_selected(
        ir,
        run,
        plan,
        AccessorPlacement {
            owner,
            declaration_line,
        },
        facade,
        cw,
        None,
    );
}

/// Accessors kotlinc places before a companion's synthetic marker constructor.
pub(super) fn emit_before_companion_marker(
    ir: &IrFile,
    run: &EmitRun,
    plan: &StaticAccessorPlan,
    owner: StaticOwner,
    facade: &str,
    declaration_line: u32,
    cw: &mut ClassWriter,
) {
    emit_selected(
        ir,
        run,
        plan,
        AccessorPlacement {
            owner,
            declaration_line,
        },
        facade,
        cw,
        Some(false),
    );
}

/// Companion-instance field accessors and private bridges first needed by the companion
/// initializer follow the marker constructor.
pub(super) fn emit_after_companion_marker(
    ir: &IrFile,
    run: &EmitRun,
    plan: &StaticAccessorPlan,
    owner: StaticOwner,
    facade: &str,
    declaration_line: u32,
    cw: &mut ClassWriter,
) {
    emit_selected(
        ir,
        run,
        plan,
        AccessorPlacement {
            owner,
            declaration_line,
        },
        facade,
        cw,
        Some(true),
    );
}

/// The static owner accessors are emitted on and the declaration line their bodies carry.
#[derive(Clone, Copy)]
struct AccessorPlacement {
    owner: StaticOwner,
    declaration_line: u32,
}

fn emit_selected(
    ir: &IrFile,
    run: &EmitRun,
    plan: &StaticAccessorPlan,
    AccessorPlacement {
        owner,
        declaration_line,
    }: AccessorPlacement,
    facade: &str,
    cw: &mut ClassWriter,
    after_companion_marker: Option<bool>,
) {
    let accessor = Accessor {
        ir,
        run,
        owner,
        facade,
        declaration_line,
        flags: if owner.is_interface(ir) {
            0x1009
        } else {
            0x1019
        },
    };
    for planned in plan.accessors_of(owner) {
        if after_companion_marker.is_some_and(|after| {
            (matches!(planned, StaticAccessor::CompanionInstance { .. })
                || plan
                    .companion_initializer_bridges
                    .contains(&(owner, *planned)))
                != after
        }) {
            continue;
        }
        match *planned {
            StaticAccessor::Function(function) => accessor.function(function, cw),
            StaticAccessor::DefaultBridge(function) => accessor.default_bridge(function, cw),
            StaticAccessor::Getter(index) => accessor.getter(index, cw),
            StaticAccessor::Setter(index) => accessor.setter(index, cw),
            StaticAccessor::PrivateMember(function) => accessor.private_member(function, cw),
            StaticAccessor::Constructor { class, ordinal } => {
                super::constructor_accessors::emit_accessor(
                    ir,
                    &ir.classes[class as usize],
                    ordinal,
                    &owner.internal_name(facade),
                    cw,
                )
            }
            StaticAccessor::HoistedGetter(index) => accessor.hoisted_getter(index, cw),
            StaticAccessor::HoistedSetter(index) => accessor.hoisted_setter(index, cw),
            StaticAccessor::MemberGetter { class, property } => {
                accessor.member_getter(class, property, cw)
            }
            StaticAccessor::MemberSetter { class, property } => {
                accessor.member_setter(class, property, cw)
            }
            StaticAccessor::FieldGetter { class, property } => {
                accessor.field_getter(class, property, cw)
            }
            StaticAccessor::FieldSetter { class, property } => {
                accessor.field_setter(class, property, cw)
            }
            StaticAccessor::CompanionInstance { companion, holder } => accessor.companion_instance(
                companion,
                holder,
                &plan.companion_fields[&(holder, companion)],
                cw,
            ),
            StaticAccessor::OuterInstance { inner, outer } => outer_instance_accessor::emit(
                ir,
                inner,
                outer,
                accessor.flags,
                declaration_line,
                cw,
            ),
            StaticAccessor::Protected(index) => {
                let bridge = &plan.protected[index as usize];
                let owner = bridge.owner.render();
                super::access_bridges::emit_protected_member_access_bridge(
                    bridge,
                    &owner,
                    cw,
                    declaration_line,
                );
            }
        }
    }
}

/// JVM shape of `access$get<X>$p` / `access$set<X>$p` that reads or writes a backing field
/// directly. The call site and the accessor body share it, so the descriptor cannot drift.
pub(super) struct FieldAccessorShape {
    pub(super) name: String,
    pub(super) descriptor: String,
    internal: String,
    field_name: String,
    field_descriptor: String,
    field_ty: Ty,
    words: u16,
    /// The field is static, so the bridge takes no instance.
    pub(super) is_static: bool,
}

fn field_accessor_shape(
    ir: &IrFile,
    run: &EmitRun,
    class: u32,
    property: u32,
    write: bool,
) -> Option<FieldAccessorShape> {
    let owner = ir.classes.get(class as usize)?;
    let property_index = property;
    let property = owner.properties.get(property as usize)?;
    let field_index = property.backing_field? as usize;
    let field = owner.fields.get(field_index)?;
    let internal = owner.fq_name.render();
    let field_ty = jvm_value_ty(&field.ty);
    let field_descriptor = type_descriptor(field_ty);
    let name = if write {
        member_property_accessor_name(&property_setter_name(&property.name), false)
    } else {
        member_property_accessor_name(&property_getter_name(&property.name), false)
    };
    // A named object's field is static: its bridge takes no instance and carries the
    // property's JVM type.
    let is_static = super::static_storage(ir, owner);
    let (receiver, carried) = if is_static {
        let carried = declared_property_accessor_jvm(ir, owner, property_index, field);
        (String::new(), type_descriptor(carried))
    } else {
        (format!("L{internal};"), field_descriptor.clone())
    };
    let descriptor = if write {
        format!("({receiver}{carried})V")
    } else {
        format!("({receiver}){carried}")
    };
    Some(FieldAccessorShape {
        name,
        descriptor,
        internal,
        field_name: instance_field_jvm_name(ir, run, owner, field_index),
        field_descriptor,
        field_ty,
        words: slot_words(field_ty),
        is_static,
    })
}

/// The `invokestatic` of a private backing field's accessor, when `reader` is not the field's
/// class and [`StaticAccessorPlan`] published that accessor. `None` for `reader` asks for the
/// accessor when the field is private: a class that is not the owner, and an inline template that
/// must not name its own private field. A private field whose property has a getter stays a direct
/// load unless the plan published `access$get<X>$p`.
/// A read or write of one class's backing field, by the class and field indices.
#[derive(Clone, Copy)]
pub(super) struct BackingFieldAccess {
    pub(super) class: u32,
    pub(super) field: u32,
    pub(super) write: bool,
}

pub(super) fn cross_class_backing_field_accessor_shape(
    ir: &IrFile,
    run: &EmitRun,
    plan: &StaticAccessorPlan,
    reader: Option<StaticOwner>,
    BackingFieldAccess {
        class,
        field,
        write,
    }: BackingFieldAccess,
) -> Option<(StaticOwner, FieldAccessorShape)> {
    let class_decl = ir.classes.get(class as usize)?;
    if reader == Some(StaticOwner::Class(class_decl.fq_name)) {
        return None;
    }
    let field_decl = class_decl.fields.get(field as usize)?;
    if !field_decl.is_private() || field_decl.is_interface_delegate() {
        return None;
    }
    let property = class_decl
        .properties
        .iter()
        .position(|property| property.backing_field == Some(field))? as u32;
    let owner = StaticOwner::Class(class_decl.fq_name);
    let accessor = if write {
        StaticAccessor::FieldSetter { class, property }
    } else {
        StaticAccessor::FieldGetter { class, property }
    };
    if !plan.declares(owner, accessor) {
        return None;
    }
    Some((
        owner,
        field_accessor_shape(ir, run, class, property, write)?,
    ))
}

/// The accessors one static owner declares.
struct Accessor<'a> {
    ir: &'a IrFile,
    run: &'a EmitRun,
    owner: StaticOwner,
    facade: &'a str,
    declaration_line: u32,
    flags: u16,
}

/// The bridge another class uses for private member property `property`. A source-declared
/// accessor is `access$getX` / `access$setX` and carries that accessor's JVM type; a plain field
/// is `access$getX$p` / `access$setX$p`. A named object's plain backing field is static, so its
/// bridge takes no instance. A declared accessor, and every instance field, still receives the owner.
pub(super) fn member_property_access_bridge(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    owner: TypeName,
    property_index: u32,
    value: &str,
    read: bool,
) -> krusty::jvm::inline::PropertyAccess {
    let property = &class.properties[property_index as usize];
    let owner_spelling = owner.render();
    let declared_accessor = if read {
        property.getter.is_some()
    } else {
        property.setter.is_some()
    };
    let static_field = !declared_accessor && super::static_storage(ir, class);
    let exposed = property
        .backing_field
        .and_then(|index| class.fields.get(index as usize))
        .map(|field| {
            type_descriptor(declared_property_accessor_jvm(
                ir,
                class,
                property_index,
                field,
            ))
        })
        .unwrap_or_else(|| value.to_string());
    let carried = if declared_accessor {
        exposed.as_str()
    } else {
        value
    };
    let descriptor = if read {
        if static_field {
            format!("(){exposed}")
        } else {
            format!("(L{owner_spelling};){carried}")
        }
    } else if static_field {
        format!("({exposed})V")
    } else {
        format!("(L{owner_spelling};{carried})V")
    };
    let accessor = if read {
        property_getter_name(&property.name)
    } else {
        property_setter_name(&property.name)
    };
    let inline_uninitialized_guard = (read && !declared_accessor)
        .then_some(property.backing_field)
        .flatten()
        .and_then(|field| class.fields.get(field as usize))
        .filter(|field| field.is_lateinit())
        .map(|_| property.name.clone());
    krusty::jvm::inline::PropertyAccess::AccessBridge {
        owner,
        name: member_property_accessor_name(&accessor, declared_accessor),
        descriptor,
        takes_receiver: !static_field,
        inline_uninitialized_guard,
    }
}

impl Accessor<'_> {
    /// `access$get<X>`: call the private property's source-declared getter.
    fn member_getter(&self, class: u32, property: u32, cw: &mut ClassWriter) {
        let ir = self.ir;
        let owner = &ir.classes[class as usize];
        let property = &owner.properties[property as usize];
        let internal = owner.fq_name.render();
        let getter = property
            .getter
            .expect("a member getter bridge calls a declared getter");
        super::access_bridges::emit_private_member_access_bridge(
            ir,
            getter,
            &internal,
            cw,
            owner.is_interface,
            self.declaration_line,
        );
    }

    /// `access$set<X>`: call the private property's source-declared setter.
    fn member_setter(&self, class: u32, property: u32, cw: &mut ClassWriter) {
        let ir = self.ir;
        let owner = &ir.classes[class as usize];
        let property = &owner.properties[property as usize];
        let internal = owner.fq_name.render();
        let setter = property
            .setter
            .expect("a member setter bridge calls a declared setter");
        super::access_bridges::emit_private_member_access_bridge(
            ir,
            setter,
            &internal,
            cw,
            owner.is_interface,
            self.declaration_line,
        );
    }

    /// `access$get<X>$p`: read the backing field. The property's getter is what contains a nested
    /// `field` use, so this accessor must not call it. A named object's plain field is static:
    /// its bridge takes no receiver and uses `getstatic`.
    fn field_getter(&self, class: u32, property: u32, cw: &mut ClassWriter) {
        if self.emit_static_plain_field(class, property, false, cw) {
            return;
        }
        let access = field_accessor_shape(self.ir, self.run, class, property, false)
            .expect("a planned field getter must retain its backing field");
        let mut code = CodeBuilder::new(1);
        code.mark_line(self.declaration_line);
        code.aload(0);
        let field_ref = cw.fieldref(
            &access.internal,
            &access.field_name,
            &access.field_descriptor,
        );
        code.getfield(field_ref, access.words as i32);
        emit_return(access.field_ty, &mut code);
        code.ensure_locals(1);
        code.link();
        cw.add_method(self.flags, &access.name, &access.descriptor, &code);
        cw.set_method_debug(
            &access.name,
            &access.descriptor,
            None,
            &[("$this".to_string(), format!("L{};", access.internal), 0)],
        );
    }

    /// `access$set<X>$p`: write the backing field, without calling a declared setter. A named
    /// object's plain field is static: its bridge takes no receiver and uses `putstatic`.
    fn field_setter(&self, class: u32, property: u32, cw: &mut ClassWriter) {
        if self.emit_static_plain_field(class, property, true, cw) {
            return;
        }
        let access = field_accessor_shape(self.ir, self.run, class, property, true)
            .expect("a planned field setter must retain its backing field");
        let mut code = CodeBuilder::new(1 + access.words);
        code.mark_line(self.declaration_line);
        code.aload(0);
        load(access.field_ty, 1, &mut code);
        let field_ref = cw.fieldref(
            &access.internal,
            &access.field_name,
            &access.field_descriptor,
        );
        code.putfield(field_ref, access.words as i32);
        code.ret_void();
        code.ensure_locals(1 + access.words);
        code.link();
        cw.add_method(self.flags, &access.name, &access.descriptor, &code);
        cw.set_method_debug(
            &access.name,
            &access.descriptor,
            None,
            &[
                ("$this".to_string(), format!("L{};", access.internal), 0),
                ("<set-?>".to_string(), access.field_descriptor, 1),
            ],
        );
    }

    /// Receiverless `getstatic` / `putstatic` bridge for a named object's private backing field.
    /// The bridge touches the field even when the property declares that accessor: the use is
    /// inside it. Returns whether this property took the static path.
    fn emit_static_plain_field(
        &self,
        class: u32,
        property: u32,
        write: bool,
        cw: &mut ClassWriter,
    ) -> bool {
        let ir = self.ir;
        let owner = &ir.classes[class as usize];
        let property_index = property;
        let property = &owner.properties[property as usize];
        if !super::static_storage(ir, owner) {
            return false;
        }
        let field = &owner.fields[property
            .backing_field
            .expect("a bridged member property has a backing field")
            as usize];
        let internal = owner.fq_name.render();
        let field_ty = jvm_value_ty(&field.ty);
        let field_descriptor = type_descriptor(field_ty);
        let ty = declared_property_accessor_jvm(ir, owner, property_index, field);
        let physical = instance_field_jvm_name(
            ir,
            self.run,
            owner,
            property
                .backing_field
                .expect("a bridged member property has a backing field") as usize,
        );
        if write {
            let name = format!("access${}$p", property_setter_name(&property.name));
            let descriptor = format!("({})V", type_descriptor(ty));
            reserve_signature(cw, &name, &descriptor);
            let words = slot_words(ty);
            let mut code = CodeBuilder::new(words);
            code.mark_line(self.declaration_line);
            load(ty, 0, &mut code);
            emit_backing_field_write_adaptation(ir, cw, &mut code, property, ty, field_ty);
            let field_ref = cw.fieldref(&internal, &physical, &field_descriptor);
            code.putstatic(field_ref, slot_words(field_ty) as i32);
            code.ret_void();
            cw.seed_utf8("<set-?>");
            code.ensure_locals(words);
            code.link();
            cw.add_method(self.flags, &name, &descriptor, &code);
            cw.set_method_debug(
                &name,
                &descriptor,
                None,
                &[("<set-?>".to_string(), type_descriptor(ty), 0)],
            );
        } else {
            let name = format!("access${}$p", property_getter_name(&property.name));
            let descriptor = format!("(){}", type_descriptor(ty));
            reserve_signature(cw, &name, &descriptor);
            let mut code = CodeBuilder::new(0);
            code.mark_line(self.declaration_line);
            let field_ref = cw.fieldref(&internal, &physical, &field_descriptor);
            code.getstatic(field_ref, slot_words(field_ty) as i32);
            emit_backing_field_read_adaptation(ir, cw, &mut code, property, field_ty, ty);
            emit_return(ty, &mut code);
            code.ensure_locals(0);
            code.link();
            cw.add_method(self.flags, &name, &descriptor, &code);
        }
        true
    }

    fn getter(&self, index: u32, cw: &mut ClassWriter) {
        let property = &self.ir.statics[index as usize];
        let ty = jvm_declared_ty(&property.ty);
        let descriptor = format!("(){}", type_descriptor(ty));
        let name = format!("access${}$p", property_getter_name(&property.name));
        reserve_signature(cw, &name, &descriptor);
        let mut code = CodeBuilder::new(0);
        code.mark_line(self.declaration_line);
        let field = self.field(index, ty, cw);
        code.getstatic(field, slot_words(ty) as i32);
        emit_return(ty, &mut code);
        code.ensure_locals(0);
        code.link();
        cw.add_method(self.flags, &name, &descriptor, &code);
    }

    /// `access$get<Companion>$p`: read `holder`'s `Companion` field.
    fn companion_instance(
        &self,
        companion: TypeName,
        holder: TypeName,
        field: &str,
        cw: &mut ClassWriter,
    ) {
        let StaticOwner::Class(owner) = self.owner else {
            unreachable!("a companion field accessor is declared by a class");
        };
        let (name, descriptor) =
            super::companion_field::companion_instance_accessor(owner, holder, companion, field);
        reserve_signature(cw, &name, &descriptor);
        let mut code = CodeBuilder::new(0);
        code.mark_line(self.declaration_line);
        let field = cw.fieldref(
            &holder.render(),
            field,
            &format!("L{};", companion.render()),
        );
        code.getstatic(field, 1);
        code.areturn();
        code.ensure_locals(0);
        code.link();
        cw.add_method(self.flags, &name, &descriptor, &code);
    }

    fn setter(&self, index: u32, cw: &mut ClassWriter) {
        let property = &self.ir.statics[index as usize];
        let ty = jvm_declared_ty(&property.ty);
        let descriptor = format!("({})V", type_descriptor(ty));
        let name = format!("access${}$p", property_setter_name(&property.name));
        reserve_signature(cw, &name, &descriptor);
        let words = slot_words(ty);
        let mut code = CodeBuilder::new(words);
        code.mark_line(self.declaration_line);
        load(ty, 0, &mut code);
        let field = self.field(index, ty, cw);
        code.putstatic(field, words as i32);
        code.ret_void();
        cw.seed_utf8("<set-?>");
        code.ensure_locals(words);
        code.link();
        cw.add_method(self.flags, &name, &descriptor, &code);
        cw.set_method_debug(
            &name,
            &descriptor,
            None,
            &[("<set-?>".to_string(), type_descriptor(ty), 0)],
        );
    }

    /// `access$get<X>$cp`: the outer class's read of a hoisted companion field. Its name and
    /// descriptor intern before the body's field reference.
    fn hoisted_getter(&self, index: u32, cw: &mut ClassWriter) {
        let ty = jvm_declared_ty(&self.ir.statics[index as usize].ty);
        let (name, descriptor) =
            super::declared_property_access::hoisted_bridge_shape(self.ir, index, false);
        cw.reserve_method_name(&name);
        cw.seed_utf8(&descriptor);
        let mut code = CodeBuilder::new(0);
        code.mark_line(self.declaration_line);
        let field = self.field(index, ty, cw);
        code.getstatic(field, slot_words(ty) as i32);
        emit_return(ty, &mut code);
        code.ensure_locals(0);
        code.link();
        cw.add_method(self.flags, &name, &descriptor, &code);
    }

    /// `access$set<X>$cp`: the outer class's write of a hoisted companion field. The body interns
    /// the field reference before the `<set-?>` LocalVariableTable name, matching kotlinc's visit.
    fn hoisted_setter(&self, index: u32, cw: &mut ClassWriter) {
        let ty = jvm_declared_ty(&self.ir.statics[index as usize].ty);
        let (name, descriptor) =
            super::declared_property_access::hoisted_bridge_shape(self.ir, index, true);
        cw.reserve_method_name(&name);
        cw.seed_utf8(&descriptor);
        let words = slot_words(ty);
        let mut code = CodeBuilder::new(words);
        code.mark_line(self.declaration_line);
        load(ty, 0, &mut code);
        let field = self.field(index, ty, cw);
        code.putstatic(field, words as i32);
        code.ret_void();
        code.ensure_locals(words);
        code.link();
        cw.add_method(self.flags, &name, &descriptor, &code);
        cw.set_method_debug(
            &name,
            &descriptor,
            None,
            &[("<set-?>".to_string(), type_descriptor(ty), 0)],
        );
    }

    /// The field the bridge reads or writes: on its owner, or for an interface's stored block
    /// property, on the interface's storage class.
    fn field(&self, index: u32, ty: Ty, cw: &mut ClassWriter) -> u16 {
        cw.fieldref(
            &super::companion_blocks::storage_class(
                self.ir,
                index,
                &self.owner.internal_name(self.facade),
            ),
            self.ir.static_field_jvm_name(index),
            &type_descriptor(ty),
        )
    }

    /// The bridge to a private member function: a static one is called directly, an instance one
    /// on the receiver the bridge takes first.
    fn private_member(&self, function: u32, cw: &mut ClassWriter) {
        let owner = self.owner.internal_name(self.facade);
        let interface = self.owner.is_interface(self.ir);
        if self.ir.functions[function as usize].is_static
            || super::jvm_static_members::singleton_static_owner(self.ir, function).is_some()
        {
            super::access_bridges::emit_function_reference_access_bridge(
                self.ir,
                function,
                &owner,
                cw,
                interface,
                self.declaration_line,
            );
        } else {
            super::access_bridges::emit_private_member_access_bridge(
                self.ir,
                function,
                &owner,
                cw,
                interface,
                self.declaration_line,
            );
        }
    }

    fn function(&self, function: u32, cw: &mut ClassWriter) {
        let ir = self.ir;
        let target = &ir.functions[function as usize];
        let suspend = ir.suspend_funs.contains(&function);
        let line = self.declaration_line;
        let parameters = jvm_function_params(ir, function);
        let result = jvm_declared_ty(&target.ret);
        let descriptor = method_descriptor(&parameters, result);
        let name = format!("access${}", ir.accessor_base_name(function));
        // One accessor per target: a function whose emission-built state machine re-enters it
        // through `access$<name>` already has it.
        if cw.declares_method(&name, &descriptor) {
            return;
        }
        reserve_signature(cw, &name, &descriptor);
        let words: u16 = parameters.iter().map(|ty| slot_words(*ty)).sum();
        let mut code = CodeBuilder::new(words);
        if suspend && line != 0 {
            code.mark_line(line);
        }
        let mut slot = 0u16;
        let mut locals = Vec::new();
        let names = crate::parameter_names::access_bridge_locals(ir, function, &parameters);
        for (ordinal, &ty) in parameters.iter().enumerate() {
            load(ty, slot, &mut code);
            if let Some(local) = names
                .as_ref()
                .and_then(|names| names.get(ordinal).cloned().flatten())
            {
                locals.push((local, type_descriptor(ty), slot));
            }
            slot += slot_words(ty);
        }
        // An ordinary accessor maps the forwarding call after its operands are loaded. Coroutine
        // lowering maps a suspend accessor's whole generated body to its generated owner's
        // declaration line (the file facade for a lifted local), not the target's source line.
        if !suspend && line != 0 {
            code.mark_line(line);
        }
        let method = static_methodref(cw, ir, self.facade, self.owner, &target.name, &descriptor);
        code.invokestatic(method, words as i32, slot_words(result) as i32);
        emit_return(result, &mut code);
        code.ensure_locals(words);
        code.link();
        // The accessor forwards the target's parameters unchanged, so a trailing `vararg` stays
        // one, as kotlinc's accessor keeps it (`access$describe$count(String...)`).
        let flags = self.flags | super::method_access::varargs_access(ir, function);
        cw.add_method(flags, &name, &descriptor, &code);
        cw.set_method_debug(&name, &descriptor, None, &locals);
    }

    /// `access$<name>$default`, forwarding to a private declaration's `$default` bridge when an
    /// inline function exports a default-argument call of it.
    fn default_bridge(&self, function: u32, cw: &mut ClassWriter) {
        let ir = self.ir;
        let target = &ir.functions[function as usize];
        let singleton = super::jvm_static_members::singleton_static_owner(ir, function);
        let takes_dispatch_receiver = matches!(self.owner, StaticOwner::Class(_))
            && !target.is_static
            && !ir.class_static_local_functions.contains_key(&function)
            && singleton.is_none();
        let owner_ty = Ty::obj(&self.owner.internal_name(self.facade));
        let real_params = jvm_function_params(ir, function);
        let ret = jvm_declared_ty(&target.ret);
        let mask_count = if target.is_static
            || matches!(self.owner, StaticOwner::Facade)
            || ir.class_static_local_functions.contains_key(&function)
        {
            super::method_defaults::default_stub_mask_count(ir, function)
        } else {
            let receiver_offset = usize::from(ir.extension_receiver_fns.contains(&function));
            let logical_param_count = real_params
                .len()
                .checked_sub(receiver_offset)
                .expect("an extension receiver is a leading physical parameter");
            super::default_mask_count(logical_param_count)
        };
        let marker = if !takes_dispatch_receiver && singleton.is_none() {
            super::method_defaults::static_default_stub_marker(ir, function)
        } else {
            Ty::obj("java/lang/Object")
        };

        let mut parameters = Vec::new();
        let mut locals = Vec::new();
        let mut slot = 0u16;
        if takes_dispatch_receiver {
            parameters.push(owner_ty);
            locals.push(("$this".to_string(), type_descriptor(owner_ty), slot));
            slot += slot_words(owner_ty);
        }
        let names = crate::parameter_names::access_bridge_locals(ir, function, &real_params);
        for (ordinal, &physical) in real_params.iter().enumerate() {
            let ty = super::method_defaults::stub_parameter_type(ir, function, ordinal, physical);
            parameters.push(ty);
            if let Some(local) = names
                .as_ref()
                .and_then(|names| names.get(ordinal).cloned().flatten())
            {
                locals.push((local, type_descriptor(ty), slot));
            }
            slot += slot_words(ty);
        }
        for mask in 0..mask_count {
            parameters.push(Ty::Int);
            locals.push((format!("$mask{mask}"), "I".to_string(), slot));
            slot += 1;
        }
        parameters.push(marker);
        locals.push(("$handler".to_string(), type_descriptor(marker), slot));
        slot += slot_words(marker);

        let stub_name = format!("{}$default", target.name);
        let name = format!("access${stub_name}");
        let descriptor = method_descriptor(&parameters, ret);
        if cw.declares_method(&name, &descriptor) {
            return;
        }
        reserve_signature(cw, &name, &descriptor);
        let mut code = CodeBuilder::new(slot);
        let mut load_slot = 0u16;
        for &ty in &parameters {
            load(ty, load_slot, &mut code);
            load_slot += slot_words(ty);
        }
        if self.declaration_line != 0 {
            code.mark_line(self.declaration_line);
        }
        let method = static_methodref(cw, ir, self.facade, self.owner, &stub_name, &descriptor);
        code.invokestatic(method, slot as i32, slot_words(ret) as i32);
        emit_return(ret, &mut code);
        code.ensure_locals(slot);
        code.link();
        cw.add_method(self.flags, &name, &descriptor, &code);
        cw.set_method_debug(&name, &descriptor, None, &locals);
    }
}

/// Intern an accessor's name and descriptor before its body, as kotlinc visits a method.
fn reserve_signature(cw: &mut ClassWriter, name: &str, descriptor: &str) {
    cw.reserve_method_name(name);
    cw.reserve_descriptor(descriptor);
}
