//! Dependency metadata emitted beside target code.
//!
//! A non-JVM source module publishes a KLIB to later source modules while its target backend emits
//! code for the final program. Both products must observe the same checked IR. This boundary is
//! deliberately read-only: it records metadata and the exact public declaration identities before
//! target representation mutates the file, without cloning or re-resolving the program.

#[cfg(test)]
mod constructor_declaration_tests;
#[cfg(test)]
mod member_declaration_tests;

use crate::fx_hash::{HashMap, HashSet};

use super::{Artifact, CheckedIrFile, CompilationTarget};
use crate::diag::DiagSink;
use crate::ir::FunId;
pub use crate::libraries::{KlibClassIdentity, KlibDependencyCallable};

/// Whether `callable` has a standalone body a target can publish for another source module.
///
/// KLIB metadata also describes declarations which intentionally have no callable target: an
/// `@InlineOnly` declaration is a template consumed by common lowering, while an external or
/// abstract declaration has no body in this IR unit. Those declarations retain their declaration
/// identities, but recording either one as an executable callable export would promise a
/// physical definition which no backend can emit.
pub(crate) fn has_standalone_dependency_code(ir: &crate::ir::IrFile, callable: FunId) -> bool {
    ir.functions
        .get(callable as usize)
        .is_some_and(|function| function.body.is_some())
        && !ir.inline_only_fns.contains(&callable)
}

/// Whether an exact checked call edge supplies the singleton receiver type an emitted dependency
/// body recorded. The receiver node may be a local read after inline callable-reference staging;
/// its syntax carries no authority. The per-expression singleton classifier frozen from common IR
/// is the semantic proof, while a present receiver preserves the source call's operand shape.
pub fn authenticated_singleton_receiver(
    receiver: Option<crate::ir::ExprId>,
    selected_classifier: Option<crate::types::TypeName>,
    expected: crate::types::Ty,
) -> bool {
    let crate::types::TyKind::Obj(expected_classifier, arguments) = expected.kind() else {
        return false;
    };
    receiver.is_some() && arguments.is_empty() && selected_classifier == Some(expected_classifier)
}

/// Staged callable-reference singleton receivers whose source access a target may omit.
///
/// Common lowering owns which declaration stages the bound receiver. This boundary additionally
/// proves that every read of its slot is used only as the dispatch receiver of an exact checked
/// dependency call, and that every such call joins to the same inert exported receiver effect.
/// A shared `GetValue` node used in any second position fails the edge-count equality and remains
/// evaluated.
pub fn inert_staged_singleton_bindings(
    ir: &crate::ir::IrFile,
    mut singleton_dispatch: impl FnMut(crate::ir::ExprId) -> Option<crate::types::TypeName>,
    mut receiver_is_inert: impl FnMut(crate::fir::ExternalCallableId, crate::types::TypeName) -> bool,
) -> crate::fx_hash::HashSet<crate::ir::ExprId> {
    use crate::ir::{Callee, IrExpr};

    let mut inert = crate::fx_hash::HashSet::default();
    for &declaration in &ir.inline_callable_reference_receiver_bindings {
        let IrExpr::Variable {
            index,
            init: Some(initializer),
            ..
        } = ir.expr(declaration)
        else {
            continue;
        };
        let IrExpr::SingletonValue { classifier } = ir.expr(*initializer) else {
            continue;
        };
        let Some(namespace) = ir
            .functions
            .iter()
            .filter_map(|function| function.body)
            .find_map(|body| {
                let expressions = crate::ir::value_namespace_expressions(ir, body);
                expressions.contains(&declaration).then_some(expressions)
            })
        else {
            continue;
        };
        let namespace = namespace
            .into_iter()
            .collect::<crate::fx_hash::HashSet<_>>();
        let reads = namespace
            .iter()
            .filter_map(|&expression| {
                let node = ir.expr(expression);
                matches!(node, IrExpr::GetValue(slot) if slot == index).then_some(expression)
            })
            .collect::<crate::fx_hash::HashSet<_>>();
        if reads.is_empty() {
            continue;
        }
        let mut child_uses = HashMap::<crate::ir::ExprId, usize>::default();
        for &parent in &namespace {
            crate::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                if reads.contains(&child) {
                    *child_uses.entry(child).or_default() += 1;
                }
            });
        }
        let mut approved = HashMap::<crate::ir::ExprId, usize>::default();
        for &expression in &namespace {
            let node = ir.expr(expression);
            let IrExpr::Call {
                callee: call_callee,
                dispatch_receiver: Some(receiver),
                ..
            } = node
            else {
                continue;
            };
            let Callee::External { target, .. } = &**call_callee else {
                continue;
            };
            if !reads.contains(receiver) || singleton_dispatch(expression) != Some(*classifier) {
                continue;
            }
            if receiver_is_inert(*target, *classifier) {
                *approved.entry(*receiver).or_default() += 1;
            }
        }
        if reads.iter().all(|read| {
            approved.get(read).copied().unwrap_or(0) == child_uses.get(read).copied().unwrap_or(0)
                && approved.get(read).copied().unwrap_or(0) > 0
        }) {
            inert.insert(declaration);
        }
    }
    inert
}

