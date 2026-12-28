//! The call-site values of an inline body's reified type parameters.
//!
//! This is the contract between the emitter, which knows each call's reified arguments, and the
//! symbolic inliner, the only code that specializes an inline body for them.

use crate::fx_hash::HashMap;

/// Reified arguments at one inline call site, in the forms the body's markers consume.
#[derive(Clone, Debug, Default)]
pub struct ReifiedArguments {
    /// The reference profile of the host where the specialized code will run.
    pub reference: crate::kotlin_version::ReferenceProfile,
    pub classes: HashMap<String, ReifiedArgument>,
    pub type_of: HashMap<String, Vec<crate::jvm::type_of::TypeOfInsn>>,
    /// What a plugin replaces its magic-call markers with, by the marker string the body loads and
    /// then by the reified parameter's name (`T`, or `T?` for the nullable form).
    pub plugin_markers: HashMap<String, HashMap<String, PluginMarkerRewrite>>,
}

/// Where a plugin-defined marker's rewrite finds the local its stub call read. The rewrite's nodes
/// name it with this slot and the inliner substitutes the real one.
pub const PLUGIN_OPERAND_SLOT: u16 = u16::MAX;

/// One plugin-defined reified operation at one call site. kotlinc's inliner finds
/// `reifiedOperationMarker; aconst_null; ldc <marker>; MagicApiIntrinsics.voidMagicApiCall` in a
/// body, asks the plugin that owns the marker string what replaces it, and removes the operation
/// marker, the placeholder, the magic call and the stub the plugin consumes.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginMarkerRewrite {
    /// The instructions after the magic call the rewrite consumes: the stub call that the plugin's
    /// code replaces, preceded by whatever the stub reads.
    pub consumed: usize,
    /// The first consumed instruction loads a local, which the rewrite's nodes may read back.
    pub reads_loaded_operand: bool,
    pub nodes: Vec<crate::jvm::method_node::Node>,
}

/// The call-site value of one reified type parameter of an inline body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReifiedArgument {
    /// A concrete JVM class (internal name): the marker is erased and its type-bearing op
    /// repointed. `classifier` is the argument's semantic classifier identity when it names one
    /// (not a function type, an array or `Nothing`); a declaration fact such as an enum's entries
    /// accessor is looked up by it, never by the physical name. `nullable`, `intrinsic` and
    /// `rendered` (the type as kotlinc spells it in a failed cast's message) decide the code an
    /// `is`, `as` or `as?` needs around that op.
    Class {
        internal: String,
        classifier: Option<crate::types::TypeName>,
        nullable: bool,
        intrinsic: Option<crate::ir::TypeCheckRole>,
        rendered: String,
    },
    /// A reified type parameter of the HOST (its source name, and whether the argument is `T?`). The
    /// host is itself a reified inline body, so the marker stays, renamed to the host's parameter,
    /// and the type-bearing op keeps its erased placeholder until the host's own caller reifies it.
    Forwarded { name: String, nullable: bool },
}

/// How a call site reads the entries of one concrete enum, as kotlinc's
/// `ReifiedTypeInliner.processSpecialEnumFunction` decides it from the enum's declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnumEntriesRead {
    /// The enum's provider published a static entries accessor: call exactly that target.
    Accessor {
        owner: String,
        name: String,
        descriptor: String,
    },
    /// The enum does not (a Java enum, or a Kotlin enum compiled before `entries`): the call site's
    /// class reads the static `field` of its synthetic mapping class `class`, which builds the
    /// entries from `values()` once.
    Mapping { class: String, field: String },
}

/// The call site's answer to [`EnumEntriesRead`] for each enum an inlined body reads the entries
/// of. A read that claims a mapping field claims it for the class the body is inlined into.
pub trait EnumEntriesReads {
    /// How the enum `classifier` (JVM class `internal`) is read. `None` when its declaration is
    /// not an enum this call site can read, which the inliner refuses.
    fn entries(
        &mut self,
        classifier: crate::types::TypeName,
        internal: &str,
    ) -> Option<EnumEntriesRead>;
}

/// [`EnumEntriesReads`] where answering a read needs no exclusive access: an anonymous object copied
/// into the call site's class reads enum entries the way the call's own body does, through the
/// mapping class that class owns.
pub trait EnumEntriesSource {
    fn entries_read(
        &self,
        classifier: crate::types::TypeName,
        internal: &str,
    ) -> Option<EnumEntriesRead>;
}

/// An [`EnumEntriesSource`] as the [`EnumEntriesReads`] the inliner asks.
pub(in crate::jvm) struct SharedEnumEntriesReads<'a>(pub(in crate::jvm) &'a dyn EnumEntriesSource);

impl EnumEntriesReads for SharedEnumEntriesReads<'_> {
    fn entries(
        &mut self,
        classifier: crate::types::TypeName,
        internal: &str,
    ) -> Option<EnumEntriesRead> {
        self.0.entries_read(classifier, internal)
    }
}

/// No declaration is readable: every entries read is refused.
pub(in crate::jvm) struct NoEnumEntriesReads;

impl EnumEntriesSource for NoEnumEntriesReads {
    fn entries_read(
        &self,
        _classifier: crate::types::TypeName,
        _internal: &str,
    ) -> Option<EnumEntriesRead> {
        None
    }
}

impl EnumEntriesReads for NoEnumEntriesReads {
    fn entries(
        &mut self,
        _classifier: crate::types::TypeName,
        _internal: &str,
    ) -> Option<EnumEntriesRead> {
        None
    }
}
