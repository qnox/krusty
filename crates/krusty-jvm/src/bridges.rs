//! Bridge-method derivation.
//!
//! A bridge is not a Kotlin declaration: it exists because the JVM dispatches on an ERASED descriptor,
//! so an override whose descriptor differs from the supertype's (generic, covariant, mangled, or
//! physically renamed by a mapped interface) is invisible through a supertype reference without a
//! synthetic `ACC_BRIDGE` method carrying the supertype's descriptor. Descriptors, erasure, accessor
//! names and `@JvmName` mangling are all JVM realizations of a declaration, so the derivation belongs
//! here rather than in common lowering, which only records what the source declares.
//!
//! The pass consumes exact override edges selected while Pass 1's declaration providers were live. It
//! runs before the value-class pass so an existing bridge's target is retargeted/renamed with the
//! mangled name once mangling is known.

mod inherited;
mod inherited_forwarders;
mod overridden_forwarders;

use crate::backend::SkipReason;
use krusty::ir::{
    Bridge, BridgeAccessorRole, BridgeKind, BridgeParameter, BridgePropertyImplementation, IrFile,
};
use krusty::jvm::bridge_erasure::bridge_erasure;
use krusty::jvm::names::method_descriptor;
use krusty::names::{property_getter_name, property_setter_name};
use krusty::types::Ty;
use overridden_forwarders::Overridden;

/// Per-derived-bridge classification kept alongside `IrClass::bridges` during `derive_bridges`
/// so [`inherited::finalize_inherited_bridges`] can distinguish bridges for members declared on the
/// class from fake-override bridges inherited from a superclass.
#[derive(Clone, Copy, Debug)]
pub(super) struct DerivedBridgeMeta {
    pub(super) declared_here: bool,
    pub(super) module_internal_overridden: bool,
    pub(super) physical_name: bool,
}

impl DerivedBridgeMeta {
    pub(super) const fn declared() -> Self {
        Self {
            declared_here: true,
            module_internal_overridden: false,
            physical_name: false,
        }
    }
}

/// The class whose bridges [`plan_class_bridges`] derives: either a class in the active IR file
/// (`active_cid == Some(cid)`) or a sibling-file source superclass inspected for deduplication.
pub(super) struct BridgeTargetClass<'a> {
    pub(super) fq_name: krusty::types::TypeName,
    pub(super) superclass_chain: &'a [krusty::types::TypeName],
    pub(super) is_interface: bool,
    pub(super) is_value: bool,
    pub(super) jvm_default: crate::ir_emit::JvmDefaultMode,
    pub(super) active_cid: Option<usize>,
    pub(super) function_overrides: &'a [krusty::ir::IrFunctionOverride],
    pub(super) property_overrides: &'a [krusty::ir::IrPropertyOverride],
    pub(super) inherited_defaults: &'a [krusty::fir::ResolvedInheritedDefault],
}

struct DerivedBridgeSink<'a> {
    bridges: &'a mut Vec<Bridge>,
    order: &'a mut Vec<BridgePosition>,
    meta: &'a mut Vec<DerivedBridgeMeta>,
    /// What the bridges of an inherited interface default delegate to.
    forwarders: &'a InheritedForwarders<'a>,
}

impl DerivedBridgeSink<'_> {
    /// Record one bridge, sent to the `forwarder` the class writes for the default it delegates to.
    /// Answers whether the bridge is needed.
    fn push(
        &mut self,
        ir: &IrFile,
        bridge: Bridge,
        meta: DerivedBridgeMeta,
        position: BridgePosition,
        forwarder: Option<ForwarderTarget<'_>>,
    ) -> bool {
        let bridge = match forwarder {
            Some(forwarder) => forwarder.retarget(ir, bridge),
            None => Some(bridge),
        };
        let Some(bridge) = bridge else {
            return false;
        };
        self.bridges.push(bridge);
        self.order.push(position);
        self.meta.push(meta);
        true
    }
}

/// Plan override and inherited-default bridges for `target`, appending them to `bridges` and
/// recording aligned entries in `meta` and the returned member-order vector.
pub(super) fn plan_class_bridges(
    ir: &IrFile,
    target: &BridgeTargetClass<'_>,
    facts: &OverrideBridgeFacts<'_>,
    superclasses: &SuperclassSources<'_>,
    argument_arrays: Option<&mut crate::function_argument_arrays::FunctionArgumentArrays>,
    bridges: &mut Vec<Bridge>,
    meta: &mut Vec<DerivedBridgeMeta>,
) -> Result<Vec<BridgePosition>, SkipReason> {
    let function_key = |overridden: &Overridden<'_, krusty::ir::IrFunctionOverride>| {
        let edge = &overridden.edge;
        (
            edge.implementation,
            edge.implementation_owner,
            edge.implementation_function,
        )
    };
    let property_key = |overridden: &Overridden<'_, krusty::ir::IrPropertyOverride>| {
        let edge = &overridden.edge;
        (
            edge.implementation,
            edge.implementation_owner,
            edge.implementation_getter,
        )
    };
    let overridden_functions = overridden_forwarders::functions(ir, target, superclasses);
    let overridden_properties = overridden_forwarders::properties(ir, target, superclasses);
    let needs_preorder = has_multi_edge_group(&overridden_functions, function_key)
        || has_multi_edge_group(&overridden_properties, property_key);
    let preorder = needs_preorder
        .then(|| {
            crate::member_dispatch::declaration_supertype_preorder(
                superclasses.classifiers,
                target.fq_name,
            )
            .map_err(|missing| SkipReason::MemberDispatch(missing.0))
        })
        .transpose()?;
    let function_overrides = order_override_edges(
        &overridden_functions,
        preorder.as_deref(),
        function_key,
        |overridden| overridden.edge.overridden_owner,
    );
    let property_overrides = order_override_edges(
        &overridden_properties,
        preorder.as_deref(),
        property_key,
        |overridden| overridden.edge.overridden_owner,
    );
    // An interface writes no forwarder for a default it inherits.
    let forwarders = InheritedForwarders {
        defaults: target.inherited_defaults,
        forwarders: if target.is_interface {
            Vec::new()
        } else {
            crate::inherited_default_realization::inherited_forwarders(
                ir,
                facts.callables,
                target.inherited_defaults,
                target.jvm_default,
            )
        },
    };
    let mut order = Vec::new();
    let mut sink = DerivedBridgeSink {
        bridges,
        order: &mut order,
        meta,
        forwarders: &forwarders,
    };
    superclass_method_bridges(
        ir,
        target,
        &function_overrides,
        facts,
        superclasses,
        argument_arrays,
        &mut sink,
    )?;
    property_bridges(
        ir,
        target,
        &property_overrides,
        facts,
        superclasses,
        &mut sink,
    )?;
    // A forwarder a specializing supertype types is not a declaration: its erased bridge
    // follows the class's own members' bridges.
    for (index, forwarder) in forwarders.forwarders.into_iter().enumerate() {
        let Some(forwarder) = forwarder.filter(|forwarder| !forwarder.keeps_signature) else {
            continue;
        };
        order.push(BridgePosition::of_inherited_declaration(index));
        meta.push(DerivedBridgeMeta {
            declared_here: true,
            module_internal_overridden: false,
            physical_name: true,
        });
        bridges.push(forwarder.bridge);
    }
    Ok(order)
}

/// Every bridge family this class needs, appended to `IrClass::bridges`.
pub(super) fn derive_bridges(
    ir: &mut IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    override_results: &crate::override_results::OverrideResults,
    argument_arrays: &mut crate::function_argument_arrays::FunctionArgumentArrays,
    jvm_default: crate::ir_emit::JvmDefaultMode,
    superclasses: &SuperclassSources<'_>,
) -> Result<(), SkipReason> {
    let facts = OverrideBridgeFacts {
        callables,
        override_results,
        jvm_default,
    };
    let mut meta_by_class = Vec::with_capacity(ir.classes.len());
    for cid in 0..ir.classes.len() {
        // Source-declared classes, declaration-owned enum-entry subclasses, and anonymous classes
        // copied at a reified inline call. Lambdas and callable-reference classes have
        // emitter-chosen supertypes and no Kotlin override edges. An enum-entry body contains
        // source override declarations. A reified copy carries those edges retargeted at its
        // specialized methods.
        let first = ir.classes[cid].bridges.len();
        let mut meta = vec![DerivedBridgeMeta::declared(); first];
        if !crate::override_results::realizes_overrides(ir, cid) {
            meta_by_class.push(meta);
            continue;
        }
        let mut bridges = std::mem::take(&mut ir.classes[cid].bridges);
        let fq_name = ir.classes[cid].fq_name;
        let target = BridgeTargetClass {
            fq_name,
            superclass_chain: ir.superclass_chain(fq_name),
            is_interface: ir.classes[cid].is_interface,
            is_value: ir.classes[cid].is_value,
            jvm_default: crate::declared_jvm_default::of_class(&ir.classes[cid], jvm_default),
            active_cid: Some(cid),
            function_overrides: ir
                .function_overrides
                .get(&fq_name)
                .map_or(&[], Vec::as_slice),
            property_overrides: ir
                .property_overrides
                .get(&fq_name)
                .map_or(&[], Vec::as_slice),
            inherited_defaults: ir
                .inherited_defaults
                .get(&fq_name)
                .map_or(&[], Vec::as_slice),
        };
        let order = plan_class_bridges(
            ir,
            &target,
            &facts,
            superclasses,
            Some(argument_arrays),
            &mut bridges,
            &mut meta,
        )?;
        declaration_order(&mut bridges[first..], &mut meta[first..], order);
        ir.classes[cid].bridges = bridges;
        meta_by_class.push(meta);
    }
    inherited::finalize_inherited_bridges(ir, &facts, superclasses, &meta_by_class)?;
    Ok(())
}

