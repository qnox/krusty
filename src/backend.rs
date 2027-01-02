//! Backend contracts.
//!
//! A backend consumes checked frontend output and emits target artifacts.

pub mod address_carriers;
pub mod annotation_members;
pub mod associated_objects;
pub mod class_names;
pub mod class_statics;
pub mod class_tables;
pub mod file_initialization;
pub use class_tables::is_declared_in_executable_code;
pub mod construction_entries;
mod constructor_initializers;
mod constructor_selection;
pub mod coroutines;
pub mod counted_loops;
pub mod default_arguments;
mod dependency_accessor;
mod dependency_call_shape;
mod dependency_facts;
mod dependency_inline_bodies;
mod dependency_metadata;
pub mod fragment_actualization;
pub mod index_bounds;
pub mod kotlinc_crashes;
pub mod number_reads;
pub(crate) use constructor_initializers::initializer_declarations;
pub use constructor_initializers::ConstructorInitializerDeclaration;
mod dependency_signature;
pub mod dispatch_entries;
mod entry;
pub mod enums;
pub(crate) mod function_value_conversions;
pub mod instance_links;
pub mod interface_identity;
pub mod ktype_objects;
pub mod local_properties;
mod module_facts;
pub mod module_links;
pub mod property_entries;
pub mod property_reference_values;
pub mod range_constructions;
pub mod receiver_property_accessors;
pub mod reference_names;
pub(crate) mod source_atomic_fields;
mod source_class_members;
pub mod target_calls;
pub mod throwable_storage;
pub use source_class_members::SourceMemberAnnotations;
pub mod value_classes;

pub use crate::fir::{BuiltinImplementation, BuiltinOverrideDeclaration};
pub use crate::libraries::FloatingPointText;
pub use constructor_selection::selected_constructor;
pub use dependency_call_shape::{DeclaredOperandRoles, DependencyCallShape, DependencyExportCall};
#[cfg(any(test, feature = "test-support"))]
pub use dependency_facts::referenced_dependencies;
pub use dependency_facts::{
    BackendCallableFact, BackendCompilerIntrinsic, BackendPropertyFact, BackendSemanticCallRole,
    CheckedBackendCallables, DependencyCallableSignature, DependencyClassifier,
    DependencyFactError, DependencyGetterSignature, InheritedDefaultHolder,
};
pub(crate) use dependency_inline_bodies::{
    CheckedDependencyInlineBodies, CheckedDependencyInlineBody, PrepareDependencyInlineBodies,
};
pub(crate) use dependency_metadata::has_standalone_dependency_code;
pub use dependency_metadata::{authenticated_singleton_receiver, inert_staged_singleton_bindings};
pub use dependency_metadata::{
    DependencyExportSignatures, DependencyMemberReceiver, DependencyMetadata, EnumConstant,
    SingletonExtensionUnreadReceiver, SingletonMemberReceiver,
};
pub(crate) use dependency_metadata::{ExportedConstructor, ExportedPropertyAccessor};
pub use dependency_metadata::{KlibClassIdentity, KlibDependencyCallable};
pub use dependency_signature::{
    authenticate_dependency_coroutine_call, instantiate_dependency_signature,
    published_dependency_member_frame, DependencyFunctionSignature, PublishedDependencyMemberFrame,
};

/// The parameter form [`Entry::selected`] reports beside the selected function.
pub use crate::ir::MainEntryParameters;
pub use entry::ProgramEntry;
pub use entry::{Entry, BOX_RESULT_FRAME};

pub use crate::classifier_facts::{
    AnnotationConstructorFact, BackendClassifierFact, BackendClassifierSource, BackendFactError,
    CStructValueLayout, EnumEntriesAccessor, UndeterminedType,
};
pub use module_facts::{BackendModuleFacts, CheckedBackendClassifiers, DependencyImplementor};
pub use source_class_members::{
    SourceClassMembers, SourceFunctionSignature, SourceMemberFunction, SourceMemberProperty,
    SourcePropertyReceivers,
};

use crate::compilation_target::CompilationTarget;
use crate::diag::DiagSink;
use crate::ir::IrFile;

/// Whether a checked IR unit is a source file or compiler-owned dependency support code.
///
/// Support code is closed over its internal calls and publishes only the exact dependency exports
/// recorded beside it. Backends must not expose its declaration spellings through their ordinary
/// source ABI or let those internal spellings enter a process-wide symbol namespace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckedIrUnitKind {
    Source,
    DependencySupport,
}

