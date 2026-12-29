//! Deprecation of dependency declarations, published at the provider boundary.
//!
//! A class file states a declaration's deprecation ([`DeclaredDeprecation`]): Kotlin's
//! `@Deprecated` with the `@DeprecatedSinceKotlin` that replaces its level, or a Java declaration's
//! `Deprecated` attribute. The level in effect depends on this compilation's API version, which
//! only the provider knows, so the provider resolves it here and publishes it on the declaration
//! together with kotlinc's SYMBOL rendering of that declaration (`FirDiagnosticRenderers.SYMBOL`).
//! A use of the declaration reports what was published; the checker never reopens the class file.
//!
//! The rendering itself is [`crate::libraries::declaration_rendering`]'s.

use std::sync::Arc;

use super::JvmLibraries;
use crate::jvm::classreader::ClassInfo;
use crate::libraries::declaration_rendering::{
    classifier_symbol, constructor_deprecation, constructor_symbol, publish_property, published,
    ClassifierShape, FunctionSymbol, PropertyDeclaration,
};
use crate::libraries::{FunctionInfo, LibraryMember, PropertyInfo};
use crate::types::{DeclaredDeprecation, DeprecatedDeclaration, Deprecation, Ty, TypeName};

/// The deprecations one dependency property states: its own (on its annotation method) and each
/// accessor's.
#[derive(Clone, Copy, Default)]
pub(super) struct PropertyDeprecations<'a> {
    pub property: Option<&'a DeclaredDeprecation>,
    pub getter: Option<&'a DeclaredDeprecation>,
    pub setter: Option<&'a DeclaredDeprecation>,
}

impl<'a> PropertyDeprecations<'a> {
    /// What a Kotlin dependency property's metadata record was stamped with.
    pub(super) fn of(property: &'a crate::jvm::metadata::MetaProp) -> Self {
        Self {
            property: property.deprecation.as_deref(),
            getter: property.getter_deprecation.as_deref(),
            setter: property.setter_deprecation.as_deref(),
        }
    }
}

impl JvmLibraries {
    fn effective_deprecation(&self, declared: Option<&DeclaredDeprecation>) -> Option<Deprecation> {
        declared?.effective(self.api_version)
    }

    /// Publish a dependency function's deprecation on its callable.
    pub(super) fn publish_function_deprecation(
        &self,
        function: Option<&mut FunctionInfo>,
        declared: Option<&DeclaredDeprecation>,
    ) {
        let (Some(function), Some(deprecation)) = (function, self.effective_deprecation(declared))
        else {
            return;
        };
        let symbol = FunctionSymbol {
            name: &function.callable.name,
            generic_sig: function.generic_sig.as_ref(),
            receiver: function.receiver,
            params: &function.callable.params,
            ret: function.callable.ret,
            call_sig: &function.call_sig,
            context_count: function.context_count,
            suspend: function.flags.suspend,
            java_static: false,
        }
        .render();
        function.callable.deprecation = Some(published(deprecation, symbol));
    }

    /// A dependency member function's deprecation. A Java static method renders as `static fun`.
    pub(super) fn member_deprecation(
        &self,
        member: &LibraryMember,
        declared: Option<&DeclaredDeprecation>,
        java_static: bool,
    ) -> Option<Arc<DeprecatedDeclaration>> {
        let deprecation = self.effective_deprecation(declared)?;
        let symbol = FunctionSymbol {
            name: &member.name,
            generic_sig: member.generic_sig.as_ref(),
            receiver: None,
            params: &member.params,
            ret: member.ret,
            call_sig: &member.call_sig,
            context_count: member.context_count,
            suspend: member.suspend(),
            java_static,
        }
        .render();
        Some(published(deprecation, symbol))
    }