/// What a class inherits from its superclasses, by the source that declares each: the active
/// file's IR, the module's declaration records for a named source class another file declares,
/// and the classpath for a dependency.
pub(super) struct SuperclassSources<'a> {
    pub(super) classpath: &'a krusty::jvm::classpath::Classpath,
    pub(super) module: &'a krusty::backend::BackendModuleFacts,
    pub(super) classifiers: &'a crate::member_dispatch::CheckedDispatchClassifiers<'a>,
    pub(super) abstract_overrides: &'a crate::abstract_builtin_overrides::AbstractBuiltinOverrides,
    pub(super) module_name: &'a str,
}

fn has_multi_edge_group<'a, T, K: Eq + std::hash::Hash>(
    edges: &'a [T],
    key_of: impl Fn(&'a T) -> K,
) -> bool {
    let mut seen = krusty::fx_hash::HashSet::default();
    edges.iter().any(|edge| !seen.insert(key_of(edge)))
}

/// Order each implementation's override edges by declaration-order supertype DFS preorder so
/// bridge emission order and deduplicated overridden parameter names match `kotlinc`.
fn order_override_edges<'a, T, K: Eq + std::hash::Hash>(
    edges: &'a [T],
    preorder: Option<&[krusty::types::TypeName]>,
    key_of: impl Fn(&'a T) -> K,
    overridden_owner: impl Fn(&T) -> krusty::types::TypeName,
) -> Vec<&'a T> {
    let Some(preorder) = preorder else {
        return edges.iter().collect();
    };
    let mut group_ids: krusty::fx_hash::HashMap<K, usize> = krusty::fx_hash::HashMap::default();
    let mut keyed = edges
        .iter()
        .map(|edge| {
            let next_id = group_ids.len();
            let group = *group_ids.entry(key_of(edge)).or_insert(next_id);
            let owner = overridden_owner(edge);
            let rank = preorder
                .iter()
                .position(|&candidate| {
                    krusty::jvm::jvm_class_map::type_names_map_to_same_jvm_internal(
                        candidate, owner,
                    )
                })
                .unwrap_or(usize::MAX);
            ((group, rank), edge)
        })
        .collect::<Vec<_>>();
    keyed.sort_by_key(|(order_key, _)| *order_key);
    keyed.into_iter().map(|(_, edge)| edge).collect()
}

/// Where a bridge falls among the class's own, matching kotlinc's `irClass.declarations` order:
/// 1. `Declared(source_order)`: a source-declared member on this class, in source order.
/// 2. `Generated(member_index)`: a compiler-generated non-delegation member on this class
///    (such as a data class `componentN`), in `IrClass::methods` order.
/// 3. `Inherited(source_order)`: an inherited superclass implementation (in its declaring
///    class's source order, or `u32::MAX` when external/unknown).
/// 4. `InheritedDefault(index)`: an inherited interface-default forwarder, in the order the class
///    writes them.
/// 5. `Delegated(member_index)`: an interface delegation forwarder on this class, in
///    `IrClass::methods` order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum BridgeOrder {
    Declared(u32),
    Generated(u32),
    Inherited(u32),
    InheritedDefault(usize),
    Delegated(u32),
}

impl BridgeOrder {
    fn declared_function(ir: &IrFile, active_cid: Option<usize>, function: u32) -> Self {
        if let Some(order) = ir
            .facts(function)
            .source_order
            .as_ref()
            .copied()
            .filter(|&order| order != u32::MAX)
        {
            return Self::Declared(order);
        }
        let member_index = active_cid
            .and_then(|cid| ir.classes[cid].methods.iter().position(|&m| m == function))
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or(u32::MAX);
        if ir.interface_delegation_origins.contains_key(&function) {
            Self::Delegated(member_index)
        } else {
            Self::Generated(member_index)
        }
    }

    fn declared_property(source_order: Option<u32>) -> Self {
        match source_order.filter(|&order| order != u32::MAX) {
            Some(order) => Self::Declared(order),
            None => Self::Generated(u32::MAX),
        }
    }

    fn inherited(position: u32) -> Self {
        Self::Inherited(position)
    }
}

/// A bridge's place: its member's among the class's, then its own among the member's. The bridges
/// of one member keep the order they were derived in.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct BridgePosition {
    member: BridgeOrder,
    part: BridgePart,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum BridgePart {
    /// The bridge carrying the signature of the declaration an inherited default comes from.
    InheritedDeclaration,
    /// A bridge of a function or of a property's getter.
    FunctionOrGetter,
    /// A property's setter follows its getter with all of the getter's bridges.
    Setter,
}

impl BridgePosition {
    fn of_function(member: BridgeOrder) -> Self {
        Self {
            member,
            part: BridgePart::FunctionOrGetter,
        }
    }

    fn of_setter(member: BridgeOrder) -> Self {
        Self {
            member,
            part: BridgePart::Setter,
        }
    }

    fn of_inherited_declaration(index: usize) -> Self {
        Self {
            member: BridgeOrder::InheritedDefault(index),
            part: BridgePart::InheritedDeclaration,
        }
    }
}

/// The forwarders the class writes for the interface defaults it inherits, by what they realize.
struct InheritedForwarders<'a> {
    defaults: &'a [krusty::fir::ResolvedInheritedDefault],
    /// Parallel to `defaults`.
    forwarders: Vec<Option<crate::inherited_default_realization::InheritedForwarder>>,
}

/// One such forwarder, which every bridge of the member it realizes delegates to.
#[derive(Clone, Copy)]
struct ForwarderTarget<'a> {
    index: usize,
    forwarder: &'a crate::inherited_default_realization::InheritedForwarder,
}

impl<'a> InheritedForwarders<'a> {
    fn find(
        &'a self,
        realizes: impl Fn(&krusty::fir::ResolvedInheritedDefault) -> bool,
    ) -> Option<ForwarderTarget<'a>> {
        self.defaults
            .iter()
            .zip(&self.forwarders)
            .enumerate()
            .find_map(|(index, (default, forwarder))| {
                let forwarder = forwarder.as_ref().filter(|_| realizes(default))?;
                Some(ForwarderTarget { index, forwarder })
            })
    }

    fn of_function(
        &'a self,
        implementation: krusty::fir::ResolvedFunctionOverrideTarget,
    ) -> Option<ForwarderTarget<'a>> {
        self.find(|default| default.function == Some(implementation))
    }

    /// The forwarders of the property's getter and setter. The two are inherited together from one
    /// interface; a dependency's setter has an identity of its own, so it is found by its getter's
    /// property and receivers.
    fn of_property(
        &'a self,
        implementation: krusty::fir::ResolvedPropertyOverrideTarget,
    ) -> (Option<ForwarderTarget<'a>>, Option<ForwarderTarget<'a>>) {
        use krusty::fir::InheritedMemberName::{PropertyGetter, PropertySetter};
        let getter = self.find(|default| {
            matches!(default.name, PropertyGetter(_)) && default.accessor == Some(implementation)
        });
        let setter = getter.and_then(|getter| {
            let read = &self.defaults[getter.index];
            self.find(|default| {
                matches!((&default.name, &read.name), (PropertySetter(written), PropertyGetter(name)) if written == name)
                    && default.declaring_interface == read.declaring_interface
                    && default
                        .parameters
                        .split_last()
                        .is_some_and(|(_, receivers)| *receivers == *read.parameters)
            })
        });
        (getter, setter)
    }
}

