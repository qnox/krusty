//! Exact callable identities in one stateful Wasm module.
//!
//! Source-module declarations use the frontend's stable [`CallableId`] while that module is being
//! lowered. Dependency declarations additionally publish their exact KLIB module plus declaration
//! signature, which survives independent analysis and is the only key an external call may use.
//! Wasm indices never come from a declaration spelling.

use krusty::fx_hash::{HashMap, HashSet};

use krusty::backend::instance_links::InstanceEntry;
use krusty::backend::module_links::ModuleLinks;
use krusty::backend::{
    CheckedBackendCallables, DependencyClassifier, DependencyExportSignatures,
    DependencyFunctionSignature, DependencyMemberReceiver, KlibDependencyCallable,
    SingletonExtensionUnreadReceiver, SingletonMemberReceiver,
};
use krusty::fir::{CallableId, ExternalCallableId, PropertyId, ResolvedFunctionOverrideTarget};
use krusty::ir::{Callee, ExprId, IrExpr, IrFile, IrSuperCallKind};

use super::super::encode::Module;
use super::lower::Unsupported;

/// Whether checked common IR authenticated a singleton *member* call edge. The receiver
/// expression's syntax is deliberately irrelevant: generated dependency support may forward the
/// singleton through a parameter or local while retaining the exact per-expression fact. The
/// frozen callable kind prevents a receiver-reading extension with the same edge fact from being
/// routed through the member ABI after its unread-extension optimization does not apply.
pub(super) fn authenticated_singleton_member_call(
    dispatch_receiver: Option<ExprId>,
    has_dispatch_fact: bool,
    member: bool,
) -> bool {
    member && dispatch_receiver.is_some() && has_dispatch_fact
}

#[derive(Default)]
pub(super) struct CallableRegistry {
    source_module: Option<String>,
    module: HashMap<CallableId, u32>,
    /// The body of each interface property accessor of the module, by property and whether it is
    /// the setter.
    module_accessors: HashMap<(PropertyId, bool), u32>,
    module_defaults: HashMap<CallableId, u32>,
    dependencies: HashMap<KlibDependencyCallable, u32>,
    /// The default entry of each published declaration that declares a default.
    dependency_defaults: HashMap<KlibDependencyCallable, u32>,
    /// The published declarations with no body, whose default entry is all a module defines.
    dependency_entry_only: HashSet<KlibDependencyCallable>,
    /// The published declarations the host realizes as JavaScript: a call of one is the import's.
    dependency_host_realized: HashSet<KlibDependencyCallable>,
    /// The dispatching entry of each published overridable member.
    dependency_dispatches: HashMap<KlibDependencyCallable, u32>,
    signatures: HashMap<KlibDependencyCallable, DependencyFunctionSignature>,
    member_receivers: HashMap<KlibDependencyCallable, DependencyMemberReceiver>,
    singleton_member_receivers: HashMap<KlibDependencyCallable, SingletonMemberReceiver>,
    singleton_extension_unread_receivers:
        HashMap<KlibDependencyCallable, SingletonExtensionUnreadReceiver>,
    /// The entry answering each object's instance, each enum constant and each enum's `values()`
    /// and `valueOf`, linked by the instance (see `krusty::backend::instance_links`).
    instances: ModuleLinks<InstanceEntry, u32>,
}

pub(super) struct FileCallTargets {
    module: HashMap<CallableId, u32>,
    /// The interface property accessor bodies of other files that a lambda converted to a
    /// functional interface of this file answers.
    module_accessors: HashMap<(PropertyId, bool), u32>,
    module_defaults: HashMap<CallableId, u32>,
    external: HashMap<ExternalCallableId, u32>,
    external_defaults: HashMap<ExternalCallableId, u32>,
    /// The ABI of each default entry, which is its provider declaration's own.
    external_default_signatures: HashMap<ExternalCallableId, DependencyFunctionSignature>,
    external_dispatches: HashMap<ExternalCallableId, u32>,
    /// The dependency declarations the host realizes as JavaScript, which no dispatch table holds.
    host_realized: HashSet<ExternalCallableId>,
    /// The published body of each dependency interface member an ordinary call dispatches
    /// through: the implementation of every class that does not override it.
    interface_defaults: HashMap<ExternalCallableId, u32>,
    signatures: HashMap<ExternalCallableId, DependencyFunctionSignature>,
    member_receivers: HashMap<ExternalCallableId, DependencyMemberReceiver>,
    singleton_member_receivers: HashMap<ExternalCallableId, SingletonMemberReceiver>,
    singleton_extension_unread_receivers:
        HashMap<ExternalCallableId, SingletonExtensionUnreadReceiver>,
    /// The entry of each object instance and enum constant of another file this file reads.
    instances: HashMap<InstanceEntry, u32>,
}

impl CallableRegistry {
    /// Begin (or continue) one source module. `CallableId` belongs to one analysis and therefore
    /// cannot cross this boundary; exact module-qualified KLIB identities remain program-wide.
    pub(super) fn enter_source_module(&mut self, module_name: &str) {
        if self.source_module.as_deref() != Some(module_name) {
            self.source_module = Some(module_name.to_owned());
            self.module.clear();
            self.module_accessors.clear();
            self.module_defaults.clear();
        }
    }

    /// Link the entry answering each object instance and enum constant this file realizes,
    /// reusing the index a read in an earlier file reserved. [`Self::declare_file`] declares each
    /// entry there.
    pub(super) fn link_instances(
        &mut self,
        exports: &DependencyExportSignatures,
        wasm: &mut Module,
    ) -> Result<Vec<(krusty::ir::FunId, u32)>, Unsupported> {
        krusty::backend::instance_links::link_entries(exports, &mut self.instances, || {
            wasm.declare()
        })
        .map_err(str::to_owned)
    }

    /// The instances a read reserved an entry for and no file of the module defined.
    pub(super) fn check_links(&self) -> Result<(), Unsupported> {
        // Boundary conversion for a diagnostic.
        match self.instances.undefined().next() {
            Some(InstanceEntry::EnumConstant(constant)) => Err(format!(
                "an enum constant (`{}.{}`) without its declaring file's entry",
                constant.classifier.render().replace('/', "."),
                constant.name
            )),
            Some(InstanceEntry::EnumMember { classifier, member }) => Err(format!(
                "the {} of an enum (`{}`) without its declaring file's entry",
                member.source_name(),
                classifier.render().replace('/', ".")
            )),
            Some(InstanceEntry::Object(classifier)) => Err(format!(
                "an object (`{}`) without its declaring file's entry",
                classifier.render().replace('/', ".")
            )),
            Some(InstanceEntry::Constructor { .. }) => {
                Err("a constructor without its declaring file's entry".to_owned())
            }
            Some(InstanceEntry::ConstructorDefaults { .. }) => Err(
                "a constructor's default-argument entry without its declaring file's entry"
                    .to_owned(),
            ),
            Some(InstanceEntry::TypeTest(classifier)) => Err(format!(
                "a type test against a class (`{}`) without its declaring file's entry",
                classifier.render().replace('/', ".")
            )),
            Some(InstanceEntry::DependencySupport(_)) => {
                Err("a dependency support entry without its declaring unit's entry".to_owned())
            }
            None => Ok(()),
        }
    }