/// Frozen proof that a dependency body does not read its exact extension-receiver parameter. A
/// target may supply an inert carrier only when the checked call's receiver is a singleton of this
/// exact type. `evaluate_source` remains true unless the provider also proved, from the exact
/// serialized object declaration, that accessing this platform singleton runs no initializer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SingletonExtensionUnreadReceiver {
    semantic_type: crate::types::Ty,
    evaluate_source: bool,
}

impl SingletonExtensionUnreadReceiver {
    /// The frozen semantic type of the retained dependency ABI parameter.
    pub fn semantic_type(self) -> crate::types::Ty {
        self.semantic_type
    }

    /// Whether an ordinary source singleton access must run before its value is substituted.
    pub fn evaluate_source(self) -> bool {
        self.evaluate_source
    }
}

/// Frozen source-evaluation effect for the exact singleton dispatch erased from an emitted
/// dependency member. The classifier authenticates the per-call singleton fact; source evaluation
/// may be omitted only when the provider proved that accessing this exact serialized object runs
/// no initializer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SingletonMemberReceiver {
    classifier: crate::types::TypeName,
    evaluate_source: bool,
}

/// Exact semantic dispatch receiver retained by an emitted ordinary dependency member.
///
/// Backends receive this as a closed handoff fact rather than importing the common type system in
/// their module/registry facades. The lowering boundary may project the semantic type when it
/// constructs the target ABI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DependencyMemberReceiver(crate::types::Ty);

impl DependencyMemberReceiver {
    pub fn semantic_type(self) -> crate::types::Ty {
        self.0
    }
}

impl SingletonMemberReceiver {
    pub fn classifier(self) -> crate::types::TypeName {
        self.classifier
    }

    pub fn evaluate_source(self) -> bool {
        self.evaluate_source
    }
}

/// Declaration identity and semantic accessor role are independent of its implementation shape.
#[derive(Clone, Debug, Eq, PartialEq)]
enum MemberDeclaration {
    Function(KlibDependencyCallable),
    Accessor {
        identity: KlibDependencyCallable,
        setter: bool,
    },
}

impl MemberDeclaration {
    fn identity(&self) -> &KlibDependencyCallable {
        match self {
            Self::Function(identity) | Self::Accessor { identity, .. } => identity,
        }
    }
    fn slot_identity(&self) -> Vec<u8> {
        match self {
            Self::Function(identity) => super::interface_identity::member_identity(identity),
            Self::Accessor { identity, setter } => {
                super::interface_identity::property_member_identity(identity, *setter)
                    .expect("an accessor declaration has its authenticated property signature")
            }
        }
    }
}