/// One streamed common-IR unit plus the compact module facts a backend may use for physical
/// realization. No syntax from another source unit is reachable through this view.
pub struct CheckedIrFile<'a> {
    pub ir: IrFile,
    pub kind: CheckedIrUnitKind,
    pub source: crate::fir::SourceFileId,
    /// Frozen classifier facts. Callables and properties are already selected in checked IR;
    /// exposing the frontend symbol table here would permit lookup and provisional local
    /// signatures to leak across the backend boundary.
    pub classifiers: CheckedBackendClassifiers<'a>,
    /// Frozen facts for exactly the dependency callables and properties this file's IR selected,
    /// copied from their provider at this boundary so emission need not ask the provider about one
    /// again.
    pub callables: CheckedBackendCallables,
    /// The source enables Kotlin's intra-module inlining phase before KLIB serialization.
    pub(crate) klib_first_stage_inlining: bool,
    pub(crate) klib_dependency_inline_bodies: Option<&'a PrepareDependencyInlineBodies<'a>>,
    /// Exact KLIB declaration identities exported by this source module, keyed by the common-IR
    /// callable that realizes each declaration. A dependency-metadata sink records these before a
    /// target mutates the IR, so target code and a later module's `Callee::External` join through
    /// one stable identity rather than a source or physical spelling.
    pub dependency_exports: DependencyExportSignatures,
    /// The native compiler plugins the frontend ran for this compilation. A backend runs exactly
    /// these, so a declaration the frontend published is realized and no unrequested one appears.
    pub native_plugins: &'a crate::plugins::registry::NativePlugins,
    pub module_name: &'a str,
    /// The module whose declarations this unit's module records name: a source file's own module,
    /// or the program module a dependency-support unit is lowered into, which a library body's
    /// reference to a class that module redeclares reaches.
    pub program_module_name: &'a str,
    pub stems: &'a [String],
    /// Where each checked node came from. A backend that declines a construct reports it at the
    /// source span of the node it declined, which common IR identifies by origin.
    pub origins: &'a crate::fir::OriginStore,
    /// The compiler plugins have realized what they declared at the handoff and rewritten this
    /// file's bodies. A file is realized once, by whichever consumer needs the realized IR first.
    pub(crate) plugins_realized: bool,
    /// Set once safe-call equalities have taken their guarded form.
    pub(crate) safe_call_equalities_folded: bool,
}

impl<'a> CheckedIrFile<'a> {
    /// Realize the compiler plugins' declarations in this file, once, for a target that
    /// serializes or lowers IR as the plugins left it. A KLIB target names no JVM type descriptor
    /// for them.
    pub(crate) fn realize_plugins(&mut self) {
        if std::mem::replace(&mut self.plugins_realized, true) {
            return;
        }
        crate::plugins::complete_enabled_for_klib(
            &mut self.ir,
            self.native_plugins,
            self.module_name,
            &self.classifiers,
        );
    }

    /// Fold each equality with a safe-call operand into the call's null guard, so a null receiver
    /// short-circuits the other operand. This runs after compiler plugins, which see the comparison
    /// as written, and before anything normalizes the order operands are evaluated in. Both the
    /// common preparation and the emission handoff ask for it; the first one does it.
    pub(crate) fn fold_safe_call_equalities(&mut self) {
        if !std::mem::replace(&mut self.safe_call_equalities_folded, true) {
            self.ir.fold_safe_call_equalities();
        }
    }

    /// The source file (by index into the module's sources) and span a checked node came from.
    pub fn origin_span(&self, origin: crate::fir::OriginId) -> Option<(u32, crate::diag::Span)> {
        self.origins
            .source_span(origin)
            .map(|(source, span)| (source.raw(), span))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn dependency_support_for_test(
        ir: IrFile,
        kind: CheckedIrUnitKind,
        classifiers: CheckedBackendClassifiers<'a>,
        instance_entries: Vec<(instance_links::InstanceEntry, crate::ir::FunId)>,
        meta: TestSupportUnit<'a>,
    ) -> Self {
        let mut dependency_exports = DependencyExportSignatures::default();
        for (instance, entry) in instance_entries {
            dependency_exports.record_instance_entry(instance, entry);
        }
        Self {
            ir,
            kind,
            source: crate::fir::SourceFileId::from_raw(0),
            classifiers,
            callables: CheckedBackendCallables::default(),
            klib_first_stage_inlining: false,
            klib_dependency_inline_bodies: None,
            dependency_exports,
            native_plugins: meta.native_plugins,
            module_name: meta.module_name,
            program_module_name: meta.module_name,
            stems: meta.stems,
            origins: meta.origins,
            plugins_realized: false,
            safe_call_equalities_folded: false,
        }
    }
}

/// Test-only borrowed unit metadata for constructing a [`CheckedIrFile`] directly.
#[cfg(any(test, feature = "test-support"))]
pub struct TestSupportUnit<'a> {
    pub native_plugins: &'a crate::plugins::registry::NativePlugins,
    pub module_name: &'a str,
    pub stems: &'a [String],
    pub origins: &'a crate::fir::OriginStore,
}