    /// Declare every emitted function defined by `ir`, reusing an index reserved by an earlier
    /// cross-file call, or `linked` to an instance ([`Self::link_instances`]). Every checked callable identity that realizes the same `FunId` binds to
    /// that index, and so does every identity a default-argument entry is published under. An
    /// inline-only function is a cloning template, not a declaration, and therefore receives no
    /// Wasm index and binds no callable identity.
    pub(super) fn declare_file(
        &mut self,
        ir: &IrFile,
        wasm: &mut Module,
        linked: &[(krusty::ir::FunId, u32)],
    ) -> Result<Vec<Option<u32>>, Unsupported> {
        let mut identities = vec![Vec::new(); ir.functions.len()];
        for (&callable, &function) in &ir.checked_callable_functions {
            let Some(targets) = identities.get_mut(function as usize) else {
                return Err("an invalid source callable identity".to_string());
            };
            targets.push(callable);
        }
        let mut accessor_identities = vec![None; ir.functions.len()];
        for (function, property, setter) in
            krusty::backend::class_tables::planned_itable::interface_accessor_bodies(ir)
        {
            accessor_identities[function as usize] = Some((property, setter));
        }
        let mut default_identities = vec![Vec::new(); ir.functions.len()];
        for (&declaration, &entry) in &ir.default_entries {
            let Some(targets) = default_identities.get_mut(entry as usize) else {
                return Err("an invalid default-argument entry".to_string());
            };
            *targets = krusty::backend::default_arguments::published_identities(ir, declaration);
        }

        let mut declared = HashSet::default();
        identities
            .into_iter()
            .zip(default_identities)
            .zip(accessor_identities)
            .enumerate()
            .map(|(function, ((targets, default_targets), accessor))| {
                if ir
                    .inline_only_fns
                    .contains(&(function as krusty::ir::FunId))
                {
                    if targets.iter().any(|target| {
                        self.module
                            .get(target)
                            .is_some_and(|&index| !wasm.function_is_defined(index))
                    }) {
                        return Err(
                            "a source call reserved an inline-only Wasm function".to_string()
                        );
                    }
                    return Ok(None);
                }
                // A member of a local or anonymous class is reachable from no other file, and an
                // inline function that declares the class clones it into each file it is expanded
                // into, where the clone realizes the template's callables again. Each file binds
                // those identities to its own clone, never to an earlier file's.
                let file_local = ir.functions[function]
                    .dispatch_receiver
                    .and_then(|owner| ir.class_id_by_name(owner))
                    .is_some_and(|class| {
                        krusty::backend::is_declared_in_executable_code(ir, class)
                    });
                if file_local {
                    for target in &targets {
                        if self
                            .module
                            .get(target)
                            .is_some_and(|&index| wasm.function_is_defined(index))
                        {
                            self.module.remove(target);
                        }
                    }
                }
                let mut reserved = targets
                    .iter()
                    .filter_map(|target| self.module.get(target).copied())
                    .chain(
                        linked
                            .iter()
                            .filter(|(entry, _)| *entry as usize == function)
                            .map(|&(_, index)| index),
                    )
                    .chain(
                        default_targets
                            .iter()
                            .filter_map(|target| self.module_defaults.get(target).copied()),
                    )
                    .chain(accessor.and_then(|key| self.module_accessors.get(&key).copied()));
                let index = reserved.next().unwrap_or_else(|| wasm.declare());
                if reserved.any(|other| other != index) {
                    return Err(
                        "two source callable identities reserved different Wasm functions"
                            .to_string(),
                    );
                }
                if wasm.function_is_defined(index) || !declared.insert(index) {
                    return Err("a callable realized by two functions".to_string());
                }
                for target in targets {
                    self.module.insert(target, index);
                }
                for target in default_targets {
                    self.module_defaults.insert(target, index);
                }
                if let Some(key) = accessor {
                    self.module_accessors.insert(key, index);
                }
                Ok(Some(index))
            })
            .collect()
    }