/// Exact module-qualified identities of this file's callable realizations.
///
/// The key is a stable common-IR declaration identity, not a spelling. The value joins the source
/// module identity with the declaration identity its generated KLIB publishes and a dependent
/// provider later places on `Callee::External`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DependencyExportSignatures {
    classifiers: HashMap<crate::ir::ClassId, crate::libraries::KlibClassIdentity>,
    /// The members the compiler gives each enum class of this file, which its metadata leaves
    /// implicit (`values`, `valueOf` and `entries`).
    enum_members: HashMap<crate::ir::ClassId, crate::libraries::KlibEnumMemberSignatures>,
    callables: HashMap<FunId, KlibDependencyCallable>,
    /// Declarations with no code of their own (an abstract or interface member) whose omitted
    /// default arguments another module still evaluates: their only physical symbols are the
    /// default-argument entry, which calls the member through its dispatch slot.
    entry_only_callables: HashMap<FunId, KlibDependencyCallable>,
    /// Declaration identities of visible non-static members, including bodyless abstract ones.
    member_declarations: HashMap<FunId, MemberDeclaration>,
    /// The interface subset whose implementations participate in interface dispatch.
    interface_members: HashSet<FunId>,
    /// Generated implementations behind exact property-accessor exports. They are private
    /// trampoline targets; the accessor identity belongs to the exported wrapper, not this body.
    property_accessor_entries: HashMap<FunId, ExportedPropertyAccessor>,
    interface_properties: HashMap<crate::fir::PropertyId, KlibDependencyCallable>,
    /// Every property of this file another module may name, by its getter's published identity,
    /// whether or not the getter has code of its own: what a reference to the property is equal
    /// by in every module.
    property_declarations: HashMap<crate::fir::PropertyId, KlibDependencyCallable>,
    member_receivers: HashMap<FunId, DependencyMemberReceiver>,
    singleton_member_receivers: HashMap<FunId, SingletonMemberReceiver>,
    singleton_extension_unread_receivers: HashMap<FunId, SingletonExtensionUnreadReceiver>,
    /// Every constructor of a class of this file another module may call, by the declaration it
    /// constructs through. A target realizes each as an ordinary exported callable (see
    /// `super::construction_entries`), since constructing an object needs its layout.
    constructors: Vec<(ExportedConstructor, KlibDependencyCallable)>,
    /// Exact initializer declarations, including abstract classes with no allocation entry.
    constructor_declarations: Vec<(ExportedConstructor, KlibDependencyCallable)>,
    /// Concrete default property accessors whose checked operations a target exports as bodies.
    property_accessors: Vec<(ExportedPropertyAccessor, KlibDependencyCallable)>,
    /// The entry a target realized answering each object instance and enum constant of this
    /// file (see `super::instance_links`).
    instance_entries: Vec<(super::instance_links::InstanceEntry, FunId)>,
}

/// One constant of an enum class, as a read of it names it: the enum and the constant's name.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct EnumConstant {
    pub classifier: crate::types::TypeName,
    pub name: Box<str>,
}

/// One constructor [`DependencyExportSignatures`] publishes: the class and which of its
/// constructors, `None` for the primary one and the ordinal in `IrClass::secondary_ctors` for a
/// secondary one.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ExportedConstructor {
    pub class: crate::ir::ClassId,
    pub secondary: Option<usize>,
}

/// The selected property and accessor operation; declaration signatures remain metadata-owned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ExportedPropertyAccessor {
    Getter(crate::fir::PropertyId),
    Setter(crate::fir::PropertyId),
}

impl DependencyExportSignatures {
    /// Exact class declaration exported by this producer, including abstract classes.
    pub fn classifier(
        &self,
        class: crate::ir::ClassId,
    ) -> Option<&crate::libraries::KlibClassIdentity> {
        self.classifiers.get(&class)
    }

    /// The identities of the implicit members of an enum class of this file.
    pub(crate) fn enum_members(
        &self,
        class: crate::ir::ClassId,
    ) -> Option<&crate::libraries::KlibEnumMemberSignatures> {
        self.enum_members.get(&class)
    }

    pub(crate) fn record_enum_members(
        &mut self,
        class: crate::ir::ClassId,
        members: crate::libraries::KlibEnumMemberSignatures,
    ) {
        let previous = self.enum_members.insert(class, members);
        assert!(
            previous.is_none(),
            "one enum class exports one set of implicit members"
        );
    }