/// One emitted artifact: a target-relative path and its bytes (e.g. `Foo.class`, a `.wasm` module).
pub type Artifact = (String, Vec<u8>);

/// Target-owned policy for common IR lowerings which run before emission closure.
#[derive(Clone, Copy)]
pub struct CommonIrPreparation {
    pub counted_loops: counted_loops::CountedLoopPolicy,
    pub enums: enums::Contract,
    /// Realize each source `KProperty` reference as a function value
    /// ([`property_reference_values::realize`]) instead of leaving it to the target's own
    /// reference objects.
    pub property_reference_values: bool,
    /// Start a `suspend fun main` from a plain function of its own
    /// ([`coroutines::launch_suspend_entry`]), for a target whose entry code calls a function.
    pub launches_suspend_entry: bool,
    /// Realize the read of a number out of an erased generic result as a `Number` conversion
    /// call ([`number_reads::realize`]) instead of leaving it to the target's own box reads.
    pub number_reads: number_reads::NumberReads,
    /// The target's own rewrite of the calls it realizes itself, run once the common lowerings
    /// above have bound each call's type arguments: Native reads `kotlinx.cinterop.typeOf<T>()`
    /// as the companion of `T`. It runs ahead of the emission closure because the dependency
    /// units are cut and lowered from the bodies it leaves behind.
    pub target_calls: Option<target_calls::TargetCalls>,
}

/// An unsupported checked shape or a failed invariant during common-IR preparation.
/// Capability declines and compiler inconsistencies retain distinct diagnostic channels.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommonIrPreparationError {
    Suspend(coroutines::ContinuationDecline),
    /// A compiler-owned preparation invariant failed after source-shape validation.
    Invariant(String),
    /// The target cannot lower a construct of the program, named for its capability decline.
    Decline(String),
}

/// A target's lowering of checked files. One backend lowers the files of a module from several
/// threads, each against a state of its own, so both are shareable.
pub trait Backend: Sync {
    /// Cross-file state accumulated while lowering.
    type State: Default + Send + Sync;

    /// The platform this backend emits for. The analysis it consumes must have been checked under
    /// the same platform's rules.
    fn compilation_target(&self) -> CompilationTarget;

    /// Whether this backend writes serialized Kotlin IR.
    fn writes_klib_ir(&self) -> bool {
        false
    }

    /// Whether this backend emits compiler-owned executable bodies selected from dependencies.
    /// Metadata writers leave this disabled: their output describes the source module only.
    fn emits_dependency_support(&self) -> bool {
        false
    }

    /// Target-specific pieces of the common lowering sequence, applied before emission closure.
    fn common_ir_preparation(&self) -> Option<CommonIrPreparation> {
        None
    }

    /// The diagnostic declining a `construct` this backend cannot lower yet. Each backend names
    /// itself, so a harness can tell a capability decline from a frontend error.
    fn capability_decline(&self, construct: &str) -> String {
        format!("krusty: the IR backend does not support {construct} yet")
    }

    /// Report a capability decline or invariant failure from common-IR preparation.
    fn report_common_ir_preparation_error(
        &self,
        decline: &CommonIrPreparationError,
        diags: &mut DiagSink,
    ) {
        match decline {
            CommonIrPreparationError::Suspend(declined) => {
                let mut message = self.capability_decline(declined.construct());
                if let Some(function) = declined.function() {
                    message.push_str(&format!(", in the function `{function}`"));
                }
                diags.error(crate::diag::Span::new(0, 0), message)
            }
            CommonIrPreparationError::Decline(construct) => diags.error(
                crate::diag::Span::new(0, 0),
                self.capability_decline(construct),
            ),
            CommonIrPreparationError::Invariant(error) => diags.internal_error(
                crate::diag::Span::new(0, 0),
                format!("internal error: {error}"),
            ),
        }
    }

    /// Whether this backend numbers the dispatch slots of the module's classes itself, so a file
    /// needs the module's class shapes ([`BackendModuleFacts::with_classes`]) to dispatch through
    /// a class another file declares.
    fn numbers_slots(&self) -> bool {
        false
    }