    /// Publish the deprecation of the dependency classifier `ci` declares, as `classifier`, and of
    /// each of its `constructors`; returns the classifier's.
    pub(super) fn publish_classifier_deprecation(
        &self,
        ci: &ClassInfo,
        classifier: &ClassifierShape<'_>,
        constructors: &mut [LibraryMember],
        outer: Option<TypeName>,
    ) -> Option<Arc<DeprecatedDeclaration>> {
        let meta_constructors = &self.cp.class_members(ci).constructors;
        for constructor in constructors {
            let declared = if ci.meta.is_present() {
                let realization_name = constructor
                    .physical_name
                    .as_deref()
                    .unwrap_or(&constructor.name);
                let exact_realization = (!constructor.descriptor.is_empty()).then(|| {
                    meta_constructors.iter().find(|declaration| {
                        declaration.jvm_name == realization_name
                            && declaration.jvm_desc == Some(constructor.descriptor.as_str())
                    })
                });
                exact_realization
                    .flatten()
                    .or_else(|| {
                        constructor
                            .descriptor
                            .is_empty()
                            .then(|| {
                                meta_constructors.iter().find(|declaration| {
                                    declaration.params.names == constructor.call_sig.param_names
                                        && declaration.params.types == constructor.params
                                })
                            })
                            .flatten()
                    })
                    .and_then(|declaration| declaration.deprecation.as_deref())
            } else {
                ci.methods
                    .iter()
                    .find(|method| {
                        method.name == "<init>" && method.descriptor == constructor.descriptor
                    })
                    .and_then(|method| method.deprecation.as_deref())
            };
            constructor.deprecation = self.publish_constructor_deprecation(
                constructor,
                declared,
                classifier,
                ci.deprecation.as_deref(),
                outer,
            );
        }
        self.classifier_deprecation(ci.deprecation.as_deref(), classifier)
    }

    /// A dependency constructor's deprecation: the more severe of its own and its classifier's,
    /// rendered as the constructor, as kotlinc reports a constructor call.
    fn publish_constructor_deprecation(
        &self,
        constructor: &LibraryMember,
        declared: Option<&DeclaredDeprecation>,
        classifier: &ClassifierShape<'_>,
        classifier_declared: Option<&DeclaredDeprecation>,
        outer: Option<TypeName>,
    ) -> Option<Arc<DeprecatedDeclaration>> {
        let deprecation = constructor_deprecation(
            self.effective_deprecation(declared),
            self.effective_deprecation(classifier_declared),
        )?;
        let symbol = constructor_symbol(constructor, classifier, outer);
        Some(published(deprecation, symbol))
    }

    /// Publish a Kotlin dependency property's deprecation, as its metadata record `declared` was
    /// stamped, on `property`.
    pub(super) fn publish_kotlin_property_deprecation(
        &self,
        property: Option<&mut PropertyInfo>,
        declared: &crate::jvm::metadata::MetaProp,
    ) {
        if let Some(property) = property {
            self.publish_property_deprecation(
                property,
                PropertyDeprecations::of(declared),
                PropertyDeclaration::Kotlin,
            );
        }
    }

    /// Publish a dependency property's deprecation on its accessors. A property's own deprecation
    /// covers both; an accessor's covers its own uses. Both render the property.
    pub(super) fn publish_property_deprecation(
        &self,
        property: &mut PropertyInfo,
        declared: PropertyDeprecations<'_>,
        declaration: PropertyDeclaration,
    ) {
        publish_property(
            property,
            self.effective_deprecation(declared.property),
            self.effective_deprecation(declared.getter),
            self.effective_deprecation(declared.setter),
            declaration,
        );
    }

    /// A dependency classifier's deprecation.
    fn classifier_deprecation(
        &self,
        declared: Option<&DeclaredDeprecation>,
        classifier: &ClassifierShape<'_>,
    ) -> Option<Arc<DeprecatedDeclaration>> {
        let deprecation = self.effective_deprecation(declared)?;
        Some(published(deprecation, classifier_symbol(classifier)))
    }
}

/// The supertypes `ci` declares, in source terms: its Kotlin metadata's, or a Java class's
/// superclass (`Object` as `Any`) and interfaces.
pub(super) fn declared_supertypes(ci: &ClassInfo) -> Vec<Ty> {
    if ci.meta.is_present() {
        return ci.meta.class_supertypes.clone();
    }
    ci.super_class
        .iter()
        .map(|superclass| {
            if superclass.matches("java/lang/Object") {
                Ty::obj("kotlin/Any")
            } else {
                Ty::obj_name(*superclass)
            }
        })
        .chain(ci.interfaces.iter_ids().map(Ty::obj_name))
        .collect()
}