    pub(crate) fn record_classifier(
        &mut self,
        class: crate::ir::ClassId,
        identity: crate::libraries::KlibClassIdentity,
    ) {
        let previous = self.classifiers.insert(class, identity);
        assert!(
            previous.is_none(),
            "one class exports one declaration identity"
        );
    }

    pub(crate) fn property_accessors(
        &self,
    ) -> &[(ExportedPropertyAccessor, KlibDependencyCallable)] {
        &self.property_accessors
    }

    pub(crate) fn record_property_accessor(
        &mut self,
        accessor: ExportedPropertyAccessor,
        identity: KlibDependencyCallable,
    ) {
        assert!(
            !self
                .property_accessors
                .iter()
                .any(|(prior, _)| *prior == accessor),
            "one property accessor exports one declaration identity"
        );
        self.property_accessors.push((accessor, identity));
    }
    /// The public dependency identity exported for `callable`, when the declaration is visible to
    /// another module and has a callable realization.
    pub fn callable(&self, callable: FunId) -> Option<&KlibDependencyCallable> {
        self.callables.get(&callable)
    }

    /// Whether `callable` is declared by a class rather than by its file: a member, which an
    /// instance carries its receiver to. Calling one never initializes the file the class is
    /// written in.
    pub fn is_class_member(&self, callable: FunId) -> bool {
        self.member_declarations.contains_key(&callable)
            || self.member_receivers.contains_key(&callable)
    }

    /// Whether `callable` is the private implementation behind an exact property-accessor export.
    pub fn is_property_accessor_entry(&self, callable: FunId) -> bool {
        self.property_accessor_entries.contains_key(&callable)
    }

    /// Iterate every callable identity this file publishes so a target can install its complete
    /// signature-to-code registry before lowering dependent call sites.
    pub fn callables(&self) -> impl ExactSizeIterator<Item = (FunId, &KlibDependencyCallable)> {
        self.callables
            .iter()
            .map(|(&callable, signature)| (callable, signature))
    }

    /// Record a bodyless declaration whose default-argument entry another module calls.
    pub fn record_entry_only_callable(
        &mut self,
        callable: FunId,
        identity: KlibDependencyCallable,
    ) {
        let previous = self.entry_only_callables.insert(callable, identity);
        assert!(
            previous.is_none(),
            "one common-IR callable cannot export two KLIB declaration identities"
        );
    }

    /// Whether `callable` is a bodyless declaration whose default-argument entry is published.
    pub fn is_entry_only(&self, callable: FunId) -> bool {
        self.entry_only_callables.contains_key(&callable)
    }

    /// Every bodyless declaration whose default-argument entry this file publishes. A target
    /// defines the entry and nothing else for each: there is no body to call.
    pub fn entry_only_callables(
        &self,
    ) -> impl ExactSizeIterator<Item = (FunId, &KlibDependencyCallable)> {
        self.entry_only_callables
            .iter()
            .map(|(&callable, signature)| (callable, signature))
    }

    /// The published identity of a function an interface of this file declares, with or without
    /// a body: what another module's class implementing it names it by.
    pub fn interface_member(&self, function: FunId) -> Option<&KlibDependencyCallable> {
        self.interface_members
            .contains(&function)
            .then(|| self.member_declaration(function))
            .flatten()
    }

    /// A member declaration identity, independently of executable target code.
    pub fn member_declaration(&self, function: FunId) -> Option<&KlibDependencyCallable> {
        self.member_declarations
            .get(&function)
            .map(MemberDeclaration::identity)
    }

    /// Canonical callable or property-accessor identity of a physical member slot. A support
    /// function implementing an accessor retains its semantic property role here.
    pub fn member_slot_identity(&self, function: FunId) -> Option<Vec<u8>> {
        self.member_declarations
            .get(&function)
            .map(MemberDeclaration::slot_identity)
    }

    /// The published getter identity of a property an interface of this file declares, with or
    /// without accessor bodies: what another module's class implementing the property names its
    /// getter and setter by.
    pub fn interface_property(
        &self,
        property: crate::fir::PropertyId,
    ) -> Option<&KlibDependencyCallable> {
        self.interface_properties.get(&property)
    }