impl ForwarderTarget<'_> {
    fn order(self) -> BridgeOrder {
        BridgeOrder::InheritedDefault(self.index)
    }

    /// Send `bridge`, derived for the declaration the default comes from, straight to the forwarder.
    /// `None` when `bridge` carries the forwarder's own signature. A forwarder that keeps the
    /// declaration's signature is what `bridge` already delegates to.
    fn retarget(self, ir: &IrFile, bridge: Bridge) -> Option<Bridge> {
        if self.forwarder.keeps_signature {
            return Some(bridge);
        }
        let forwarder = &self.forwarder.bridge;
        let erased = |parameters: &[Ty], result: Ty| {
            let parameters = parameters
                .iter()
                .copied()
                .map(bridge_erasure)
                .collect::<Vec<_>>();
            method_descriptor(&parameters, bridge_erasure(result))
        };
        let target_name = forwarder.target_name.clone().or(bridge.target_name);
        if target_name.is_none()
            && erased(&bridge.erased_params, bridge.erased_ret)
                == erased(&forwarder.concrete_params, forwarder.concrete_ret)
            && !value_class_result_difference(ir, bridge.erased_ret, forwarder.concrete_ret)
        {
            return None;
        }
        Some(Bridge {
            target_function: None,
            concrete_params: forwarder.concrete_params.clone(),
            concrete_ret: forwarder.concrete_ret,
            target_name,
            property_implementation: None,
            ..bridge
        })
    }
}

/// kotlinc's bridge lowering walks the class's declarations in order and adds each one's bridges
/// as it goes, so a property's bridges and a function's interleave by where the overriding members
/// are declared: source-declared members first, then compiler-generated non-delegation members
/// (such as data class `componentN`), then inherited implementations (in declaring-class order,
/// followed by external/interface-default implementations), and finally interface delegation
/// forwarders in `IrClass::methods` order.
fn declaration_order(
    bridges: &mut [Bridge],
    meta: &mut [DerivedBridgeMeta],
    order: Vec<BridgePosition>,
) {
    assert_eq!(
        bridges.len(),
        order.len(),
        "one position per derived bridge"
    );
    assert_eq!(
        bridges.len(),
        meta.len(),
        "one metadata record per derived bridge"
    );
    let mut keyed = order
        .into_iter()
        .zip(meta.iter().copied())
        .zip(bridges.iter().cloned())
        .collect::<Vec<_>>();
    keyed.sort_by_key(|((position, _), _)| *position);
    for ((slot, meta_slot), ((_, entry_meta), bridge)) in
        bridges.iter_mut().zip(meta.iter_mut()).zip(keyed)
    {
        *slot = bridge;
        *meta_slot = entry_meta;
    }
}

/// The name a bridge for a dependency's member function starts from.
pub(super) fn external_function_name(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    target: krusty::fir::ExternalCallableId,
) -> Result<String, SkipReason> {
    let callable = callables
        .callable_declaration(target)
        .ok_or(SkipReason::Bridges)?;
    // A value class in a dependency member's signature gives its JVM method kotlinc's mangled
    // name (`get-d1cXd_c`). The value-class pass derives that name for a bridge from the
    // supertype's parameters, as it does for a declaration of this module, so the bridge starts
    // from the Kotlin name; starting from the mangled one mangles it twice. An overridable member
    // cannot carry `@JvmName`, and an internal one keeps its module-suffixed name.
    if callable.visibility != krusty::types::Visibility::Internal
        && crate::value_classes::member_signature_is_mangled(
            ir,
            callable.source_receiver.iter().chain(&callable.params),
            &callable.ret,
        )
    {
        return Ok(callable.name.clone());
    }
    external_method_name(callables, target)
}

pub(super) fn external_method_name(
    callables: &krusty::backend::CheckedBackendCallables,
    target: krusty::fir::ExternalCallableId,
) -> Result<String, SkipReason> {
    let callable = callables
        .callable_declaration(target)
        .ok_or(SkipReason::Bridges)?;
    Ok(krusty::jvm::names::mapped_builtin_virtual_name(
        callable.physical_owner,
        callable.physical_name(),
        &callable.descriptor,
    )
    .to_owned())
}

/// A same-module override can see the member. A dependency's `internal` member is overridable
/// only from a friend module; otherwise the Kotlin name in this class is a different slot.
pub(super) fn sees_internal_member(
    classpath: &krusty::jvm::classpath::Classpath,
    owner: krusty::types::TypeName,
    external: bool,
) -> bool {
    !external || classpath.grants_internal_access(owner)
}

fn function_is_internal(ir: &IrFile, function: krusty::ir::FunId) -> bool {
    ir.method_visibility(function) == krusty::types::Visibility::Internal
}

fn module_function_name(ir: &IrFile, callable: krusty::fir::CallableId) -> Option<String> {
    ir.checked_callable_functions
        .get(&callable)
        .map(|function| ir.functions[*function as usize].name.clone())
}

fn function_target_is_internal(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    target: krusty::fir::ResolvedFunctionOverrideTarget,
) -> Result<bool, SkipReason> {
    match target {
        krusty::fir::ResolvedFunctionOverrideTarget::Module(callable) => Ok(ir
            .checked_callable_functions
            .get(&callable)
            .is_some_and(|function| function_is_internal(ir, *function))
            || ir
                .referenced_module_callables
                .get(&callable)
                .is_some_and(super::internal_names::module_callable_is_mangled)),
        krusty::fir::ResolvedFunctionOverrideTarget::External(callable) => callables
            .callable_declaration(callable)
            .ok_or(SkipReason::Bridges)
            .map(|fact| fact.visibility == krusty::types::Visibility::Internal),
    }
}

fn property_accessor(
    ir: &IrFile,
    property: krusty::fir::PropertyId,
    setter: bool,
) -> Option<krusty::ir::FunId> {
    let checked = ir.checked_properties.get(&property)?;
    let class = ir.classes.get(checked.class? as usize)?;
    let member = class
        .properties
        .iter()
        .find(|member| member.name == checked.name)?;
    if setter {
        member.setter
    } else {
        member.getter
    }
}

fn property_member(
    ir: &IrFile,
    property: krusty::fir::PropertyId,
) -> Option<&krusty::ir::IrProperty> {
    let checked = ir.checked_properties.get(&property)?;
    let class = ir.classes.get(checked.class? as usize)?;
    class
        .properties
        .iter()
        .find(|member| member.name == checked.name)
}

fn property_target_is_internal(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    target: krusty::fir::ResolvedPropertyOverrideTarget,
    setter: bool,
) -> Result<bool, SkipReason> {
    match target {
        krusty::fir::ResolvedPropertyOverrideTarget::Module(property) => {
            // A plain backing-field property has no accessor function. Its getter's visibility is
            // the property's; a setter may narrow that on its own declaration.
            if let Some(member) = property_member(ir, property) {
                return Ok(if setter {
                    member.setter_visibility == krusty::types::Visibility::Internal
                } else {
                    member.visibility == krusty::types::Visibility::Internal
                });
            }
            Ok(property_accessor(ir, property, setter)
                .is_some_and(|function| function_is_internal(ir, function))
                || ir
                    .referenced_module_properties
                    .get(&property)
                    .is_some_and(|property| {
                        if setter {
                            super::internal_names::module_setter_is_mangled(property)
                        } else {
                            super::internal_names::module_getter_is_mangled(property)
                        }
                    }))
        }
        krusty::fir::ResolvedPropertyOverrideTarget::External(callable) => callables
            .callable_declaration(callable)
            .ok_or(SkipReason::Bridges)
            .map(|fact| fact.visibility == krusty::types::Visibility::Internal),
    }
}

/// The common-IR function implementing `edge`: a compiler-generated forwarder's own function, or the
/// function lowered from the selected source declaration.
pub(super) fn implementation_function(
    ir: &IrFile,
    edge: &krusty::ir::IrFunctionOverride,
) -> Option<krusty::ir::FunId> {
    edge.implementation_function
        .or_else(|| match edge.implementation {
            krusty::fir::ResolvedFunctionOverrideTarget::Module(declaration) => {
                ir.checked_callable_functions.get(&declaration).copied()
            }
            krusty::fir::ResolvedFunctionOverrideTarget::External(_) => None,
        })
}

/// A method overriding a superclass method with a different erased signature (a generic or covariant
/// override) needs an `ACC_BRIDGE` method carrying the SUPERCLASS's descriptor that delegates to the
/// concrete override — without it a call through a base reference resolves to a method that is not there.
/// What bridge derivation reads of the module beyond the class being derived.
pub(super) struct OverrideBridgeFacts<'a> {
    pub(super) callables: &'a krusty::backend::CheckedBackendCallables,
    pub(super) override_results: &'a crate::override_results::OverrideResults,
    pub(super) jvm_default: crate::ir_emit::JvmDefaultMode,
}