    /// Whether this target stores a top-level property's constant initializer before any code of
    /// its file runs, as Kotlin/Native does, so that a file initializer reading a later property
    /// of its file sees that constant. A target that does not runs every initializer of a file in
    /// declaration order, constants included, and an earlier read sees the property's default.
    fn presets_constant_top_level_initializers(&self) -> bool {
        false
    }

    /// Whether this target lays out a dependency class an earlier support unit realized from that
    /// unit's record, so a later unit may add the final members it needs of the class
    /// ([`crate::ir::ClassOwnership::EarlierUnit`]) instead of realizing the class again. A target
    /// that does not keeps the error that one class is never realized twice.
    fn adds_members_to_realized_classes(&self) -> bool {
        false
    }

    /// Whether this target's boxed unsigned array (`UIntArray` as a `Collection<UInt>`) dispatches
    /// to the library class's own overrides, as an ordinary value class's box does, rather than to
    /// a representation the target provides itself. Emission then walks those overrides with every
    /// construction or member of the class.
    fn boxes_array_value_classes_by_overrides(&self) -> bool {
        false
    }

    /// Whether a dependency-support body may call an exact provider declaration which has no
    /// serialized KLIB body. Such a call is admitted only when the target's ordinary dependency
    /// registry can realize the frozen provider handle directly.
    fn realizes_bodyless_dependency_support(&self) -> bool {
        false
    }

    /// Whether a dependency-support body may call a bodyless `@WasmImport` declaration, which the
    /// target imports from its host under the provider-authenticated names.
    fn imports_wasm_functions(&self) -> bool {
        false
    }

    /// Whether this target can import JavaScript declarations used by an emitted KLIB body.
    fn imports_js_externals(&self) -> bool {
        false
    }

    /// A positive target implementation of a provider-authenticated declaration. This does not
    /// authorize common folding or replace a retained dependency export.
    fn realizes_dependency_intrinsic(&self, _operation: BackendCompilerIntrinsic) -> bool {
        false
    }

    /// A positive target implementation of a dependency function the target recognizes by its
    /// exact declared signature, without a compiler-intrinsic tag. Like an intrinsic, it never
    /// authorizes common folding or replaces a retained dependency export.
    fn realizes_dependency_callable(&self, _signature: DependencyCallableSignature<'_>) -> bool {
        false
    }

    /// A positive target implementation of a complete authenticated getter declaration. This
    /// never authorizes an ordinary class body or displaces a retained dependency export.
    fn realizes_dependency_getter(&self, _signature: DependencyGetterSignature<'_>) -> bool {
        false
    }

    /// Whether the target, not the library's serialized class body, owns the representation of a
    /// dependency classifier. A member of such a classifier is realized by the target at its
    /// dispatch receiver, as a source call of it is; its KLIB body reads a class layout the target
    /// object does not have and is never lowered.
    fn represents_dependency_classifier(&self, _classifier: DependencyClassifier) -> bool {
        false
    }

    /// Whether the target leaves this member of a classifier it represents to the library: the
    /// target answers a member of such a classifier at its receiver only where it names the exact
    /// declaration, so every other member runs its serialized body as a function of its receiver.
    fn leaves_represented_member_to_library(
        &self,
        _declaration: DependencyCallableSignature<'_>,
    ) -> bool {
        false
    }

    /// [`represents_dependency_classifier`](Self::represents_dependency_classifier) as a value
    /// common lowering keeps for the file, which is how it decides what the target lays out.
    fn dependency_classifier_representation(
        &self,
    ) -> std::sync::Arc<dyn Fn(DependencyClassifier) -> bool + Send + Sync> {
        std::sync::Arc::new(|_| false)
    }

    /// The dependency classes this target lays out itself (each one it
    /// [represents](Self::represents_dependency_classifier)) whose values it dispatches a call of a
    /// supertype's member on, as it does a builtin class's: `CharSequence.length` on a
    /// `StringBuilder`. Each selected member carries what these classes run for it, frozen from the
    /// member hierarchy ([`crate::backend::BuiltinImplementation`]).
    fn dispatched_dependency_classes(&self) -> Vec<DependencyClassifier> {
        Vec::new()
    }

    /// Whether this target's `StringBuilder` reads an appended `CharSequence` through its members:
    /// its `length` and each indexed `Char` (Kotlin/Wasm WASI), or its `length` ahead of a
    /// `toString` rendering (Kotlin/Wasm JS's ranged append). The handoff then freezes those
    /// `CharSequence` members for the target to call
    /// ([`CheckedBackendCallables::char_sequence_protocol`]).
    fn appends_char_sequences_by_index(&self) -> bool {
        false
    }