    /// The published identity of `property`, which another module names it by: its getter's.
    pub fn property_declaration(
        &self,
        property: crate::fir::PropertyId,
    ) -> Option<&KlibDependencyCallable> {
        self.property_declarations.get(&property)
    }

    /// Every property identity this file publishes.
    pub fn property_declarations(
        &self,
    ) -> impl Iterator<Item = (crate::fir::PropertyId, &KlibDependencyCallable)> {
        self.property_declarations
            .iter()
            .map(|(&property, identity)| (property, identity))
    }

    /// Exact unread extension receiver and its separately authenticated source-evaluation effect.
    pub fn singleton_extension_unread_receiver(
        &self,
        callable: FunId,
    ) -> Option<SingletonExtensionUnreadReceiver> {
        self.singleton_extension_unread_receivers
            .get(&callable)
            .copied()
    }

    /// Exact erased singleton-member receiver and its source-evaluation effect.
    pub fn singleton_member_receiver(&self, callable: FunId) -> Option<SingletonMemberReceiver> {
        self.singleton_member_receivers.get(&callable).copied()
    }

    /// Exact semantic dispatch receiver retained by an emitted ordinary member body.
    pub fn member_receiver(&self, callable: FunId) -> Option<DependencyMemberReceiver> {
        self.member_receivers.get(&callable).copied()
    }

    /// Record a constructor another module may call, at the metadata owner that computed its
    /// exact identity.
    pub(crate) fn record_constructor(
        &mut self,
        constructor: ExportedConstructor,
        identity: KlibDependencyCallable,
    ) {
        self.record_constructor_declaration(constructor, identity.clone())
            .expect("an allocation agrees with its authenticated initializer declaration");
        self.constructors.push((constructor, identity));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn record_constructor_for_test(
        &mut self,
        class: crate::ir::ClassId,
        secondary: Option<usize>,
        identity: KlibDependencyCallable,
    ) {
        self.record_constructor(ExportedConstructor { class, secondary }, identity);
    }

    /// Record a physically defined initializer without promising an allocation entry.
    pub(crate) fn record_constructor_declaration(
        &mut self,
        constructor: ExportedConstructor,
        identity: KlibDependencyCallable,
    ) -> Result<(), &'static str> {
        if let Some((_, previous)) = self
            .constructor_declarations
            .iter()
            .find(|(known, _)| *known == constructor)
        {
            if previous != &identity {
                return Err(
                    "one initializer ordinal has conflicting constructor declaration identities",
                );
            }
            return Ok(());
        }
        if self
            .constructor_declarations
            .iter()
            .any(|(known, previous)| previous == &identity && *known != constructor)
        {
            return Err("one constructor declaration identifies conflicting initializer ordinals");
        }
        self.constructor_declarations.push((constructor, identity));
        Ok(())
    }

    /// Every exact constructor initializer declaration, independently of allocation support.
    pub fn constructor_declarations(&self) -> &[(ExportedConstructor, KlibDependencyCallable)] {
        &self.constructor_declarations
    }

    /// Every constructor this file publishes, in record order.
    pub fn constructors(&self) -> &[(ExportedConstructor, KlibDependencyCallable)] {
        &self.constructors
    }

    /// Record the target-realized entry answering an object's instance or an enum constant.
    pub(crate) fn record_instance_entry(
        &mut self,
        instance: super::instance_links::InstanceEntry,
        entry: FunId,
    ) {
        self.instance_entries.push((instance, entry));
    }

    /// Forget the entry realized for `instance`, which no file of the program reads.
    pub(crate) fn withdraw_instance_entry(
        &mut self,
        instance: &super::instance_links::InstanceEntry,
    ) {
        self.instance_entries.retain(|(entry, _)| entry != instance);
    }

    /// Every instance entry a target realized for this file.
    pub fn instance_entries(&self) -> &[(super::instance_links::InstanceEntry, FunId)] {
        &self.instance_entries
    }

    /// Record one declaration at the metadata owner that computed its exact identity.
    pub fn record_callable(&mut self, callable: FunId, identity: KlibDependencyCallable) {
        let previous = self.callables.insert(callable, identity);
        assert!(
            previous.is_none(),
            "one common-IR callable cannot export two KLIB declaration identities"
        );
    }