fn superclass_method_bridges(
    ir: &IrFile,
    target: &BridgeTargetClass<'_>,
    function_overrides: &[&Overridden<'_, krusty::ir::IrFunctionOverride>],
    facts: &OverrideBridgeFacts<'_>,
    superclasses: &SuperclassSources<'_>,
    mut argument_arrays: Option<&mut crate::function_argument_arrays::FunctionArgumentArrays>,
    sink: &mut DerivedBridgeSink<'_>,
) -> Result<(), SkipReason> {
    let OverrideBridgeFacts {
        callables,
        override_results,
        jvm_default,
    } = *facts;
    let internal_name = target.fq_name;
    let is_packed_function_invoke = |owner| {
        krusty::libraries::function_classifiers::classifier(owner).is_some_and(|function| {
            !function.is_reflective() && krusty::jvm::names::uses_function_n(function.arity())
        })
    };
    for overridden in function_overrides {
        let edge = &*overridden.edge;
        let forwarder_result = overridden.forwarder_result;
        let own_fid = target
            .active_cid
            .and_then(|_| implementation_function(ir, edge));
        let declared_here = match target.active_cid {
            Some(cid) => {
                own_fid.is_some_and(|function| ir.classes[cid].methods.contains(&function))
            }
            None => edge.implementation_owner == internal_name,
        };
        if target.active_cid.is_some()
            && edge.implementation_owner == internal_name
            && !declared_here
        {
            continue;
        }
        // An implementation inherited from an interface compiled without compatibility is a
        // default method that carries its own bridges (`bridge method test(Object)` beside
        // `test(String)`), so a class compiled without compatibility has nothing to bridge.
        let owner_is_no_compatibility_interface = ir.classes.iter().any(|owner| {
            owner.fq_name == edge.implementation_owner
                && owner.is_interface
                && crate::declared_jvm_default::of_class(owner, jvm_default)
                    == crate::ir_emit::JvmDefaultMode::NoCompatibility
        }) || superclasses
            .module
            .classifier(edge.implementation_owner)
            .is_some_and(|owner| {
                owner.kind == krusty::libraries::TypeKind::Interface
                    && crate::declared_jvm_default::of_annotations(
                        owner.annotations.iter().map(|app| app.annotation),
                        jvm_default,
                    ) == crate::ir_emit::JvmDefaultMode::NoCompatibility
            });
        if edge.implementation_owner != internal_name
            && target.jvm_default == crate::ir_emit::JvmDefaultMode::NoCompatibility
            && owner_is_no_compatibility_interface
        {
            continue;
        }
        // The overridden declaration's own shape, unapplied, as the frontend recorded it on the
        // edge: bridge erasure applies to that, not to the call-site view through this class.
        let mut declared_parameters = edge.declared_parameters.clone();
        let mut declared_result = edge.declared_result;
        // An overridden declaration whose primitive result is realized as its wrapper is reached
        // through that wrapper. Dependency representation comes only from the exact frozen
        // callable fact; a missing fact fails this pass instead of falling back to the semantic
        // result.
        if let Some(result) = forwarder_result {
            declared_result = result;
        } else {
            match edge.overridden {
                krusty::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                    if override_results
                        .boxed_callable_result(ir, callable)
                        .is_some()
                    {
                        declared_result = Ty::nullable(declared_result);
                    }
                    if declared_parameters.len() == 1
                        && override_results
                            .collection_boxed_parameters
                            .module_callable_semantic_parameter(ir, callable)
                            .is_some()
                    {
                        declared_parameters[0] = Ty::nullable(declared_parameters[0]);
                    }
                }
                krusty::fir::ResolvedFunctionOverrideTarget::External(target) => {
                    if crate::override_results::external_boxed_result(
                        callables,
                        target,
                        edge.declared_result,
                    )?
                    .is_some()
                    {
                        declared_result = Ty::nullable(declared_result);
                    }
                    if crate::collection_boxed_parameters::CollectionBoxedParameters::external_callable_boxes_int_param(
                    ir,
                    callables,
                    edge.overridden,
                    &declared_parameters,
                ) {
                    declared_parameters[0] = Ty::nullable(declared_parameters[0]);
                }
                }
            }
        }
        let mut base_params = declared_parameters
            .iter()
            .copied()
            .map(bridge_erasure)
            .collect::<Vec<_>>();
        let mut base_ret = bridge_erasure(declared_result);
        let mut concrete_params = own_fid
            .map(|function| ir.functions[function as usize].params.clone())
            .unwrap_or_else(|| edge.implementation_parameters.clone());
        if concrete_params.len() == 1
            && (own_fid
                .is_some_and(|function| override_results.collection_boxed_parameters.boxes(function))
                || (own_fid.is_none()
                    && match edge.implementation {
                        krusty::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                            override_results
                                .collection_boxed_parameters
                                .module_callable_semantic_parameter(ir, callable)
                                .is_some()
                        }
                        krusty::fir::ResolvedFunctionOverrideTarget::External(_) => {
                            crate::collection_boxed_parameters::CollectionBoxedParameters::external_implementation_boxes(
                                ir,
                                callables,
                                edge,
                                &concrete_params,
                                superclasses.classpath,
                            )
                        }
                    }))
        {
            concrete_params[0] = Ty::nullable(concrete_params[0]);
        }
        // The implementation's JVM result: the wrapper where its primitive result is boxed, as it
        // is for an implementation inherited from another file's or module's declaration (or a
        // sibling delegation forwarder whose implementation target is an interface slot).
        let mut concrete_ret = match (own_fid, edge.implementation) {
            (Some(function), _) => override_results.physical_result(ir, function),
            (None, krusty::fir::ResolvedFunctionOverrideTarget::Module(callable))
                if override_results
                    .boxed_callable_result(ir, callable)
                    .is_some() =>
            {
                Ty::nullable(edge.implementation_result)
            }
            (None, krusty::fir::ResolvedFunctionOverrideTarget::External(implementation))
                if !edge.suspend
                    && crate::override_results::external_boxed_result(
                        callables,
                        implementation,
                        edge.implementation_result,
                    )?
                    .is_some() =>
            {
                Ty::nullable(edge.implementation_result)
            }
            (None, _)
                if superclasses.forwarder_boxes_result(
                    edge.implementation_owner,
                    edge.implementation_forwarder,
                    edge.implementation_result,
                ) =>
            {
                Ty::nullable(edge.implementation_result)
            }
            (None, _)
                if !edge.suspend
                    && target.active_cid.is_none()
                    && declared_here
                    && target.function_overrides.iter().any(|other| {
                        !other.suspend
                            && other.implementation_owner == internal_name
                            && other.implementation == edge.implementation
                            && !is_packed_function_invoke(other.overridden_owner)
                            && crate::override_results::scalar_over_reference(
                                edge.implementation_result,
                                other.declared_result,
                            )
                    }) =>
            {
                Ty::nullable(edge.implementation_result)
            }
            (None, _) => edge.implementation_result,
        };
        // A bridge carries the overridden declaration's signature, so kotlinc names its parameters
        // after that declaration's, not the override's.
        let mut parameter_identities = edge.overridden_parameter_identities.clone();
        // A compiler plugin appends the same generated parameters to a declaration and to its
        // override (Compose's composer and `$changed`), so they belong to both signatures and make
        // no difference between them.
        if let Some(function) = own_fid.filter(|function| {
            ir.plugin_extended_signatures.contains(function)
                && concrete_params.len() > declared_parameters.len()
        }) {
            let generated = concrete_params.len() - declared_parameters.len();
            base_params.extend(
                concrete_params[concrete_params.len() - generated..]
                    .iter()
                    .copied()
                    .map(bridge_erasure),
            );
            declared_parameters
                .extend_from_slice(&concrete_params[concrete_params.len() - generated..]);
            if let Some(facts) = ir.facts(function).params.as_ref() {
                parameter_identities.extend(
                    facts.identities[facts.identities.len().saturating_sub(generated)..]
                        .iter()
                        .filter_map(|identity| identity.source_name.clone())
                        .map(|name| krusty::fir::ResolvedParameterIdentity::Source(name.into())),
                );
            }
        }
        let suspend_function_supertype =
            krusty::libraries::function_classifiers::classifier(edge.overridden_owner)
                .is_some_and(|function| function.is_suspend() && !function.is_reflective());
        if suspend_function_supertype {
            // `SuspendFunctionN.invoke` is realized as `Function{N+1}.invoke`, whose continuation is
            // the ordinary type parameter `P{N+1}`: its erased descriptor takes `Object` where the
            // CPS override takes `Continuation`, so the bridge always exists and is built here in
            // its final CPS form (kotlinc's `invoke(Object)Object` casting to `Continuation`).
            base_params.push(Ty::nullable(Ty::obj("kotlin/Any")));
            base_ret = Ty::nullable(Ty::obj("kotlin/Any"));
            concrete_params.push(Ty::obj("kotlin/coroutines/Continuation"));
            concrete_ret = base_ret;
            declared_parameters.push(Ty::obj("kotlin/coroutines/Continuation"));
            parameter_identities.push(krusty::fir::ResolvedParameterIdentity::SuspendCompletion);
        }
        let packed_arguments =
            krusty::libraries::function_classifiers::classifier(edge.overridden_owner)
                .is_some_and(|function| !function.is_reflective())
                && krusty::jvm::names::uses_function_n(base_params.len());
        if packed_arguments {
            base_params = vec![Ty::array(Ty::nullable(Ty::obj("kotlin/Any")))];
        }
        let own_params = concrete_params
            .iter()
            .copied()
            .map(bridge_erasure)
            .collect::<Vec<_>>();
        let own_ret = bridge_erasure(concrete_ret);
        let target_name = if let Some(function) = own_fid {
            ir.functions[function as usize].name.clone()
        } else {
            match edge.implementation {
                krusty::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                    module_function_name(ir, callable).unwrap_or_else(|| edge.name.clone())
                }
                krusty::fir::ResolvedFunctionOverrideTarget::External(_)
                    if superclasses.generates_forwarder(edge.implementation_owner) =>
                {
                    edge.name.clone()
                }
                krusty::fir::ResolvedFunctionOverrideTarget::External(target) => {
                    external_function_name(ir, callables, target)?
                }
            }
        };
        let bridge_name = match edge.overridden {
            _ if forwarder_result.is_some() => target_name.clone(),
            krusty::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                module_function_name(ir, callable).unwrap_or_else(|| edge.name.clone())
            }
            krusty::fir::ResolvedFunctionOverrideTarget::External(target) => {
                external_function_name(ir, callables, target)?
            }
        };
        // A public override of an internal member keeps the Kotlin name. The internal declaration's
        // JVM name gains `$<module>` after this pass, so the bridge has to exist even while the two
        // names still match. Whether that name difference is the internal slot, rather than a mapped
        // builtin (`size` / `getSize`), is the declaration's visibility. A module that cannot see an
        // internal member does not publish its slot, even when `override` is required by another
        // visible declaration of the same Kotlin name. A public JVM name is never that slot.
        let sees_internal = sees_internal_member(
            superclasses.classpath,
            edge.overridden_owner,
            matches!(
                edge.overridden,
                krusty::fir::ResolvedFunctionOverrideTarget::External(_)
            ),
        );
        let overridden_internal = forwarder_result.is_none()
            && function_target_is_internal(ir, callables, edge.overridden)?;
        if !sees_internal && overridden_internal {
            continue;
        }
        let internal_name_bridge = sees_internal
            && overridden_internal
            && !function_target_is_internal(ir, callables, edge.implementation)?;
        // A Kotlin superclass that already overrides the member published its final special
        // bridge. This override still needs an erased bridge when that bridge's descriptor
        // differs (`Object remove(int)` beside the inherited `final int remove(int)`); the
        // identical descriptor is dropped once the superclass's final methods are known.
        let special = matches!(
            edge.overridden,
            krusty::fir::ResolvedFunctionOverrideTarget::External(_)
        ) && bridge_name != edge.name
            && !overridden_internal
            && !edge.has_kotlin_superclass_override;
        if bridge_name != target_name
            && inherited::inherits_final_special_bridge(
                ir,
                target.superclass_chain,
                superclasses,
                &bridge_name,
                &method_descriptor(&base_params, base_ret),
            )
        {
            continue;
        }
        krusty::trace_compiler!(
            "bridges",
            "stable override class={internal_name} implementation={:?} owner={} overridden={:?} owner={} source={} bridge={} target={} declared={base_params:?}->{base_ret:?} concrete={own_params:?}->{own_ret:?}",
            edge.implementation,
            edge.implementation_owner,
            edge.overridden,
            edge.overridden_owner,
            edge.name,
            bridge_name,
            target_name,
        );
        // Bridge necessity is a JVM-descriptor question. Semantic types may still differ only in
        // arguments owned by different declarations (`Iterator<T-super>` vs `Iterator<T-class>`),
        // while erasure gives both methods the exact same descriptor. Comparing `Ty` structurally
        // in that case manufactured a same-name/same-descriptor bridge which could only call itself.
        let value_class_return_difference = value_class_result_difference(ir, base_ret, own_ret);
        if method_descriptor(&base_params, base_ret) == method_descriptor(&own_params, own_ret)
            && bridge_name == target_name
            && !value_class_return_difference
            && !internal_name_bridge
        {
            continue;
        }
        // A suspend override: the CPS rewrite gives BOTH the base declaration and the override the
        // same trailing `Continuation` parameter and an `Object` return, so a RETURN-only erasure
        // difference vanishes — no bridge exists to build (probed: kotlinc emits a single
        // `byId(int, Continuation)` for `Repo<T>.byId(Int): T?`). A VALUE-parameter difference or a
        // value-class-mangled target still needs a bridge. Record it in declared form here so the
        // value-class pass can apply its one canonical mangle/box/unbox realization; the suspend pass
        // later converts both bridge sides to the CPS descriptor.
        if !suspend_function_supertype
            && (edge.suspend || own_fid.is_some_and(|function| ir.suspend_funs.contains(&function)))
        {
            let vc_ret = own_ret
                .non_null()
                .obj_internal()
                .is_some_and(|n| crate::value_classes::is_boxed_value_class(ir, n));
            if base_params == own_params && !vc_ret && !internal_name_bridge {
                continue;
            }
        }
        if parameter_identities.len() != concrete_params.len()
            || declared_parameters.len() != concrete_params.len()
        {
            return Err(SkipReason::Bridges);
        }
        let parameters: Vec<BridgeParameter> = parameter_identities
            .into_iter()
            .zip(declared_parameters)
            .map(|(identity, semantic)| BridgeParameter { identity, semantic })
            .collect();
        if let Some(existing) = sink.bridges.iter_mut().find(|bridge| {
            bridge.name == bridge_name
                && bridge.erased_params == base_params
                && bridge.erased_ret == base_ret
        }) {
            // Several resolved override edges erase to one physical bridge. The nearest
            // declaration (`AbstractCollection.contains`, a Java `HashSet.remove`) need not be the
            // collection member that carries the type-safe role; a farther edge
            // (`Collection.contains`) does. kotlinc's special bridge is that declaration's, so
            // the bridge takes its role and its parameters from that edge.
            if existing.collection_barrier.is_none() && edge.collection_barrier.is_some() {
                existing.collection_barrier = edge.collection_barrier;
                existing.overridden_owner = Some(edge.overridden_owner);
                existing.parameters = parameters;
            }
            continue;
        }
        let target_name =
            (internal_name_bridge || bridge_name != target_name).then_some(target_name);
        let bridge = Bridge {
            kind: BridgeKind::Function,
            target_function: own_fid,
            overridden_owner: Some(edge.overridden_owner),
            collection_barrier: edge.collection_barrier,
            parameters,
            name: bridge_name,
            erased_params: base_params,
            erased_ret: base_ret,
            concrete_params,
            concrete_ret,
            target_ret: None,
            barrier_plan: None,
            special,
            module_name_bridge: internal_name_bridge,
            target_name,
            property_implementation: None,
            suspends: edge.suspend && !suspend_function_supertype,
            forwarded_member: None,
        };
        let forwarder = (!declared_here)
            .then(|| sink.forwarders.of_function(edge.implementation))
            .flatten();
        let member = match (own_fid.filter(|_| declared_here), forwarder) {
            (Some(function), _) => BridgeOrder::declared_function(ir, target.active_cid, function),
            (None, Some(forwarder)) => forwarder.order(),
            (None, None) => match edge.implementation {
                krusty::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                    BridgeOrder::inherited(
                        own_fid
                            .and_then(|function| ir.facts(function).source_order.as_ref().copied())
                            .or_else(|| superclasses.module.callable_source_order(callable))
                            .unwrap_or(u32::MAX),
                    )
                }
                krusty::fir::ResolvedFunctionOverrideTarget::External(_) => {
                    BridgeOrder::inherited(u32::MAX)
                }
            },
        };
        let meta = DerivedBridgeMeta {
            declared_here,
            module_internal_overridden: overridden_internal
                && matches!(
                    edge.overridden,
                    krusty::fir::ResolvedFunctionOverrideTarget::Module(_)
                ),
            physical_name: overridden_internal
                && matches!(
                    edge.overridden,
                    krusty::fir::ResolvedFunctionOverrideTarget::External(_)
                ),
        };
        let pushed = sink.push(
            ir,
            bridge,
            meta,
            BridgePosition::of_function(member),
            forwarder,
        );
        if pushed && packed_arguments {
            if let Some(arrays) = argument_arrays.as_deref_mut() {
                let bridge = sink.bridges.last().expect("the bridge just pushed");
                arrays.record(internal_name, bridge);
            }
        }
    }
    Ok(())
}