    /// Resolve every direct cross-file/dependency call before a body is emitted. A source target
    /// may reserve a forward function index; a dependency target must already have been published
    /// by an earlier source module.
    pub(super) fn file_calls(
        &mut self,
        ir: &IrFile,
        callables: &CheckedBackendCallables,
        module_facts: &krusty::backend::BackendModuleFacts,
        classifiers: &dyn krusty::backend::BackendClassifierSource,
        classes: &super::laid_out_classes::LaidOutClasses,
        wasm: &mut Module,
    ) -> Result<FileCallTargets, Unsupported> {
        let mut targets = FileCallTargets {
            module: HashMap::default(),
            module_accessors: HashMap::default(),
            module_defaults: HashMap::default(),
            external: HashMap::default(),
            host_realized: HashSet::default(),
            external_defaults: HashMap::default(),
            external_default_signatures: HashMap::default(),
            external_dispatches: HashMap::default(),
            interface_defaults: HashMap::default(),
            signatures: HashMap::default(),
            member_receivers: HashMap::default(),
            singleton_member_receivers: HashMap::default(),
            singleton_extension_unread_receivers: HashMap::default(),
            instances: {
                let mut reads = krusty::backend::instance_links::link_reads(
                    ir,
                    module_facts,
                    &mut self.instances,
                    || wasm.declare(),
                );
                reads.extend(krusty::backend::instance_links::link_constructor_reads(
                    ir,
                    self.source_module.as_deref().unwrap_or_default(),
                    module_facts,
                    &mut self.instances,
                    || wasm.declare(),
                ));
                reads.extend(krusty::backend::instance_links::link_type_test_reads(
                    ir,
                    module_facts,
                    classifiers,
                    &mut self.instances,
                    || wasm.declare(),
                ));
                reads
            },
        };
        for expression in krusty::ir::emitted_body_roots(ir)
            .into_iter()
            .flat_map(|root| krusty::ir::value_namespace_expressions(ir, root))
        {
            let accessor_call;
            let (callee, dispatch_receiver) = match ir.expr(expression) {
                IrExpr::Call {
                    callee,
                    dispatch_receiver,
                    ..
                } => (&**callee, *dispatch_receiver),
                // Another module's class is constructed through the entry its module exports
                // under the constructor's identity (see `backend::construction_entries`).
                IrExpr::New {
                    external_target: Some(target),
                    defaults,
                    ..
                } => {
                    let Some(identity) = callables
                        .callable(*target)
                        .and_then(|callable| callable.dependency_callable.as_ref())
                    else {
                        continue;
                    };
                    let Some(&index) = self.dependencies.get(identity) else {
                        continue;
                    };
                    // A construction leaving arguments out is realized only through the default
                    // entry its module exports under the constructor's identity.
                    let default_entry = self.dependency_defaults.get(identity).copied();
                    if !defaults.is_empty() && default_entry.is_none() {
                        continue;
                    }
                    targets.external.insert(*target, index);
                    let signature = self.signatures.get(identity).ok_or_else(|| {
                        "an emitted dependency constructor without its declared signature"
                            .to_owned()
                    })?;
                    targets.signatures.insert(*target, signature.clone());
                    if let Some(entry) = default_entry {
                        targets.external_defaults.insert(*target, entry);
                        targets
                            .external_default_signatures
                            .insert(*target, signature.clone());
                    }
                    continue;
                }
                // A lambda converted to a `fun interface` is an instance of it, so the bodies of
                // the interface's inherited defaults of this module are the object's members.
                IrExpr::Lambda {
                    sam: Some(target), ..
                } => {
                    for frame in &target.default_methods {
                        match frame.method {
                            Some(krusty::ir::IrSamMethod::Module(callable)) => {
                                targets
                                    .module
                                    .insert(callable, self.module_index(callable, wasm));
                            }
                            // A dependency interface's default runs through the body its module
                            // published.
                            Some(krusty::ir::IrSamMethod::External(declaration)) => {
                                if let Some(&index) = callables
                                    .sam_declaration(declaration)
                                    .and_then(|fact| fact.dependency_callable.as_ref())
                                    .and_then(|identity| self.dependencies.get(identity))
                                {
                                    targets.external.insert(declaration, index);
                                }
                            }
                            _ => {}
                        }
                    }
                    continue;
                }
                IrExpr::Checked(operation) => {
                    let Some(access) = callables.dependency_accessor(operation) else {
                        continue;
                    };
                    if access.receiver.is_some()
                        && access.dispatches()
                        && !access.callable.is_member_extension()
                        && !super::lower::library_members::target_owns_call(
                            ir,
                            callables,
                            expression,
                            access.callable,
                        )
                    {
                        let role = if access.writes() {
                            super::lower::library_members::MemberRole::Setter
                        } else {
                            super::lower::library_members::MemberRole::Getter
                        };
                        if let Some(member) = super::lower::library_members::published_class::select(
                            access.callable,
                            role,
                            || access.callee().map_err(str::to_owned),
                            (ir, expression),
                            classifiers,
                            classes,
                            wasm,
                        ) {
                            member?;
                            continue;
                        }
                    }
                    if !access
                        .callable
                        .dependency_callable
                        .as_ref()
                        .is_some_and(|identity| self.dependencies.contains_key(identity))
                    {
                        continue;
                    }
                    accessor_call = access.callee().map_err(str::to_owned)?;
                    (&accessor_call, access.receiver)
                }
                _ => continue,
            };
            match callee {
                Callee::Module { target, .. } if dispatch_receiver.is_none() => {
                    targets
                        .module
                        .insert(*target, self.module_index(*target, wasm));
                }
                Callee::CrossFile {
                    module_target: Some(target),
                    ..
                } if dispatch_receiver.is_none() => {
                    targets
                        .module
                        .insert(*target, self.module_index(*target, wasm));
                }
                Callee::ModuleDefaultEntry { provider, .. } if dispatch_receiver.is_none() => {
                    targets
                        .module_defaults
                        .insert(*provider, self.module_default_index(*provider, wasm));
                }
                // `super.f()` of a dependency class's method runs that declaration's own body,
                // through the entry its module exports under the selected identity.
                Callee::Super {
                    declaration: Some(ResolvedFunctionOverrideTarget::External(target)),
                    kind: IrSuperCallKind::Function,
                    ..
                } => {
                    let Some(identity) = callables
                        .callable(*target)
                        .and_then(|callable| callable.dependency_callable.as_ref())
                    else {
                        continue;
                    };
                    let Some(&index) = self.dependencies.get(identity) else {
                        continue;
                    };
                    let signature = self.signatures.get(identity).ok_or_else(|| {
                        "an emitted dependency member without its declared signature".to_owned()
                    })?;
                    targets.external.insert(*target, index);
                    targets.signatures.insert(*target, signature.clone());
                }
                Callee::External {
                    target,
                    default_provider,
                    params,
                    ret,
                    defaults,
                    extension_receiver_parameter,
                    ..
                } => {
                    let callable = callables.callable(*target).ok_or_else(|| {
                        "a dependency call without frozen callable facts".to_string()
                    })?;
                    // A call leaving arguments out is realized only through the default entry
                    // of the declaration that owns them, in its own module: the selected one, or
                    // the one an override inherits its defaults from.
                    let provider = match default_provider {
                        Some(provider) if !defaults.is_empty() => callables.callable(*provider),
                        _ => Some(callable),
                    };
                    let provider_identity =
                        provider.and_then(|provider| provider.dependency_callable.as_ref());
                    let default_entry = provider_identity
                        .and_then(|identity| self.dependency_defaults.get(identity))
                        .copied();
                    if !defaults.is_empty() && default_entry.is_none() {
                        continue;
                    }
                    if super::lower::library_members::target_owns_call(
                        ir, callables, expression, callable,
                    ) {
                        // The same positive runtime ownership check precedes class dispatch
                        // during both dependency prewalking and body emission.
                        continue;
                    }
                    if super::lower::function_values::is_function_value_invocation(
                        ir, callables, expression,
                    ) {
                        // A function value's invocation is the protocol call emission makes.
                        continue;
                    }
                    if super::lower::any_members::call_member(ir, callables, expression).is_some() {
                        // `kotlin.Any`'s members, and the declarations overriding them, are
                        // realized through the receiver's own representation.
                        continue;
                    }
                    let has_member_receiver = dispatch_receiver.is_some()
                        && defaults.is_empty()
                        && super::lower::library_members::has_library_member_receiver(
                            callable,
                            *extension_receiver_parameter,
                        );
                    if has_member_receiver {
                        if let Some(member) = super::lower::library_members::published_class::select(
                            callable,
                            super::lower::library_members::MemberRole::Function,
                            || Ok(callee.clone()),
                            (ir, expression),
                            classifiers,
                            classes,
                            wasm,
                        ) {
                            member?;
                            continue;
                        }
                    }
                    // A published exact export owns even a specialized generic call. Its actual
                    // operand roles are authenticated from checked substitutions during emission,
                    // not by comparing specialized parameters to the uninstantiated declaration.
                    let published = callable
                        .dependency_callable
                        .as_ref()
                        .is_some_and(|identity| self.dependencies.contains_key(identity));
                    if has_member_receiver
                        && super::lower::library_members::dispatches_through_library_member(
                            ir,
                            callables,
                            expression,
                            callable,
                            published,
                            callable
                                .dependency_callable
                                .as_ref()
                                .is_some_and(|identity| {
                                    self.dependency_host_realized.contains(identity)
                                }),
                        )
                    {
                        // The member's implementations are reached through its library member;
                        // an interface's published body implements it for the classes that do
                        // not override it.
                        if let Some(index) = callable
                            .dependency_callable
                            .as_ref()
                            .filter(|_| published && callable.owner_is_interface)
                            .and_then(|identity| self.dependencies.get(identity))
                        {
                            targets.interface_defaults.insert(*target, *index);
                        }
                        continue;
                    }
                    if callable
                        .compiler_operation()
                        .filter(|operation| {
                            *operation
                                != krusty::backend::BackendCompilerIntrinsic::PrimitiveHashCode
                        })
                        .is_some_and(|operation| {
                            super::lower::is_direct_operation(operation)
                                || operation == krusty::backend::BackendCompilerIntrinsic::JsCode
                        })
                        && !published
                    {
                        // Emission realizes this exact operation; there is no dependency entry.
                        continue;
                    }
                    let supported_shape = callable.matches_dependency_body_call(
                        params,
                        *extension_receiver_parameter,
                        dispatch_receiver.is_some(),
                    );
                    let serialized_companion_candidate = dispatch_receiver.is_none()
                        && callable.is_top_level_function()
                        && extension_receiver_parameter
                            .and_then(|position| usize::try_from(position).ok())
                            .is_some_and(|position| {
                                callable.klib_body_companion_receiver_position() == Some(position)
                            });
                    if !published && !supported_shape && !serialized_companion_candidate {
                        continue;
                    }
                    let identity = callable.dependency_callable.as_ref().ok_or_else(|| {
                        "a dependency callable without an exact module-qualified KLIB identity"
                            .to_string()
                    })?;
                    let unread_receiver = self
                        .singleton_extension_unread_receivers
                        .get(identity)
                        .copied();
                    if !published
                        && !supported_shape
                        && callable
                            .serialized_companion_receiver_position(
                                params,
                                *extension_receiver_parameter,
                                dispatch_receiver.is_some(),
                                unread_receiver.map(|receiver| receiver.semantic_type()),
                            )
                            .is_none()
                    {
                        continue;
                    }
                    let dispatch_entry = self.dependency_dispatches.get(identity).copied();
                    if dispatch_receiver.is_some()
                        && extension_receiver_parameter.is_some()
                        && dispatch_entry.is_none()
                        && super::lower::library_members::is_dispatched_interface_member(callable)
                    {
                        // The selected body is the default of a member extension the receiver's
                        // class may override, and its module exports no entry dispatching on the
                        // receiver: a direct call to it, emitted or not, would bypass an override.
                        return Err(Unsupported::from(format!(
                            "a call through the dependency interface member extension `{}` \
                             without an entry dispatching on its receiver",
                            callable.name
                        )));
                    }
                    // A bodyless member has no code to name: the call goes through its entry.
                    let bodyless_entry = default_entry.filter(|_| {
                        self.dependency_entry_only.contains(identity)
                            && provider_identity == Some(identity)
                    });
                    let index = self.dependencies.get(identity).copied().or(bodyless_entry).ok_or_else(|| {
                        krusty::trace_compiler!(
                            "lower",
                            "wasm dependency target not emitted: expression={expression} target={target:?} identity={identity:?} dispatch={dispatch_receiver:?} checked_receiver={:?} receiver_node={:?} selected_source_receiver={:?} operation={:?} semantic_role={:?} call_edge_semantic_role={:?} declaration_owner={:?} kind={:?} declaration_receiver={:?} params={:?} ret={:?} call_params={params:?} overridden={:?}",
                            dispatch_receiver.and_then(|receiver| ir.checked_type(receiver)),
                            dispatch_receiver.map(|receiver| ir.expr(receiver)),
                            ir.ext_call_source_receiver.get(&expression),
                            callable.compiler_operation(),
                            callable.semantic_role,
                            ir.semantic_call_roles.get(&expression),
                            callable.declaration_owner,
                            callable.kind,
                            callable.source_receiver,
                            callable.params,
                            callable.ret,
                            callable.overridden_declarations,
                        );
                        format!(
                            "a dependency callable whose target code was not emitted: `{}`; selected declaration {identity:?}; owner {:?}; kind {:?}; realization {:?}; checked parameters {params:?}; checked result {ret:?}; provider parameters {:?}; provider result {:?}; declared parameters {:?}; declared result {:?}; compiler operation {:?}",
                            callable.name,
                            callable.declaration_owner,
                            callable.kind,
                            callable.member_realization,
                            callable.params,
                            callable.ret,
                            callable.declared_params,
                            callable.declared_ret,
                            callable.compiler_operation(),
                        )
                    })?;
                    targets.external.insert(*target, index);
                    if self.dependency_host_realized.contains(identity) {
                        targets.host_realized.insert(*target);
                    }
                    if let Some(entry) = default_entry {
                        targets.external_defaults.insert(*target, entry);
                        let signature = provider_identity
                            .and_then(|identity| self.signatures.get(identity))
                            .ok_or_else(|| {
                                "a default entry without its provider's declared signature"
                                    .to_owned()
                            })?;
                        targets
                            .external_default_signatures
                            .insert(*target, signature.clone());
                    }
                    if let Some(entry) = dispatch_entry {
                        targets.external_dispatches.insert(*target, entry);
                    }
                    targets.signatures.insert(
                        *target,
                        self.signatures
                            .get(identity)
                            .ok_or_else(|| {
                                "an emitted dependency without its declared signature".to_owned()
                            })?
                            .clone(),
                    );
                    if let Some(receiver) = self.member_receivers.get(identity).copied() {
                        targets.member_receivers.insert(*target, receiver);
                    }
                    if let Some(receiver) = self.singleton_member_receivers.get(identity).copied() {
                        targets.singleton_member_receivers.insert(*target, receiver);
                    }
                    if let Some(receiver) = unread_receiver {
                        targets
                            .singleton_extension_unread_receivers
                            .insert(*target, receiver);
                    }
                }
                _ => {}
            }
        }
        Ok(targets)
    }