    pub(crate) fn record_member_declaration(
        &mut self,
        function: FunId,
        identity: KlibDependencyCallable,
    ) {
        self.record_member(function, MemberDeclaration::Function(identity));
    }

    pub(crate) fn record_accessor_member_declaration(
        &mut self,
        function: FunId,
        identity: KlibDependencyCallable,
        setter: bool,
    ) {
        assert!(
            matches!(
                identity.declaration,
                crate::libraries::KlibDeclarationSignature::Accessor(_)
            ),
            "an accessor member requires its exact property signature"
        );
        self.record_member(function, MemberDeclaration::Accessor { identity, setter });
    }

    fn record_member(&mut self, function: FunId, declaration: MemberDeclaration) {
        let previous = self.member_declarations.insert(function, declaration);
        assert!(
            previous.is_none(),
            "one member publishes one KLIB declaration identity"
        );
    }

    pub(crate) fn record_property_accessor_entry(
        &mut self,
        callable: FunId,
        accessor: ExportedPropertyAccessor,
    ) {
        let previous = self.property_accessor_entries.insert(callable, accessor);
        assert!(
            previous.is_none(),
            "one callable realizes one property accessor entry"
        );
    }

    pub(crate) fn record_interface_member(
        &mut self,
        function: FunId,
        identity: KlibDependencyCallable,
    ) {
        self.record_member_declaration(function, identity);
        assert!(
            self.interface_members.insert(function),
            "one interface member is recorded once"
        );
    }

    pub(crate) fn record_interface_property(
        &mut self,
        property: crate::fir::PropertyId,
        getter: KlibDependencyCallable,
    ) {
        let previous = self.interface_properties.insert(property, getter);
        assert!(
            previous.is_none(),
            "one interface property cannot publish two KLIB declaration identities"
        );
    }

    pub(crate) fn record_property_declaration(
        &mut self,
        property: crate::fir::PropertyId,
        getter: KlibDependencyCallable,
    ) {
        let previous = self.property_declarations.insert(property, getter);
        assert!(
            previous.is_none(),
            "one property cannot publish two KLIB declaration identities"
        );
    }

    pub(crate) fn record_member_receiver(&mut self, callable: FunId, receiver: crate::types::Ty) {
        let previous = self
            .member_receivers
            .insert(callable, DependencyMemberReceiver(receiver));
        assert!(
            previous.is_none(),
            "one common-IR callable cannot publish two member receiver types"
        );
    }

    pub fn record_singleton_extension_unread_receiver(
        &mut self,
        callable: FunId,
        receiver: crate::types::Ty,
        evaluate_source: bool,
    ) {
        let previous = self.singleton_extension_unread_receivers.insert(
            callable,
            SingletonExtensionUnreadReceiver {
                semantic_type: receiver,
                evaluate_source,
            },
        );
        assert!(
            previous.is_none(),
            "one common-IR callable cannot publish two singleton-extension receiver effects"
        );
    }

    pub fn record_singleton_member_receiver(
        &mut self,
        callable: FunId,
        classifier: crate::types::TypeName,
        evaluate_source: bool,
    ) {
        let previous = self.singleton_member_receivers.insert(
            callable,
            SingletonMemberReceiver {
                classifier,
                evaluate_source,
            },
        );
        assert!(
            previous.is_none(),
            "one common-IR callable cannot publish two singleton-member receiver effects"
        );
    }
}

/// A read-only producer of one source module's dependency metadata.
///
/// A fresh [`Self::State`] belongs to exactly one source module. The target backend state has a
/// longer lifetime and may consume several such modules before it is finalized.
pub trait DependencyMetadata {
    type State: Default;

    /// The source semantics this metadata describes. It must match both the analysis and target
    /// backend that consume it.
    fn compilation_target(&self) -> CompilationTarget;

    /// Whether dependency artifacts include serialized Kotlin IR.
    fn writes_klib_ir(&self) -> bool {
        false
    }

