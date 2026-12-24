//! The access site a resolver answers visibility for: its package, file, lexically enclosing
//! classifiers, and lexical visibility-suppression policy, with the classifier, member, and
//! property access predicates every lookup reads from them.

use super::*;

/// Whether a use site can see a callable candidate of any kind through a receiver, whatever a
/// `@Suppress` of the visibility errors says. The checker owns the decision (lexical classes,
/// module ownership, protected receivers); this resolver only consumes it when it ranks candidates.
pub(crate) trait CallableAccessSite {
    fn callable_visible(&self, candidate: &FunctionInfo, receiver: Ty) -> bool;
}

/// Why a use site cannot name a classifier that resolution found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClassifierDenial {
    /// The classifier's own visibility hides it from the site.
    Access(crate::symbol_source::ClassifierAccess),
    /// The classifier is visible, but the platform module declaring it does not export its package
    /// to code outside every named module.
    PackageNotExported { module: String, package: TypeName },
}

impl ClassifierDenial {
    /// The diagnostic a `@Suppress` names to silence this denial.
    pub(crate) fn suppression_name(&self) -> &'static str {
        match self {
            Self::Access(_) => "INVISIBLE_REFERENCE",
            Self::PackageNotExported { .. } => "JAVA_MODULE_DOES_NOT_EXPORT_PACKAGE",
        }
    }
}

impl<'a> SymbolResolver<'a> {
    pub(crate) fn with_access_context(
        mut self,
        package: TypeName,
        file: u32,
        classes: Vec<TypeName>,
    ) -> Self {
        self.access_package = Some(package);
        self.access_file = Some(file);
        self.lexical_classes = classes;
        self
    }

    /// Install the access site's lexical visibility-suppression policy (see
    /// [`Self::visibility_suppressed`]). The policy is resolved by the caller from the
    /// `kotlin.Suppress` applications in force at the site; this resolver never derives it.
    pub(crate) fn with_visibility_suppression(mut self, suppressed: bool) -> Self {
        self.visibility_suppressed = suppressed;
        self
    }

    pub(crate) fn with_reference_visibility(
        mut self,
        reference: crate::kotlin_version::ReferenceProfile,
    ) -> Self {
        self.inherits_protected_companion_block_access =
            !reference.has(crate::kotlin_version::Quirk::ProtectedCompanionBlockAccessIsOwnerOnly);
        self
    }

    /// Install the access site's callable visibility. Overload selection then ranks a candidate
    /// this site cannot see below every visible applicable candidate, as Kotlin ranks a visibility
    /// error below a resolved call.
    pub(crate) fn with_callable_access(mut self, site: &'a dyn CallableAccessSite) -> Self {
        self.callable_access = Some(site);
        self
    }

    pub(super) fn classifier_accessible(&self, internal: TypeName) -> bool {
        let Some(classifier) = self.src.classifier(internal) else {
            return false;
        };
        if self.visibility_suppressed {
            return true;
        }
        // A companion's physical nested classifier may be non-public even though source code exposes
        // it through the outer classifier's public companion value (`Double.Companion`). Admit exactly
        // that metadata edge; an arbitrary internal nested classifier remains inaccessible.
        if let Some(owner) = internal.nested_owner() {
            let exposed_companion = self
                .src
                .classifier(owner)
                .and_then(|outer| outer.companion_object.as_ref().map(|(_, name)| *name))
                .is_some_and(|companion| companion == internal);
            if exposed_companion && self.classifier_accessible(owner) {
                return true;
            }
        }
        let visibility = classifier.access.visibility();
        if classifier.access == crate::libraries::ClassifierAccess::Public
            || (classifier.access == crate::libraries::ClassifierAccess::Internal
                && (self
                    .module
                    .is_some_and(|module| module.classifier(internal).is_some())
                    || self
                        .lib
                        .dependency_access_policy()
                        .internal_classifier_accessible_in(self.access_file, internal)))
        {
            return true;
        }
        if classifier.access == crate::libraries::ClassifierAccess::PackagePrivate
            && self.package_private_member_accessible(internal)
        {
            return true;
        }
        if classifier.access == crate::libraries::ClassifierAccess::Private
            && !classifier.is_nested
            && classifier.source_file == self.access_file
        {
            return true;
        }
        // A private/protected nested classifier is a member of its enclosing classifier. Module
        // lookup therefore needs the lexical owner stack: code in `Outer` (or one of its nested
        // classes) may name `Outer$Hidden` / `Outer$Stage` directly. Protected access from a
        // subclass is handled by the inherited-classifier walk below; this arm covers the declaring
        // class itself, which does not inherit from itself. The module source separately handles
        // top-level file-private declarations.
        if matches!(
            visibility,
            crate::types::Visibility::Private | crate::types::Visibility::Protected
        ) && self
            .module
            .is_some_and(|module| module.classifier(internal).is_some())
        {
            // A private member of a companion object is visible throughout the class that owns the
            // companion (kotlinc's private visibility treats the companion's containing class as
            // the declaring scope), so `Outer` may name `Outer$Companion$Hidden`.
            let declaring_owner = internal.nested_owner().map(|declaring_owner| {
                match declaring_owner.nested_owner() {
                    Some(outer)
                        if visibility == crate::types::Visibility::Private
                            && self.src.classifier(outer).and_then(|outer| {
                                outer.companion_object.as_ref().map(|(_, name)| *name)
                            }) == Some(declaring_owner) =>
                    {
                        outer
                    }
                    _ => declaring_owner,
                }
            });
            if declaring_owner.is_some_and(|declaring_owner| {
                self.lexical_classes
                    .iter()
                    .copied()
                    .any(|lexical| lexical.same_or_nested_within(declaring_owner))
            }) {
                return true;
            }
        }
        if !classifier.is_nested {
            return false;
        }
        let simple = internal.nested_segment_ref();
        self.lexical_classes.iter().copied().any(|owner| {
            inherited_nested_classifier_name(
                simple,
                nested_classifier_supertypes(&self.src, owner),
                |candidate_owner| nested_classifier_supertypes(&self.src, candidate_owner),
                |candidate| inherited_classifier_shape(&self.src, candidate, owner).is_some(),
            ) == InheritedNestedClassifier::Found(internal)
        })
    }

    pub(crate) fn inaccessible_classifier_access(
        &self,
        internal: TypeName,
    ) -> Option<ClassifierDenial> {
        let access = self.src.classifier(internal)?.access;
        if !self.classifier_accessible(internal) {
            return Some(ClassifierDenial::Access(access));
        }
        let module = self
            .lib
            .dependency_access_policy()
            .unexported_package_module(internal)?;
        Some(ClassifierDenial::PackageNotExported {
            module,
            package: internal.namespace(),
        })
    }

    pub(super) fn package_private_member_accessible(&self, owner: TypeName) -> bool {
        self.visibility_suppressed
            || self
                .access_package
                .is_some_and(|package| package == owner.namespace())
    }

    /// Source visibility of a package-level or extension property from this access site.
    pub(super) fn property_visible(&self, property: &PropertyInfo) -> bool {
        self.visibility_suppressed || source_property_visible(self.lib, self.access_file, property)
    }
}