    /// Publish this file's exact module-qualified dependency identities only after its functions
    /// have been defined.
    pub(super) fn publish(
        &mut self,
        ir: &IrFile,
        exports: &DependencyExportSignatures,
        functions: &[Option<u32>],
    ) -> Result<(), Unsupported> {
        for (function, identity) in exports.callables() {
            let emitted = functions
                .get(function as usize)
                .copied()
                .ok_or_else(|| "an invalid exported callable identity".to_string())?;
            if let Some(&entry) = ir.default_entries.get(&function) {
                let entry = functions
                    .get(entry as usize)
                    .copied()
                    .flatten()
                    .ok_or_else(|| "a default-argument entry without its function".to_string())?;
                self.dependency_defaults.insert(identity.clone(), entry);
            }
            if let Some(&entry) = ir.dispatch_entries().get(&function) {
                let entry = functions
                    .get(entry as usize)
                    .copied()
                    .flatten()
                    .ok_or_else(|| "a dispatching entry without its function".to_string())?;
                self.dependency_dispatches.insert(identity.clone(), entry);
            }
            let index = emitted
                .ok_or_else(|| "an inline-only function exported as Wasm code".to_string())?;
            let signature = DependencyFunctionSignature::from_ir(
                ir,
                function,
                exports.member_receiver(function),
            )
            .map_err(str::to_owned)?;
            if self
                .signatures
                .get(identity)
                .is_some_and(|previous| previous != &signature)
            {
                return Err("two functions exported incompatible dependency signatures".to_owned());
            }
            if ir.js_externals.contains_key(&function) {
                self.dependency_host_realized.insert(identity.clone());
            }
            match self.dependencies.insert(identity.clone(), index) {
                Some(previous) if previous != index => {
                    return Err("two functions exported one KLIB declaration identity".to_string())
                }
                _ => {}
            }
            self.signatures.insert(identity.clone(), signature);
            if let Some(receiver) = exports.member_receiver(function) {
                match self.member_receivers.insert(identity.clone(), receiver) {
                    Some(previous) if previous != receiver => {
                        return Err(
                            "two functions exported incompatible member receiver types".to_string()
                        )
                    }
                    _ => {}
                }
            }
            if let Some(receiver) = exports.singleton_extension_unread_receiver(function) {
                match self
                    .singleton_extension_unread_receivers
                    .insert(identity.clone(), receiver)
                {
                    Some(previous) if previous != receiver => return Err(
                        "two functions exported incompatible singleton-extension receiver effects"
                            .to_string(),
                    ),
                    _ => {}
                }
            }
            if let Some(receiver) = exports.singleton_member_receiver(function) {
                match self
                    .singleton_member_receivers
                    .insert(identity.clone(), receiver)
                {
                    Some(previous) if previous != receiver => {
                        return Err(
                            "two functions exported incompatible singleton-member receiver effects"
                                .to_string(),
                        )
                    }
                    _ => {}
                }
            }
        }
        self.publish_bodyless_default_entries(ir, exports, functions)
    }

