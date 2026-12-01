//! Runtime capabilities made unsafe by declarations in the current file.
//!
//! These summaries are computed once from checked override identities and classifier facts. Body
//! lowering then asks the summary instead of rediscovering declaration relationships at each call.

use krusty::ir::IrFile;
use krusty::types::Ty;

use super::classifier_shapes;

/// Dependency types this file puts a class of its own behind, by resolved identity.
///
/// A class another unit `laid_out` is not one: it is an ordinary class of the program, whose
/// members a call reaches through its own table whichever subclass the receiver is. That holds
/// only while every instance of the class is the program's: the runtime also makes instances of
/// an integral range's iterator (an array's or a range's walk), and a call keyed on such a
/// receiver must still tell the file's own subclasses from those.
pub(super) fn implemented_dependencies(
    ir: &IrFile,
    laid_out: impl Fn(krusty::types::TypeName) -> bool,
) -> krusty::fx_hash::HashSet<krusty::types::TypeName> {
    let mut owners = krusty::fx_hash::HashSet::default();
    for edge in ir.function_overrides.values().flatten() {
        if matches!(
            edge.overridden,
            krusty::fir::ResolvedFunctionOverrideTarget::External(_)
        ) {
            owners.insert(edge.overridden_owner);
        }
    }
    for edge in ir.property_overrides.values().flatten() {
        if matches!(
            edge.overridden,
            krusty::fir::ResolvedPropertyOverrideTarget::External(_)
        ) {
            owners.insert(edge.overridden_owner);
        }
    }
    owners
        .retain(|&owner| !laid_out(owner) || classifier_shapes::is_integral_range_iterator(owner));
    owners
}

/// Collection representation shapes this file puts a class of its own behind.
pub(super) fn implemented_collections(
    ir: &IrFile,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
) -> krusty::fx_hash::HashSet<super::super::super::intrinsics::CollectionShape> {
    let mut shapes = krusty::fx_hash::HashSet::default();
    for edge in ir.function_overrides.values().flatten() {
        if matches!(
            edge.overridden,
            krusty::fir::ResolvedFunctionOverrideTarget::External(_)
        ) {
            shapes.extend(classifier_shapes::collection_shape(
                classifiers,
                edge.overridden_owner,
            ));
        }
    }
    for edge in ir.property_overrides.values().flatten() {
        if matches!(
            edge.overridden,
            krusty::fir::ResolvedPropertyOverrideTarget::External(_)
        ) {
            shapes.extend(classifier_shapes::collection_shape(
                classifiers,
                edge.overridden_owner,
            ));
        }
    }
    shapes
}

/// Whether this file overrides either runtime-owned `Throwable` accessor.
pub(super) fn overrides_a_throwable_accessor(ir: &IrFile) -> bool {
    ir.property_overrides.values().flatten().any(|edge| {
        matches!(
            edge.overridden,
            krusty::fir::ResolvedPropertyOverrideTarget::External(_)
        ) && super::super::super::intrinsics::throwable_field(edge.overridden_owner, &edge.name)
            .is_some()
    })
}

/// Whether an object declared here could stand behind a `Comparable<T>` receiver.
pub(super) fn declares_its_own_comparable(ir: &IrFile) -> bool {
    let named = |class: &krusty::ir::IrClass| {
        std::iter::once(class.superclass)
            .chain(class.interfaces.iter())
            .chain(
                class
                    .supertypes
                    .iter()
                    .copied()
                    .filter_map(Ty::obj_internal),
            )
            .any(crate::intrinsics::is_comparable_supertype)
    };
    ir.classes.iter().any(|class| {
        // The runtime orders an enum's constants by their ordinals, its own storage.
        !(super::super::super::classes::is_enum(class) || class.is_enum_entry) && named(class)
    }) || ir.function_overrides.values().flatten().any(|edge| {
        matches!(
            edge.overridden,
            krusty::fir::ResolvedFunctionOverrideTarget::External(_)
        ) && edge.overridden_owner == krusty::types::wk::comparable()
            && edge.name == "compareTo"
            && matches!(edge.declared_parameters.as_slice(), [parameter] if parameter.is_ty_param())
            && edge.declared_result == Ty::Int
    })
}

/// The capabilities the files of one program made unsafe for the runtime's own tables, kept across
/// every file lowered: see [`declares_its_own_comparable`] and [`implemented_dependencies`].
#[derive(Default)]
pub struct ProgramDeclarations {
    declares_its_own_comparable: bool,
    implemented_dependencies: krusty::fx_hash::HashSet<krusty::types::TypeName>,
}

/// Whether `owner` is a dependency interface identified by its declaration alone (no collection
/// or function role, which have representations of their own), or the enum base whose order the
/// runtime owns. A program object standing behind such a type has no answer in the runtime's own
/// tables, so a call through it dispatches to the object whichever unit declares its class.
fn is_nominal_dependency_interface(
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    owner: krusty::types::TypeName,
) -> bool {
    crate::intrinsics::is_comparable_supertype(owner)
        || classifiers.classifier(owner).is_some_and(|fact| {
            fact.is_interface()
                && !super::classifier_shapes::has_runtime_representation(classifiers, owner)
                && fact.klib_identity.is_some()
        })
}

impl ProgramDeclarations {
    /// Take in, before any file is lowered, the dependency interfaces a source file of the program
    /// implements: a dependency body calling through one must reach the program's objects by
    /// dispatch, where the runtime's own answer covers only the objects it makes.
    pub(in crate::codegen) fn absorb_comparable(
        &mut self,
        ir: &IrFile,
        classifiers: &dyn krusty::backend::BackendClassifierSource,
    ) {
        self.declares_its_own_comparable |= declares_its_own_comparable(ir);
        self.implemented_dependencies.extend(
            implemented_dependencies(ir, |_| false)
                .into_iter()
                .filter(|&owner| is_nominal_dependency_interface(classifiers, owner)),
        );
    }

    /// Whether `ir` or an earlier file of the program declares its own `Comparable`.
    pub(super) fn declares_comparable_with(&self, ir: &IrFile) -> bool {
        declares_its_own_comparable(ir) || self.declares_its_own_comparable
    }

    /// The dependency types `ir` puts a class of its own behind, with those of the files lowered
    /// before it.
    pub(super) fn implemented_dependencies_with(
        &self,
        ir: &IrFile,
        laid_out: impl Fn(krusty::types::TypeName) -> bool,
    ) -> krusty::fx_hash::HashSet<krusty::types::TypeName> {
        let mut own = implemented_dependencies(ir, laid_out);
        own.extend(self.implemented_dependencies.iter().copied());
        own
    }

    /// Take in what a file of the program's own source declares. Only source files count: a
    /// library class a support unit lays out answers through its own table, whichever type
    /// reaches it.
    pub(super) fn absorb(
        &mut self,
        ir: &IrFile,
        classifiers: &dyn krusty::backend::BackendClassifierSource,
        laid_out: impl Fn(krusty::types::TypeName) -> bool,
    ) {
        self.declares_its_own_comparable |= declares_its_own_comparable(ir);
        // Only the runtime-provided interfaces are program-wide, as in `absorb_comparable`: any
        // other interface a source unit implements stays a fact of that unit, and a file that
        // implements none of its own reaches that unit's classes through the runtime's tables.
        self.implemented_dependencies.extend(
            implemented_dependencies(ir, laid_out)
                .into_iter()
                .filter(|&owner| is_nominal_dependency_interface(classifiers, owner)),
        );
    }
}