/// A property overriding a supertype property with a different erased type (a covariant override
/// `from: Sub` over `from: Super`, or a generic `val x: T` erased to `Object` overridden with a concrete
/// type) needs a synthetic `getX()` returning the supertype's erased type that delegates to the concrete
/// getter — else a call through a supertype reference resolves to a getter that does not exist. A `var`
/// override needs the matching `setX(erased)`, else a write through the supertype silently no-ops.
fn property_bridges(
    ir: &IrFile,
    target: &BridgeTargetClass<'_>,
    property_overrides: &[&Overridden<'_, krusty::ir::IrPropertyOverride>],
    facts: &OverrideBridgeFacts<'_>,
    superclasses: &SuperclassSources<'_>,
    sink: &mut DerivedBridgeSink<'_>,
) -> Result<(), SkipReason> {
    let OverrideBridgeFacts { callables, .. } = *facts;
    let internal_name = target.fq_name;
    for overridden in property_overrides {
        let edge = &*overridden.edge;
        let forwarder_result = overridden.forwarder_result;
        let implementation_property = match edge.implementation.checked() {
            Some(krusty::fir::ResolvedPropertyOverrideTarget::Module(declaration)) => {
                ir.checked_properties.get(&declaration)
            }
            _ => None,
        };
        let declared_here = match target.active_cid {
            Some(cid) => match edge.implementation_getter {
                Some(getter) => ir.classes[cid].methods.contains(&getter),
                None => implementation_property
                    .and_then(|property| property.class)
                    .is_some_and(|declaration| {
                        crate::override_results::realizes_members_of(ir, cid, declaration)
                    }),
            },
            None => edge.implementation_owner == internal_name,
        };
        if target.active_cid.is_some()
            && edge.implementation_owner == internal_name
            && !declared_here
        {
            continue;
        }
        let source_getter = property_getter_name(&edge.name);
        let target_getter = if let Some(function) = edge.implementation_getter {
            ir.functions[function as usize].name.clone()
        } else {
            match edge.implementation.checked() {
                Some(krusty::fir::ResolvedPropertyOverrideTarget::Module(property)) => {
                    property_accessor(ir, property, false)
                        .map(|function| ir.functions[function as usize].name.clone())
                        .unwrap_or_else(|| source_getter.clone())
                }
                Some(krusty::fir::ResolvedPropertyOverrideTarget::External(_))
                    if superclasses.generates_forwarder(edge.implementation_owner) =>
                {
                    source_getter.clone()
                }
                Some(krusty::fir::ResolvedPropertyOverrideTarget::External(target)) => {
                    external_method_name(callables, target)?
                }
                None => return Err(SkipReason::Bridges),
            }
        };
        let bridge_getter = match edge.overridden {
            _ if forwarder_result.is_some() => target_getter.clone(),
            krusty::fir::ResolvedPropertyOverrideTarget::Module(property) => {
                property_accessor(ir, property, false)
                    .map(|function| ir.functions[function as usize].name.clone())
                    .unwrap_or_else(|| source_getter.clone())
            }
            krusty::fir::ResolvedPropertyOverrideTarget::External(target) => {
                external_method_name(callables, target)?
            }
        };
        let sees_internal = sees_internal_member(
            superclasses.classpath,
            edge.overridden_owner,
            matches!(
                edge.overridden,
                krusty::fir::ResolvedPropertyOverrideTarget::External(_)
            ),
        );
        let overridden_getter_internal = forwarder_result.is_none()
            && property_target_is_internal(ir, callables, edge.overridden, false)?;
        let overridden_setter_internal = forwarder_result.is_none()
            && property_target_is_internal(ir, callables, edge.overridden, true)?;
        let internal_getter_bridge = sees_internal
            && overridden_getter_internal
            && !property_implementation_is_internal(ir, callables, edge, false)?;
        let internal_setter_bridge = sees_internal
            && edge.overridden_setter_value.is_some()
            && edge.implementation_mutable
            && overridden_setter_internal
            && !property_implementation_is_internal(ir, callables, edge, true)?;
        // Same rule as a method: an internal accessor belongs to a friend. Visibility decides
        // that, not a `$` in the JVM name. Another visible property of the Kotlin name does not
        // make this class the internal slot's override.
        if !sees_internal && overridden_getter_internal {
            continue;
        }
        krusty::trace_compiler!(
            "bridges",
            "stable property override class={internal_name} implementation={:?} owner={} overridden={:?} owner={} source={} bridge={bridge_getter} target={target_getter} covering={:?}",
            edge.implementation,
            edge.implementation_owner,
            edge.overridden,
            edge.overridden_owner,
            edge.name,
            edge.has_kotlin_superclass_override,
        );
        let declared_receiver = edge.declared_receiver.map(bridge_erasure);
        let implementation_receiver = edge.implementation_receiver.map(bridge_erasure);
        let getter_results =
            PropertyGetterResults::of(ir, target, overridden, facts, superclasses)?;
        let contexts = if target.active_cid.is_some() {
            implementation_context_parameter_types(ir, edge)
        } else {
            edge.implementation_contexts.clone()
        };
        // An accessor of a property with context parameters takes them before its value, so the
        // accessor bridges below, which take the value alone, cannot stand in for it. Where the
        // override and the declaration agree on every erased type, the override's own accessors
        // already have the declaration's descriptors and nothing bridges.
        if !contexts.is_empty()
            && krusty::jvm::names::same_type_descriptor(
                getter_results.declared,
                getter_results.implementation,
            )
            && !value_class_result_difference(
                ir,
                getter_results.declared,
                getter_results.implementation,
            )
        {
            continue;
        }
        // As for a function: `Z` over `Z?` shares a descriptor before value classes are erased,
        // but each getter is named by its own value-class result (`getP-<hash>()I` beside the
        // supertype's `getP-<other hash>()LZ;`), so the supertype's getter needs its bridge.
        if krusty::jvm::names::same_type_descriptor(
            getter_results.declared,
            getter_results.implementation,
        ) && !value_class_result_difference(
            ir,
            getter_results.declared,
            getter_results.implementation,
        ) && match (declared_receiver, implementation_receiver) {
            (None, None) => true,
            (Some(declared), Some(implementation)) => {
                krusty::jvm::names::same_type_descriptor(declared, implementation)
            }
            _ => false,
        } && bridge_getter == target_getter
            && !internal_getter_bridge
            && !internal_setter_bridge
        {
            continue;
        }
        // A Kotlin superclass that already overrides the getter owns its final special bridge;
        // this class keeps only an erased bridge whose descriptor is not that final method, which
        // the inherited-bridge pass decides.
        let bridge_descriptor = method_descriptor(
            &declared_receiver.into_iter().collect::<Vec<_>>(),
            bridge_erasure(getter_results.declared),
        );
        if bridge_getter != target_getter
            && inherited::inherits_final_special_bridge(
                ir,
                target.superclass_chain,
                superclasses,
                &bridge_getter,
                &bridge_descriptor,
            )
        {
            continue;
        }
        // A compiler-generated accessor (a delegation forwarder) takes its own place among the
        // class's members, as a forwarding function does; the property it implements is another
        // class's declaration.
        let member = match edge.implementation_getter {
            Some(getter) if declared_here => {
                BridgeOrder::declared_function(ir, target.active_cid, getter)
            }
            _ if declared_here => BridgeOrder::declared_property(
                implementation_property.map(|property| property.source_order),
            ),
            _ => BridgeOrder::inherited(match edge.implementation.checked() {
                Some(krusty::fir::ResolvedPropertyOverrideTarget::Module(property)) => superclasses
                    .module
                    .property_source_order(property)
                    .unwrap_or(u32::MAX),
                _ => u32::MAX,
            }),
        };
        let (getter_forwarder, setter_forwarder) = match edge.implementation.checked() {
            Some(implementation) if !declared_here => sink.forwarders.of_property(implementation),
            _ => (None, None),
        };
        let accessors = AccessorPlaces {
            getter: BridgePosition::of_function(
                getter_forwarder.map_or(member, ForwarderTarget::order),
            ),
            setter: BridgePosition::of_setter(
                setter_forwarder.map_or(member, ForwarderTarget::order),
            ),
            getter_forwarder,
            setter_forwarder,
        };
        if let (Some(declared), Some(implementation)) =
            (edge.declared_receiver, edge.implementation_receiver)
        {
            push_member_extension_accessor_bridges(
                ir,
                target,
                edge,
                MemberExtensionShape {
                    declared_receiver: declared,
                    implementation_receiver: implementation,
                    getter_results,
                },
                DerivedBridgeMeta {
                    declared_here,
                    module_internal_overridden: false,
                    physical_name: false,
                },
                &accessors,
                sink,
            );
            continue;
        }
        let setter_target = edge
            .implementation_setter
            .map(|function| ir.functions[function as usize].name.clone())
            .unwrap_or_else(|| property_setter_name(&edge.name));
        push_property_bridge(
            ir,
            target,
            edge,
            getter_results,
            PropertyBridgeNames {
                getter_name: bridge_getter,
                getter_target: target_getter,
                setter_target,
                internal_getter: internal_getter_bridge,
                internal_setter: internal_setter_bridge,
                overridden_getter_internal,
                overridden_setter_internal,
                declared_here,
                contexts,
            },
            &accessors,
            sink,
        )?;
    }
    Ok(())
}

/// Whether an override's result differs from the overridden one's in a way that names the two
/// apart once value classes are realized: either mentions a boxed value class, and they differ
/// (`Z` over `Z?`, `Z` over `T`). kotlinc names each member by its own value-class result, so the
/// override and the overridden member are distinct JVM methods even where the unerased
/// descriptors agree.
pub(super) fn value_class_result_difference(ir: &IrFile, declared: Ty, implementation: Ty) -> bool {
    declared != implementation
        && [declared, implementation].into_iter().any(|result| {
            result
                .non_null()
                .obj_internal()
                .is_some_and(|name| crate::value_classes::is_boxed_value_class(ir, name))
        })
}

fn property_implementation_is_internal(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    edge: &krusty::ir::IrPropertyOverride,
    setter: bool,
) -> Result<bool, SkipReason> {
    match edge.implementation.checked() {
        Some(target) => property_target_is_internal(ir, callables, target, setter),
        None => {
            let accessor = if setter {
                edge.implementation_setter
            } else {
                edge.implementation_getter
            };
            Ok(accessor.is_some_and(|function| function_is_internal(ir, function)))
        }
    }
}

fn implementation_context_parameter_types(
    ir: &IrFile,
    edge: &krusty::ir::IrPropertyOverride,
) -> Vec<Ty> {
    edge.implementation.checked().map_or_else(
        || edge.implementation_contexts.clone(),
        |target| context_parameter_types(ir, target),
    )
}

/// The context parameters a module property's accessors take before its value.
fn context_parameter_types(
    ir: &IrFile,
    target: krusty::fir::ResolvedPropertyOverrideTarget,
) -> Vec<Ty> {
    match target {
        krusty::fir::ResolvedPropertyOverrideTarget::Module(property) => {
            match ir.local_property_layouts.get(&property) {
                Some(krusty::ir::IrLocalPropertyLayout::Member {
                    context_parameters, ..
                }) => context_parameters.clone(),
                _ => Vec::new(),
            }
        }
        krusty::fir::ResolvedPropertyOverrideTarget::External(_) => Vec::new(),
    }
}

/// The types of a member-extension property on the two sides of its accessors' bridges.
struct MemberExtensionShape {
    declared_receiver: Ty,
    implementation_receiver: Ty,
    getter_results: PropertyGetterResults,
}

/// A member-extension property's accessors are ordinary methods taking the receiver
/// (`getX(receiver)`, `setX(receiver, value)`), so their bridges have the function shape: the
/// overridden declaration's erased receiver and type delegating to the implementation's accessors.
fn push_member_extension_accessor_bridges(
    ir: &IrFile,
    target: &BridgeTargetClass<'_>,
    edge: &krusty::ir::IrPropertyOverride,
    shape: MemberExtensionShape,
    meta: DerivedBridgeMeta,
    places: &AccessorPlaces<'_>,
    sink: &mut DerivedBridgeSink<'_>,
) {
    let MemberExtensionShape {
        declared_receiver,
        implementation_receiver,
        getter_results,
    } = shape;
    let own = |accessor: Option<u32>| {
        target
            .active_cid
            .and_then(|cid| accessor.filter(|f| ir.classes[cid].methods.contains(f)))
    };
    let (getter, setter) = (
        own(edge.implementation_getter),
        own(edge.implementation_setter),
    );
    let receiver = BridgeParameter {
        identity: krusty::fir::ResolvedParameterIdentity::ExtensionReceiver,
        semantic: declared_receiver,
    };
    let accessor = |name, target_function, erased_ret, concrete_ret| Bridge {
        kind: BridgeKind::Function,
        target_function,
        overridden_owner: None,
        collection_barrier: None,
        parameters: vec![receiver.clone()],
        name,
        erased_params: vec![bridge_erasure(declared_receiver)],
        erased_ret,
        concrete_params: vec![implementation_receiver],
        concrete_ret,
        target_ret: None,
        barrier_plan: None,
        special: false,
        module_name_bridge: false,
        target_name: None,
        property_implementation: None,
        suspends: false,
        forwarded_member: None,
    };
    let mut accessors = vec![(
        accessor(
            property_getter_name(&edge.name),
            getter,
            bridge_erasure(getter_results.declared),
            getter_results.implementation,
        ),
        places.getter,
        places.getter_forwarder,
    )];
    if let (Some(value), true) = (&edge.overridden_setter_value, edge.implementation_mutable) {
        let mut setter = accessor(property_setter_name(&edge.name), setter, Ty::Unit, Ty::Unit);
        setter.parameters.push(BridgeParameter {
            identity: value.clone(),
            semantic: edge.declared_type,
        });
        setter
            .erased_params
            .push(bridge_erasure(edge.declared_type));
        setter.concrete_params.push(edge.implementation_type);
        accessors.push((setter, places.setter, places.setter_forwarder));
    }
    for (bridge, position, forwarder) in accessors {
        if !sink.bridges.iter().any(|existing| {
            existing.name == bridge.name && existing.erased_params == bridge.erased_params
        }) {
            sink.push(ir, bridge, meta, position, forwarder);
        }
    }
}

/// `getV$main` or `getP-HASH$lib1` shares its suffix with `setV$main` / `setP-HASH$lib1`.
fn setter_name_with_getter_suffix(property: &str, getter_jvm: &str) -> String {
    let getter = property_getter_name(property);
    let setter = property_setter_name(property);
    match getter_jvm.strip_prefix(&getter) {
        Some(rest) if rest.starts_with('$') || rest.starts_with('-') => format!("{setter}{rest}"),
        _ => setter,
    }
}

/// The `get<X>()` bridge (and, for a `var` override, the `set<X>()` one). A bridge already recorded
/// under the accessor's name and descriptor wins — the first supertype in the walk is the nearest
/// one. Each delegates to the implementation's own accessor function when this class declares it.
struct PropertyBridgeNames {
    getter_name: String,
    getter_target: String,
    setter_target: String,
    internal_getter: bool,
    internal_setter: bool,
    /// The overridden getter is `internal`: its JVM name is the module slot, not a mapped builtin.
    overridden_getter_internal: bool,
    overridden_setter_internal: bool,
    declared_here: bool,
    /// The context parameters both accessors take before the value, which a bridge forwards.
    contexts: Vec<Ty>,
}

/// Where a property's accessor bridges stand, and the forwarders they delegate to when the class
/// inherits the property's default accessors.
struct AccessorPlaces<'a> {
    getter: BridgePosition,
    setter: BridgePosition,
    getter_forwarder: Option<ForwarderTarget<'a>>,
    setter_forwarder: Option<ForwarderTarget<'a>>,
}