    /// A bodyless member, such as an abstract interface function, exports no code of its own. When
    /// it declares a default its entry is still published: a call leaving the argument out
    /// evaluates the default there and dispatches on the receiver.
    fn publish_bodyless_default_entries(
        &mut self,
        ir: &IrFile,
        exports: &DependencyExportSignatures,
        functions: &[Option<u32>],
    ) -> Result<(), Unsupported> {
        for (function, identity) in exports.entry_only_callables() {
            let Some(&entry) = ir.default_entries.get(&function) else {
                return Err("a bodyless member without its default-argument entry".to_string());
            };
            let entry = functions
                .get(entry as usize)
                .copied()
                .flatten()
                .ok_or_else(|| "a default-argument entry without its function".to_string())?;
            let signature = DependencyFunctionSignature::from_ir(
                ir,
                function,
                exports.member_receiver(function),
            )
            .map_err(str::to_owned)?;
            self.dependency_defaults.insert(identity.clone(), entry);
            self.dependency_entry_only.insert(identity.clone());
            self.signatures.insert(identity.clone(), signature);
            if let Some(receiver) = exports.member_receiver(function) {
                self.member_receivers.insert(identity.clone(), receiver);
            }
        }
        Ok(())
    }

    /// Reserve the interface property accessor bodies of other files that a lambda of `ir`
    /// converted to a functional interface answers, which its object's table holds. Only a lambda in
    /// an emitted body is lowered to an object, so only those reserve an index.
    pub(super) fn reserve_lambda_accessors(
        &mut self,
        ir: &IrFile,
        numbers: &krusty::backend::class_tables::module_interfaces::ModuleInterfaces,
        wasm: &mut Module,
        targets: &mut FileCallTargets,
    ) {
        use krusty::backend::class_tables::lambda_object::{lambda_object, LambdaEntry};
        use krusty::backend::class_tables::planned_itable::{InterfaceEntry, ModuleBody};
        for expression in krusty::ir::emitted_body_roots(ir)
            .into_iter()
            .flat_map(|root| krusty::ir::value_namespace_expressions(ir, root))
        {
            let IrExpr::Lambda {
                sam: Some(target), ..
            } = ir.expr(expression)
            else {
                continue;
            };
            // A target that has no object is reported where its lambda is lowered.
            let Ok(object) = lambda_object(ir, numbers, target) else {
                continue;
            };
            for (_, entry) in object.entries {
                if let LambdaEntry::Supplied(
                    InterfaceEntry::Module(ModuleBody::Accessor { property, setter })
                    | InterfaceEntry::ModuleBridge {
                        body: ModuleBody::Accessor { property, setter },
                        ..
                    },
                ) = entry
                {
                    targets.module_accessors.insert(
                        (property, setter),
                        self.module_accessor_index(property, setter, wasm),
                    );
                }
            }
        }
    }

    /// The body of the interface property accessor `property` (its setter when `setter`) of this
    /// source module, reserving its index when the file that declares it has not been lowered
    /// yet.
    pub(super) fn module_accessor_index(
        &mut self,
        property: PropertyId,
        setter: bool,
        wasm: &mut Module,
    ) -> u32 {
        *self
            .module_accessors
            .entry((property, setter))
            .or_insert_with(|| wasm.declare())
    }

    /// The function `target` of this source module is, reserving its index when the file that
    /// declares it has not been lowered yet.
    pub(super) fn module_index(&mut self, target: CallableId, wasm: &mut Module) -> u32 {
        *self.module.entry(target).or_insert_with(|| wasm.declare())
    }

    /// The function an earlier source module published under `identity`.
    pub(super) fn dependency(&self, identity: &KlibDependencyCallable) -> Option<u32> {
        self.dependencies.get(identity).copied()
    }

    /// The entry that returns the instance of an already emitted dependency object.
    pub(super) fn dependency_object(&self, classifier: DependencyClassifier) -> Option<u32> {
        self.instances.defined(&InstanceEntry::Object(classifier))
    }

    fn module_default_index(&mut self, target: CallableId, wasm: &mut Module) -> u32 {
        *self
            .module_defaults
            .entry(target)
            .or_insert_with(|| wasm.declare())
    }
}

impl FileCallTargets {
    pub(super) fn module(&self, target: CallableId) -> Option<u32> {
        self.module.get(&target).copied()
    }

    pub(super) fn module_accessor(&self, property: PropertyId, setter: bool) -> Option<u32> {
        self.module_accessors.get(&(property, setter)).copied()
    }

    /// The entry answering `instance`, an object, enum constant or enum member another file
    /// realizes.
    pub(super) fn instance(&self, instance: &InstanceEntry) -> Option<u32> {
        self.instances.get(instance).copied()
    }

    /// Whether the host realizes `target` as JavaScript.
    pub(super) fn is_host_realized(&self, target: ExternalCallableId) -> bool {
        self.host_realized.contains(&target)
    }

    pub(super) fn external(&self, target: ExternalCallableId) -> Option<u32> {
        self.external.get(&target).copied()
    }

    /// The default entry of the dependency declaration `target`, when its module published one.
    pub(super) fn external_default(&self, target: ExternalCallableId) -> Option<u32> {
        self.external_defaults.get(&target).copied()
    }

    /// The ABI of the default entry a call to `target` leaving arguments out goes through.
    pub(super) fn external_default_signature(
        &self,
        target: ExternalCallableId,
    ) -> Option<&DependencyFunctionSignature> {
        self.external_default_signatures.get(&target)
    }

    /// The entry an ordinary call to the overridable dependency member `target` goes through,
    /// which dispatches on its receiver.
    pub(super) fn external_dispatch(&self, target: ExternalCallableId) -> Option<u32> {
        self.external_dispatches.get(&target).copied()
    }

    /// The published body of the dependency interface member `target`, which implements it for
    /// every class that does not override it.
    pub(super) fn interface_default(&self, target: ExternalCallableId) -> Option<u32> {
        self.interface_defaults.get(&target).copied()
    }

    pub(super) fn signature(
        &self,
        target: ExternalCallableId,
    ) -> Option<&DependencyFunctionSignature> {
        self.signatures.get(&target)
    }

    pub(super) fn member_receiver(
        &self,
        target: ExternalCallableId,
    ) -> Option<DependencyMemberReceiver> {
        self.member_receivers.get(&target).copied()
    }

    pub(super) fn singleton_extension_unread_receiver(
        &self,
        target: ExternalCallableId,
    ) -> Option<SingletonExtensionUnreadReceiver> {
        self.singleton_extension_unread_receivers
            .get(&target)
            .copied()
    }

    pub(super) fn singleton_member_receiver(
        &self,
        target: ExternalCallableId,
    ) -> Option<SingletonMemberReceiver> {
        self.singleton_member_receivers.get(&target).copied()
    }

    pub(super) fn module_default(&self, target: CallableId) -> Option<u32> {
        self.module_defaults.get(&target).copied()
    }
}

#[cfg(test)]
mod tests {
    struct NoClassifiers;
    impl krusty::backend::BackendClassifierSource for NoClassifiers {
        fn classifier(
            &self,
            _: krusty::types::TypeName,
        ) -> Option<std::sync::Arc<krusty::backend::BackendClassifierFact>> {
            None
        }
    }

    fn no_facts() -> krusty::backend::BackendModuleFacts {
        krusty::backend::BackendModuleFacts::from_classifiers([], [])
            .expect("an empty module has valid facts")
    }

    use super::*;
    use crate::encode::{Code, Function};
    use krusty::backend::BackendCallableFact;
    use krusty::ir::IrFunction;
    use krusty::libraries::{
        ExternalCallableKind, InlineKind, KlibBodyCompanionReceiver, KlibDeclarationSignature,
        MemberRealization,
    };
    use krusty::metadata::id_signature::{
        callable_signature, CallableShape, DeclarationContainer, Placement,
    };
    use krusty::metadata::semantic::KotlinType;
    use krusty::types::{type_name, Ty};