    /// Whether this target takes floating-point formatting from its selected standard library.
    fn supports_library_floating_point_text(&self) -> bool {
        false
    }

    /// Reserve library-based floating-point conversions when the provider supplies them.
    fn enable_library_floating_point_text(&self, _state: &mut Self::State) {}

    /// Whether target lowering requested a library floating-point conversion.
    fn needs_library_floating_point_text(&self, _state: &Self::State) -> bool {
        false
    }

    /// Bind reserved conversions after emission published the selected library bodies.
    fn bind_library_floating_point_text(
        &self,
        _state: &mut Self::State,
        _text: &FloatingPointText,
        _diags: &mut crate::diag::DiagSink,
    ) {
    }

    /// Whether the handoff declares a local of an expanded inline body at the one exact type it
    /// holds and calls a class's own member on a receiver of exactly that class, in place of the
    /// supertype's member. A target that boxes a value for a supertype gains from it; one that
    /// must emit kotlinc's own code (the JVM) keeps the calls as checked.
    fn calls_members_of_exact_receivers(&self) -> bool {
        false
    }

    /// How common lowering realizes calls to same-module inline functions for this backend. A
    /// backend that compiles each inline function's body and inlines it at the call keeps the calls
    /// it can inline that way; every other backend has them expanded in IR.
    fn same_module_inlining(&self) -> crate::ir::SameModuleInlining {
        crate::ir::SameModuleInlining::ExpandInIr
    }

    /// Whether common lowering expands a call to a dependency's inline function from the body its
    /// KLIB serializes. A backend that writes a library keeps the call, as kotlinc serializes it,
    /// and the program that links the library expands it there.
    fn expands_dependency_inline_calls(&self) -> bool {
        true
    }

    /// Told, before any file or dependency support is lowered, every source file of the program.
    /// A backend whose lowering of a dependency body depends on what the program declares (a class
    /// an operand typed by a library interface may hold) reads it here.
    fn observe_program_sources(&self, _state: &mut Self::State, _sources: &[&CheckedIrFile<'_>]) {}

    /// Consume one checked common-IR file produced by the streaming FIR path. No parsed source or
    /// AST-keyed semantic table crosses this boundary; target realization consumes only checked IR
    /// and compact stable module facts.
    fn lower_ir_file(
        &self,
        file: CheckedIrFile<'_>,
        state: &mut Self::State,
        diags: &mut DiagSink,
    ) -> Vec<Artifact>;

    /// Plan a dependency support unit's classes (layouts, slots, interface numbers) before the
    /// support units its bodies select are lowered, so those units read the plan instead of
    /// waiting for this unit's object. The plan is made once: [`Backend::lower_ir_file`] of the
    /// same unit consumes it. A backend whose units do not read each other's layouts plans nothing.
    fn plan_dependency_unit(
        &self,
        _file: &mut CheckedIrFile<'_>,
        _state: &mut Self::State,
        _diags: &mut DiagSink,
    ) {
    }

    /// The state one source file lowers against on its own, for a backend whose files are
    /// independent: lowering a file reads what the module fixed before its first file and never
    /// what lowering another file recorded. `None` when every file lowers into one shared program.
    fn file_state(&self, _module: &Self::State) -> Option<Self::State> {
        None
    }

    /// Fold what one file recorded in its [`Backend::file_state`] into the module's state. Files
    /// are joined in source order, whatever order they were lowered in.
    fn join_file_state(&self, _module: &mut Self::State, _file: Self::State) {}

    /// Acknowledge only a defined initializer in the target's canonical physical registry after
    /// file emission. This never grants allocation, and artifact presence is not evidence.
    fn emitted_constructor_initializer(
        &self,
        _state: &mut Self::State,
        _declaration: &ConstructorInitializerDeclaration,
    ) -> bool {
        false
    }

    /// Report what makes the accumulated module unemittable as a whole (a program with no entry,
    /// say) before anything is finalized. An error here suppresses [`Backend::finalize`].
    fn check_module(&self, _state: &Self::State, _diags: &mut DiagSink) {}

    /// Emit any whole-module artifacts from the accumulated `state` (e.g. `META-INF/<m>.kotlin_module`).
    fn finalize(&self, state: Self::State, module_name: &str) -> Vec<Artifact>;
}

#[cfg(test)]
mod coroutine_runtime_tests;
#[cfg(test)]
mod declaration_name_tests;
#[cfg(test)]
mod local_property_accessor_tests;
#[cfg(test)]
mod plugin_class_name_tests;
#[cfg(test)]
mod property_layout_tests;