fn push_property_bridge(
    ir: &IrFile,
    target: &BridgeTargetClass<'_>,
    edge: &krusty::ir::IrPropertyOverride,
    getter_results: PropertyGetterResults,
    names: PropertyBridgeNames,
    places: &AccessorPlaces<'_>,
    sink: &mut DerivedBridgeSink<'_>,
) -> Result<(), SkipReason> {
    let PropertyBridgeNames {
        getter_name,
        getter_target,
        setter_target,
        internal_getter: internal_getter_bridge,
        internal_setter: internal_setter_bridge,
        overridden_getter_internal,
        overridden_setter_internal,
        declared_here,
        contexts,
    } = names;
    // The bridge names its context parameters after the overridden property's declaration, so the
    // checked edge must carry one identity per context.
    if edge.declared_context_identities.len() != contexts.len() {
        return Err(SkipReason::Bridges);
    }
    let context_parameters = || {
        contexts
            .iter()
            .zip(&edge.declared_context_identities)
            .map(|(ty, identity)| BridgeParameter {
                identity: identity.clone(),
                semantic: *ty,
            })
            .collect::<Vec<_>>()
    };
    let erased_contexts = contexts
        .iter()
        .map(|ty| bridge_erasure(*ty))
        .collect::<Vec<_>>();
    let own = |accessor: Option<u32>| {
        target
            .active_cid
            .and_then(|cid| accessor.filter(|f| ir.classes[cid].methods.contains(f)))
    };
    let (getter, setter) = (
        own(edge.implementation_getter),
        own(edge.implementation_setter),
    );
    // A boxed getter can need one bridge per overridden slot (`getSize()I` for an `Int` slot and
    // `getSize()Object` for a type parameter's), so a recorded bridge covers this one only when its
    // descriptor is the same.
    let has_getter = sink.bridges.iter().any(|b| {
        b.name == getter_name
            && b.erased_params.len() == contexts.len()
            && krusty::jvm::names::same_type_descriptor(
                bridge_erasure(b.erased_ret),
                bridge_erasure(getter_results.declared),
            )
    });
    if !has_getter {
        let target_name =
            (internal_getter_bridge || getter_name != getter_target).then_some(getter_target);
        // As for a function, the name an internal slot publishes (`getV$lib`) is not a builtin's
        // mapped JVM name, so its bridge is an ordinary overridable one, not a final special bridge.
        // So is a value class's: kotlinc's `JvmInlineClassLowering` replaces the accessor with a
        // member that no longer belongs to the property, so `BridgeLowering` finds no special
        // property under it and bridges the builtin's mapped name (`size()`) like any other
        // override, synthetic and without a generic signature.
        let special = !internal_getter_bridge
            && !overridden_getter_internal
            && !target.is_value
            && getter_name != property_getter_name(&edge.name);
        let overridden_is_module = matches!(
            edge.overridden,
            krusty::fir::ResolvedPropertyOverrideTarget::Module(_)
        );
        let meta = DerivedBridgeMeta {
            declared_here,
            module_internal_overridden: overridden_getter_internal && overridden_is_module,
            physical_name: overridden_getter_internal && !overridden_is_module,
        };
        let bridge = Bridge {
            kind: BridgeKind::PropertyGetter,
            target_function: getter,
            overridden_owner: None,
            collection_barrier: None,
            parameters: context_parameters(),
            name: getter_name.clone(),
            erased_params: erased_contexts.clone(),
            erased_ret: getter_results.declared,
            concrete_params: contexts.clone(),
            concrete_ret: getter_results.implementation,
            target_ret: None,
            barrier_plan: None,
            special,
            module_name_bridge: internal_getter_bridge,
            target_name,
            property_implementation: property_implementation(edge, BridgeAccessorRole::Getter),
            suspends: false,
            forwarded_member: None,
        };
        sink.push(ir, bridge, meta, places.getter, places.getter_forwarder);
    }
    let Some(value) = edge
        .overridden_setter_value
        .clone()
        .filter(|_| edge.implementation_mutable)
    else {
        return Ok(());
    };
    // The setter keeps the declared types: over a slot whose getter only differs by the boxed
    // result, the setter's descriptor is already the implementation's own.
    let setter_param = bridge_erasure(edge.declared_type);
    // The getter bridge already uses the overridden accessor's JVM name (`getV$main`). The setter
    // has no separate external identity on the edge, so it takes that same suffix (`setV$main`).
    // A same-module override still spells the Kotlin accessor here; the suffix pass renames the
    // bridge afterwards. It has to be recorded now, with `target_name` equal to that Kotlin name,
    // or the value-class retain drops it as a duplicate of the public setter.
    let sname = setter_name_with_getter_suffix(&edge.name, &getter_name);
    let has_setter = (!internal_setter_bridge
        && sname == setter_target
        && krusty::jvm::names::same_type_descriptor(setter_param, edge.implementation_type))
        || sink.bridges.iter().any(|b| {
            b.name == sname
                && b.erased_params.len() == contexts.len() + 1
                && krusty::jvm::names::same_type_descriptor(
                    bridge_erasure(b.erased_params[contexts.len()]),
                    setter_param,
                )
        });
    if !has_setter {
        let setter_target_name =
            (internal_setter_bridge || sname != setter_target).then_some(setter_target);
        let overridden_is_module = matches!(
            edge.overridden,
            krusty::fir::ResolvedPropertyOverrideTarget::Module(_)
        );
        let meta = DerivedBridgeMeta {
            declared_here,
            module_internal_overridden: overridden_setter_internal && overridden_is_module,
            physical_name: overridden_setter_internal && !overridden_is_module,
        };
        let bridge = Bridge {
            kind: BridgeKind::PropertySetter,
            target_function: setter,
            overridden_owner: None,
            collection_barrier: None,
            parameters: context_parameters()
                .into_iter()
                .chain([BridgeParameter {
                    identity: value,
                    semantic: edge.declared_type,
                }])
                .collect(),
            name: sname,
            erased_params: contexts
                .iter()
                .copied()
                .chain([edge.declared_type])
                .collect(),
            erased_ret: Ty::Unit,
            concrete_params: contexts
                .iter()
                .copied()
                .chain([edge.implementation_type])
                .collect(),
            concrete_ret: Ty::Unit,
            target_ret: None,
            barrier_plan: None,
            special: false,
            module_name_bridge: internal_setter_bridge,
            target_name: setter_target_name,
            property_implementation: property_implementation(edge, BridgeAccessorRole::Setter),
            suspends: false,
            forwarded_member: None,
        };
        sink.push(ir, bridge, meta, places.setter, places.setter_forwarder);
    }
    Ok(())
}