    #[test]
    fn a_recorded_singleton_member_edge_does_not_require_literal_receiver_syntax() {
        let forwarded_local = Some(7);

        assert!(authenticated_singleton_member_call(
            forwarded_local,
            true,
            true
        ));
        assert!(!authenticated_singleton_member_call(
            forwarded_local,
            false,
            true
        ));
        assert!(!authenticated_singleton_member_call(None, true, true));
    }

    #[test]
    fn a_singleton_bound_receiver_reading_extension_is_not_a_member_call() {
        let forwarded_local = Some(7);

        assert!(!authenticated_singleton_member_call(
            forwarded_local,
            true,
            false,
        ));
    }

    fn function(name: &str, body: Option<krusty::ir::ExprId>) -> IrFunction {
        IrFunction {
            name: name.to_string(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: Ty::Unit,
            body,
            is_static: true,
            dispatch_receiver: None,
        }
    }

    fn signature(name: &str) -> KlibDeclarationSignature {
        let package = vec!["demo".to_string()];
        let container = DeclarationContainer::<KotlinType> {
            package: &package,
            classes: &[],
            native_interop_library: false,
        };
        KlibDeclarationSignature::Public(
            callable_signature(
                container,
                &CallableShape {
                    name,
                    contexts: Vec::new(),
                    receiver: None,
                    params: Vec::new(),
                    vararg: None,
                    type_parameters: Vec::new(),
                    expect: false,
                    placement: Placement::Ordinary,
                },
            )
            .expect("a parameterless function has a public signature"),
        )
    }

    fn companion_callable() -> BackendCallableFact {
        BackendCallableFact {
            name: "fromBits".to_string(),
            physical_name: None,
            reflection_name: None,
            multifile_facade: None,
            physical_owner: type_name("kotlin/Float"),
            visibility: krusty::types::Visibility::Public,
            declaration_owner: None,
            singleton_dispatch: None,
            kind: ExternalCallableKind::TopLevel,
            owner_is_interface: false,
            compiler_intrinsic: None,
            semantic_role: None,
            overridden_declarations: Box::new([]),
            overridden_interface_slots: Box::new([]),
            builtin_implementations: Box::new([]),
            member_realization: MemberRealization::Dispatch,
            params: vec![Ty::String, Ty::Int],
            physical_params: Vec::new(),
            parameter_identities: Box::new([]),
            physical_parameter_plan: None,
            ret: Ty::Float,
            physical_ret: Ty::Float,
            descriptor: String::new(),
            inline: InlineKind::None,
            source_receiver: None,
            context_count: 1,
            declared_params: None,
            declared_ret: None,
            inline_modifiers: Box::new([]),
            default_realization: None,
            nonvirtual_realization: None,
            overridden_call_realizations: Box::new([]),
            generic_sig: None,
            reified_type_parameter_ordinals: Box::new([]),
            declaration_signature: None,
            dependency_callable: None,
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: Some(KlibBodyCompanionReceiver::new(type_name(
                "kotlin/Float",
            ))),
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            companion_extension: false,
            klib_compiled_function_parameters: None,
            target_scheme: None,
            annotations: Box::new([]),
            signature_polymorphic: false,
            contract: None,
            collection_barrier: None,
        }
    }

    #[test]
    fn a_serialized_companion_call_keeps_exactly_its_authenticated_receiver_slot() {
        let callable = companion_callable();
        let receiver = Ty::obj_name(type_name("kotlin/Float"));
        let params = [Ty::String, receiver, Ty::Int];

        assert_eq!(
            callable.serialized_companion_receiver_position(
                &params,
                Some(1),
                false,
                Some(receiver),
            ),
            Some(1)
        );
        assert_eq!(
            callable.serialized_companion_receiver_position(
                &params,
                Some(0),
                false,
                Some(receiver)
            ),
            None
        );
        assert_eq!(
            callable.serialized_companion_receiver_position(&params, Some(1), false, None),
            None
        );
        assert_eq!(
            callable.serialized_companion_receiver_position(
                &[Ty::String, Ty::Int, Ty::Int],
                Some(1),
                false,
                Some(receiver),
            ),
            None
        );
        assert_eq!(
            callable
                .serialized_companion_receiver_position(&params, Some(1), true, Some(receiver),),
            None
        );
    }

    #[test]
    fn source_identities_reset_between_modules_but_exact_exports_remain() {
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        let local = CallableId::from_raw(0);

        registry.enter_source_module("lib");
        let library_index = registry.module_index(local, &mut wasm);
        let signature = signature("answer");
        let identity = KlibDependencyCallable {
            module: "lib".to_string(),
            declaration: signature,
        };
        let mut exports = DependencyExportSignatures::default();
        exports.record_callable(0, identity.clone());
        exports.record_singleton_member_receiver(0, type_name("demo/Companion"), false);
        exports.record_singleton_extension_unread_receiver(
            0,
            Ty::obj_name(type_name("demo/Companion")),
            true,
        );
        let mut ir = IrFile::default();
        ir.add_fun(function("answer", None));
        registry
            .publish(&ir, &exports, &[Some(library_index)])
            .expect("the library export is valid");
        assert_eq!(
            registry.singleton_extension_unread_receivers[&identity].semantic_type(),
            Ty::obj_name(type_name("demo/Companion"))
        );
        assert!(registry.singleton_extension_unread_receivers[&identity].evaluate_source());
        assert_eq!(
            registry.singleton_member_receivers[&identity].classifier(),
            type_name("demo/Companion")
        );
        assert!(!registry.singleton_member_receivers[&identity].evaluate_source());

        registry.enter_source_module("app");
        let application_index = registry.module_index(local, &mut wasm);
        assert_ne!(application_index, library_index);
        assert_eq!(registry.dependencies[&identity], library_index);
    }

    #[test]
    fn a_dependency_export_retains_one_declared_abi_and_rejects_contradictions() {
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        let mut ir = IrFile::default();
        let formal = Ty::ty_param("provider-owned-T", Ty::nullable(Ty::obj("kotlin/Any")));
        let mut declaration = function("identity", None);
        declaration.params = vec![formal];
        declaration.ret = formal;
        ir.add_fun(declaration);
        let identity = KlibDependencyCallable {
            module: "lib".to_owned(),
            declaration: signature("identity"),
        };
        let mut exports = DependencyExportSignatures::default();
        exports.record_callable(0, identity.clone());
        let index = wasm.declare();
        registry.publish(&ir, &exports, &[Some(index)]).unwrap();
        assert_eq!(registry.dependencies[&identity], index);
        assert_eq!(registry.signatures[&identity].parameters(), [formal]);
        assert_eq!(registry.signatures[&identity].result(), formal);
        let foreign = KlibDependencyCallable {
            module: "other-lib".to_owned(),
            declaration: identity.declaration.clone(),
        };
        assert!(!registry.dependencies.contains_key(&foreign));
        assert!(!registry.signatures.contains_key(&foreign));
        ir.functions[0].params = vec![Ty::Int];
        ir.functions[0].ret = Ty::Int;
        assert_eq!(
            registry.publish(&ir, &exports, &[Some(index)]),
            Err("two functions exported incompatible dependency signatures".to_owned())
        );
        assert_eq!(registry.signatures[&identity].parameters(), [formal]);
        assert_eq!(registry.signatures[&identity].result(), formal);
    }

    #[test]
    fn an_inline_only_template_binds_no_callable_and_declares_no_function() {
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        let callable = CallableId::from_raw(0);
        let mut ir = IrFile::default();
        let function = ir.add_fun(krusty::ir::IrFunction {
            name: "template".to_string(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: krusty::types::Ty::String,
            body: None,
            is_static: true,
            dispatch_receiver: None,
        });
        ir.checked_callable_functions.insert(callable, function);
        ir.inline_only_fns.insert(function);

        registry.enter_source_module("app");
        let functions = registry
            .declare_file(&ir, &mut wasm, &[])
            .expect("the inline template is a valid non-emitted function");

        assert_eq!(functions, [None]);
        assert!(!registry.module.contains_key(&callable));
        assert_eq!(wasm.declare(), 0);
    }

    #[test]
    fn calls_owned_only_by_an_inline_template_reserve_no_wasm_target() {
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        let dead_target = CallableId::from_raw(2);
        let mut ir = IrFile::default();
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Module {
                target: dead_target,
                name: "dead".to_string(),
                params: Vec::new(),
                ret: Ty::Unit,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let template = ir.add_fun(function("template", Some(call)));
        ir.inline_only_fns.insert(template);
        let entry_body = ir.add_expr(IrExpr::UnitInstance);
        ir.add_fun(function("entry", Some(entry_body)));

        registry.enter_source_module("app");
        let functions = registry
            .declare_file(&ir, &mut wasm, &[])
            .expect("the emitted entry has one declaration");
        let calls = registry
            .file_calls(
                &ir,
                &CheckedBackendCallables::default(),
                &no_facts(),
                &NoClassifiers,
                &super::super::laid_out_classes::LaidOutClasses::default(),
                &mut wasm,
            )
            .expect("a dead inline template cannot affect emitted calls");

        assert_eq!(functions.len(), 2);
        assert_eq!(functions[0], None);
        assert!(functions[1].is_some());
        assert_eq!(calls.module(dead_target), None);
        assert!(!registry.module.contains_key(&dead_target));
    }

    #[test]
    fn a_primary_constructor_initializer_registers_its_module_call() {
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        let target = CallableId::from_raw(0);
        let mut ir = IrFile::default();
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Module {
                target,
                name: "initialize".to_string(),
                params: Vec::new(),
                ret: Ty::Unit,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let mut class = krusty::ir::IrClass::synthetic(krusty::types::type_name("demo/Box"));
        class.init_body = Some(call);
        ir.classes.push(class);

        registry.enter_source_module("app");
        let calls = registry
            .file_calls(
                &ir,
                &CheckedBackendCallables::default(),
                &no_facts(),
                &NoClassifiers,
                &super::super::laid_out_classes::LaidOutClasses::default(),
                &mut wasm,
            )
            .expect("a supported constructor initializer has registered calls");

        assert_eq!(calls.module(target), registry.module.get(&target).copied());
        assert!(calls.module(target).is_some());
    }

    #[test]
    fn an_inline_template_accepts_defined_identity_but_rejects_a_forward_reservation() {
        fn inline_file(callable: CallableId) -> IrFile {
            let mut ir = IrFile::default();
            let template = ir.add_fun(function("template", None));
            ir.checked_callable_functions.insert(callable, template);
            ir.inline_only_fns.insert(template);
            ir
        }

        let callable = CallableId::from_raw(0);
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        registry.enter_source_module("app");
        let physical = registry.module_index(callable, &mut wasm);
        let ty = wasm.func_type(Vec::new(), Vec::new());
        wasm.define(
            physical,
            Function {
                ty,
                locals: Vec::new(),
                code: Code::default(),
            },
        );
        assert_eq!(
            registry
                .declare_file(&inline_file(callable), &mut wasm, &[])
                .expect("an existing physical definition remains authoritative"),
            [None]
        );

        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        registry.enter_source_module("app");
        registry.module_index(callable, &mut wasm);
        assert_eq!(
            registry.declare_file(&inline_file(callable), &mut wasm, &[]),
            Err("a source call reserved an inline-only Wasm function".to_string())
        );
    }

    #[test]
    fn a_defined_callable_is_rebound_only_by_a_local_class_clone() {
        fn realizing_file(callable: CallableId, local_owner: bool) -> IrFile {
            let mut ir = IrFile::default();
            let owner = type_name("demo/make$1");
            let class = ir.add_class(krusty::ir::IrClass::synthetic(owner));
            if local_owner {
                ir.local_class_name_provenance.insert(
                    class,
                    krusty::ir::IrLocalClassNameProvenance {
                        source: krusty::ir::IrLocalClassNameRoot::Source(
                            krusty::ir::IrModuleSource {
                                source: krusty::fir::SourceFileId::from_raw(1),
                                package: type_name("demo"),
                            },
                        ),
                        lexical_owner: None,
                        segments: Box::new([]),
                        ordinal: Some(1),
                        parents: Box::new([]),
                    },
                );
            }
            let mut run = function("run", None);
            run.is_static = false;
            run.dispatch_receiver = Some(owner);
            let run = ir.add_fun(run);
            ir.checked_callable_functions.insert(callable, run);
            ir
        }
        fn defined_by_an_earlier_file(callable: CallableId) -> (CallableRegistry, Module, u32) {
            let mut registry = CallableRegistry::default();
            let mut wasm = Module::default();
            registry.enter_source_module("app");
            let earlier = registry.module_index(callable, &mut wasm);
            let ty = wasm.func_type(Vec::new(), Vec::new());
            wasm.define(
                earlier,
                Function {
                    ty,
                    locals: Vec::new(),
                    code: Code::default(),
                },
            );
            (registry, wasm, earlier)
        }

        let callable = CallableId::from_raw(0);
        let (mut registry, mut wasm, _) = defined_by_an_earlier_file(callable);
        assert_eq!(
            registry.declare_file(&realizing_file(callable, false), &mut wasm, &[]),
            Err("a callable realized by two functions".to_string())
        );

        let (mut registry, mut wasm, earlier) = defined_by_an_earlier_file(callable);
        let realized = registry
            .declare_file(&realizing_file(callable, true), &mut wasm, &[])
            .expect("a file's clone of a local class realizes its own members");
        let [Some(clone)] = realized[..] else {
            panic!("the clone's member is realized once: {realized:?}");
        };
        assert_ne!(clone, earlier);
        assert_eq!(registry.module_index(callable, &mut wasm), clone);
    }

    #[test]
    fn inherited_default_entry_is_keyed_by_provider_and_calls_the_actual_function() {
        let target = CallableId::from_raw(1);
        let provider = CallableId::from_raw(2);
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        registry.enter_source_module("app");

        let mut caller = IrFile::default();
        let call = caller.add_expr(IrExpr::Call {
            callee: Box::new(Callee::ModuleWithDefaults {
                target,
                default_provider: krusty::fir::ResolvedFunctionOverrideTarget::Module(provider),
                name: "answer".to_string(),
                params: vec![Ty::String],
                ret: Ty::String,
                defaults: vec![0].into_boxed_slice(),
                dispatch_receiver_ty: None,
                extension_receiver_parameter: None,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        caller.add_fun(function("box", Some(call)));
        krusty::backend::default_arguments::realize(
            &mut caller,
            &mut krusty::backend::CheckedBackendCallables::default(),
            |_| false,
            |_| false,
            &[],
        );
        let calls = registry
            .file_calls(
                &caller,
                &CheckedBackendCallables::default(),
                &no_facts(),
                &NoClassifiers,
                &super::super::laid_out_classes::LaidOutClasses::default(),
                &mut wasm,
            )
            .expect("the inherited provider reserves its exact entry");
        let reserved = calls
            .module_default(provider)
            .expect("the provider owns the entry");
        assert_eq!(calls.module_default(target), None);

        let mut declaration = IrFile::default();
        let default = declaration.add_expr(IrExpr::Const(krusty::ir::IrConst::String(
            krusty::kt_string::KtString::from("OK"),
        )));
        let body = declaration.add_expr(IrExpr::GetValue(0));
        let function = declaration.add_fun(IrFunction {
            name: "answer".to_string(),
            param_checks: Vec::new(),
            params: vec![Ty::String],
            ret: Ty::String,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
        });
        declaration
            .checked_callable_functions
            .insert(target, function);
        let mut parameters = krusty::ir::FnParamInfo::source_defaults(
            vec!["value".to_string()],
            vec![Some(default)],
        );
        parameters.inherited_default_provider = Some(
            krusty::fir::ResolvedFunctionOverrideTarget::Module(provider),
        );
        declaration.facts_mut(function).params = Some(parameters);

        krusty::backend::default_arguments::realize(
            &mut declaration,
            &mut krusty::backend::CheckedBackendCallables::default(),
            |_| false,
            |_| false,
            &[],
        );
        let entry = declaration.default_entries[&function];
        let functions = registry
            .declare_file(&declaration, &mut wasm, &[])
            .expect("the actual declaration realizes the provider-owned entry");
        assert_eq!(functions[entry as usize], Some(reserved));
        assert_ne!(functions[function as usize], Some(reserved));
        assert_eq!(registry.module_defaults.get(&provider), Some(&reserved));
        assert!(!registry.module_defaults.contains_key(&target));
        let Some(IrExpr::Block { stmts, value: None }) = declaration.functions[entry as usize]
            .body
            .map(|body| declaration.expr(body))
        else {
            panic!("the entry fills its frame and then calls its declaration");
        };
        let Some(IrExpr::Return(Some(forward))) = stmts.last().map(|&last| declaration.expr(last))
        else {
            panic!("the entry returns what its declaration answers");
        };
        assert!(matches!(
            declaration.expr(*forward),
            IrExpr::Call { callee, dispatch_receiver: None, .. }
                if matches!(&**callee, Callee::Local { function: target, .. } if *target == function)
        ));
    }

    #[test]
    fn a_cross_file_member_default_entry_reuses_the_provider_index_with_receiver_prefix() {
        let provider = CallableId::from_raw(20);
        let target = CallableId::from_raw(21);
        let owner = krusty::types::type_name("demo/Host");
        let mut registry = CallableRegistry::default();
        let mut wasm = Module::default();
        registry.enter_source_module("app");

        let mut caller = IrFile::default();
        let receiver = caller.add_expr(IrExpr::GetValue(0));
        caller.set_logical_type(receiver, Ty::obj_name(owner));
        caller.referenced_module_callables.insert(
            provider,
            krusty::ir::IrModuleCallable {
                source: krusty::ir::IrModuleSource {
                    source: krusty::fir::SourceFileId::from_raw(0),
                    package: krusty::types::type_name("demo"),
                },
                name: "answer".into(),
                owner: Some(owner),
                owner_kind: Some(krusty::ir::IrClassifierKind::Class),
                visibility: krusty::types::Visibility::Public,
                flags: Default::default(),
                parameters: vec![Ty::String].into_boxed_slice(),
                vararg_parameter: None,
                default_parameters: vec![0].into_boxed_slice(),
                type_parameters: Box::default(),
                owner_type_parameters: Box::default(),
                parameter_identities: vec![krusty::ir::IrParameterIdentity::source(
                    "value".to_owned(),
                )]
                .into_boxed_slice(),
                result: Ty::String,
                annotations: Box::default(),
                placement: krusty::ir::IrStaticPlacement::Package,
                overridden_results: Box::default(),
                overridden_declarations: Box::default(),
            },
        );
        let call = caller.add_expr(IrExpr::Call {
            callee: Box::new(Callee::ModuleWithDefaults {
                target,
                default_provider: krusty::fir::ResolvedFunctionOverrideTarget::Module(provider),
                name: "answer".to_string(),
                params: vec![Ty::String],
                ret: Ty::String,
                defaults: vec![0].into_boxed_slice(),
                dispatch_receiver_ty: Some(Ty::obj_name(owner)),
                extension_receiver_parameter: None,
            }),
            dispatch_receiver: Some(receiver),
            args: Vec::new(),
        });
        caller.add_fun(function("box", Some(call)));
        krusty::backend::default_arguments::realize(
            &mut caller,
            &mut krusty::backend::CheckedBackendCallables::default(),
            |_| false,
            |_| false,
            &[],
        );
        let calls = registry
            .file_calls(
                &caller,
                &CheckedBackendCallables::default(),
                &no_facts(),
                &NoClassifiers,
                &super::super::laid_out_classes::LaidOutClasses::default(),
                &mut wasm,
            )
            .expect("the remote member-default provider reserves its exact entry");
        let reserved = calls
            .module_default(provider)
            .expect("the entry is keyed by the declaration that owns the defaults");
        assert_eq!(calls.module_default(target), None);
        let IrExpr::Call {
            callee,
            dispatch_receiver: None,
            args,
        } = caller.expr(call)
        else {
            panic!("the checked receiver moves into the default entry frame");
        };
        assert!(matches!(
            &**callee,
            Callee::ModuleDefaultEntry {
                provider: actual_provider,
                dispatch_receiver_ty: Some(receiver_ty),
                ..
            } if *actual_provider == provider && *receiver_ty == Ty::obj_name(owner)
        ));
        assert_eq!(args.first(), Some(&receiver));
        assert!(matches!(caller.expr(args[1]), IrExpr::AbsentArgument { ty } if *ty == Ty::String));
        assert!(matches!(
            caller.expr(args[2]),
            IrExpr::Const(krusty::ir::IrConst::Int(1))
        ));

        let mut declaration = IrFile::default();
        let default = declaration.add_expr(IrExpr::Const(krusty::ir::IrConst::String(
            krusty::kt_string::KtString::from("OK"),
        )));
        let body = declaration.add_expr(IrExpr::GetValue(1));
        let function = declaration.add_fun(IrFunction {
            name: "answer".to_string(),
            param_checks: Vec::new(),
            params: vec![Ty::String],
            ret: Ty::String,
            body: Some(body),
            is_static: false,
            dispatch_receiver: Some(owner),
        });
        let mut class = krusty::ir::IrClass::synthetic(owner);
        class.methods.push(function);
        declaration.add_class(class);
        declaration
            .checked_callable_functions
            .insert(provider, function);
        let parameters =
            krusty::ir::FnParamInfo::source_defaults(vec!["value".to_owned()], vec![Some(default)]);
        declaration.facts_mut(function).params = Some(parameters);

        krusty::backend::default_arguments::realize(
            &mut declaration,
            &mut krusty::backend::CheckedBackendCallables::default(),
            |_| false,
            |_| false,
            &[],
        );
        let entry = declaration.default_entries[&function];
        let functions = registry
            .declare_file(&declaration, &mut wasm, &[])
            .expect("the member entry consumes the provider's reserved function index");
        assert_eq!(functions[entry as usize], Some(reserved));
        assert_ne!(functions[function as usize], Some(reserved));
        assert_eq!(registry.module_defaults.get(&provider), Some(&reserved));
        assert!(!registry.module_defaults.contains_key(&target));
        assert_eq!(
            declaration.functions[entry as usize].params,
            [Ty::obj_name(owner), Ty::String, Ty::Int,]
        );
    }
}