    /// Observe one checked file before target lowering and return the exact identities its target
    /// code must export. No provider or resolver is reachable through this boundary. A sink that
    /// serializes IR realizes the file's compiler plugins first, as kotlinc runs them before
    /// serialization, so the file reaches its target already realized.
    fn record_ir_file(
        &self,
        file: &mut CheckedIrFile<'_>,
        state: &mut Self::State,
        diags: &mut DiagSink,
    ) -> DependencyExportSignatures;

    /// Validate the complete source module before its metadata is finalized.
    fn check_module(&self, _state: &Self::State, _diags: &mut DiagSink) {}

    /// Emit this source module's distinct dependency artifact set.
    fn finalize(&self, state: Self::State, module_name: &str) -> Vec<Artifact>;
}

#[cfg(test)]
mod tests {
    use super::{
        authenticated_singleton_receiver, has_standalone_dependency_code,
        inert_staged_singleton_bindings,
    };
    use crate::ir::{Callee, IrExpr, IrFile, IrFunction};
    use crate::types::{type_name, Ty};

    fn function(name: &str, body: Option<u32>) -> IrFunction {
        IrFunction {
            name: name.to_owned(),
            params: Vec::new(),
            ret: Ty::Unit,
            body,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        }
    }

    #[test]
    fn only_a_function_with_standalone_code_can_be_a_dependency_export() {
        let mut ir = IrFile::default();
        let body = ir.add_expr(IrExpr::UnitInstance);
        let bodyless = ir.add_fun(function("bodyless", None));
        let emitted = ir.add_fun(function("emitted", Some(body)));
        let inline_template = ir.add_fun(function("inline_template", Some(body)));
        ir.inline_only_fns.insert(inline_template);

        assert!(!has_standalone_dependency_code(&ir, bodyless));
        assert!(has_standalone_dependency_code(&ir, emitted));
        assert!(!has_standalone_dependency_code(&ir, inline_template));
        assert!(!has_standalone_dependency_code(&ir, 99));
    }

    #[test]
    fn an_authenticated_singleton_receiver_uses_the_edge_fact_not_receiver_syntax() {
        let classifier = type_name("demo/Companion");
        let forwarded_local = Some(7);

        assert!(authenticated_singleton_receiver(
            forwarded_local,
            Some(classifier),
            Ty::obj_name(classifier),
        ));
        assert!(!authenticated_singleton_receiver(
            forwarded_local,
            None,
            Ty::obj_name(classifier),
        ));
        assert!(!authenticated_singleton_receiver(
            forwarded_local,
            Some(classifier),
            Ty::obj("demo/Other"),
        ));
        assert!(!authenticated_singleton_receiver(
            None,
            Some(classifier),
            Ty::obj_name(classifier),
        ));
    }

    #[test]
    fn an_inert_staged_singleton_requires_every_local_read_to_be_an_authenticated_receiver() {
        let classifier = type_name("demo/Companion");
        let target = crate::fir::ExternalCallableId::from_raw(7);
        let mut ir = IrFile::default();
        let singleton = ir.add_expr(IrExpr::SingletonValue { classifier });
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::obj_name(classifier),
            init: Some(singleton),
            named: false,
        });
        ir.inline_callable_reference_receiver_bindings
            .insert(declaration);
        let read = ir.add_expr(IrExpr::GetValue(0));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target,
                default_provider: None,
                params: Vec::new(),
                ret: Ty::Unit,
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver: Some(read),
            args: Vec::new(),
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, call],
            value: None,
        });
        let function = ir.add_fun(function("owner", Some(body)));
        assert_eq!(
            inert_staged_singleton_bindings(
                &ir,
                |expression| (expression == call).then_some(classifier),
                |candidate, selected| candidate == target && selected == classifier,
            ),
            crate::fx_hash::HashSet::from_iter([declaration])
        );
        assert!(inert_staged_singleton_bindings(
            &ir,
            |expression| (expression == call).then_some(classifier),
            |_, _| false,
        )
        .is_empty());

        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, read, call],
            value: None,
        });
        ir.functions[function as usize].body = Some(body);
        assert!(inert_staged_singleton_bindings(
            &ir,
            |expression| (expression == call).then_some(classifier),
            |candidate, selected| candidate == target && selected == classifier,
        )
        .is_empty());
    }
}