/// The JVM results of the two getters a property override edge joins: the declared types, or their
/// wrappers where a scalar getter result over a reference-returning overridden getter is boxed (see
/// `jvm::override_results`). A setter keeps the declared types.
#[derive(Clone, Copy)]
struct PropertyGetterResults {
    declared: Ty,
    implementation: Ty,
}

impl PropertyGetterResults {
    fn of(
        ir: &IrFile,
        target: &BridgeTargetClass<'_>,
        overridden: &Overridden<'_, krusty::ir::IrPropertyOverride>,
        facts: &OverrideBridgeFacts<'_>,
        superclasses: &SuperclassSources<'_>,
    ) -> Result<Self, SkipReason> {
        let edge = &*overridden.edge;
        let OverrideBridgeFacts {
            callables,
            override_results,
            ..
        } = *facts;
        let boxes = |property, declared| match property {
            krusty::fir::ResolvedPropertyOverrideTarget::Module(property) => Ok(override_results
                .boxed_property_result(ir, property)
                .is_some()),
            krusty::fir::ResolvedPropertyOverrideTarget::External(_) => {
                crate::override_results::external_boxed_getter(callables, property, declared)
            }
        };
        let physical = |ty: Ty, boxed: bool| if boxed { Ty::nullable(ty) } else { ty };
        let implementation_boxed = match edge.implementation_getter {
            Some(forwarder) => override_results.boxes(forwarder),
            None => {
                boxes(
                    edge.implementation.checked().ok_or(SkipReason::Bridges)?,
                    edge.implementation_type,
                )? || superclasses.forwarder_boxes_result(
                    edge.implementation_owner,
                    edge.implementation_forwarder,
                    edge.implementation_type,
                ) || (target.active_cid.is_none()
                    && edge.implementation_owner == target.fq_name
                    && target.property_overrides.iter().any(|other| {
                        other.implementation_owner == target.fq_name
                            && other.implementation == edge.implementation
                            && crate::override_results::scalar_over_reference(
                                edge.implementation_type,
                                other.declared_type,
                            )
                    }))
            }
        };
        Ok(Self {
            declared: match overridden.forwarder_result {
                Some(result) => result,
                None => physical(
                    edge.declared_type,
                    boxes(edge.overridden, edge.declared_type)?,
                ),
            },
            implementation: physical(edge.implementation_type, implementation_boxed),
        })
    }
}

fn property_implementation(
    edge: &krusty::ir::IrPropertyOverride,
    accessor: BridgeAccessorRole,
) -> Option<BridgePropertyImplementation> {
    match edge.implementation.checked() {
        Some(krusty::fir::ResolvedPropertyOverrideTarget::Module(property)) => {
            Some(BridgePropertyImplementation { property, accessor })
        }
        _ => None,
    }
}
