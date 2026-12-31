//! The written supertype list of one source classifier, split into its superclass entry and its
//! nominal interfaces in declaration order.
//!
//! kotlinc walks a classifier's direct supertypes in the order they are written, superclass
//! included, so the split keeps the superclass's slot among the interfaces rather than only its
//! identity.

use super::*;
use crate::ast::{ClassDecl, CtorDelegation, TypeRef};
use crate::resolve::StreamedClassifierHeader;

pub(in crate::resolve) struct WrittenSupertypes<'a> {
    /// `: Base(..)`, or a parenless base the declaration's constructors make a superclass.
    pub(in crate::resolve) superclass: Option<&'a TypeRef>,
    /// The nominal interfaces, in written order.
    pub(in crate::resolve) interfaces: Vec<&'a TypeRef>,
    /// How many of [`Self::interfaces`] the declaration lists before [`Self::superclass`].
    pub(in crate::resolve) interfaces_before_superclass: u32,
}

pub(in crate::resolve) fn split_written<'a>(
    file: &crate::ast::File,
    class: &ClassDecl,
    header: &'a StreamedClassifierHeader,
    diags: &mut crate::diag::DiagSink,
    is_class: impl FnMut(&TypeRef) -> bool,
) -> WrittenSupertypes<'a> {
    WrittenSupertypes::split(file, class, header, diags, is_class)
}

impl<'a> WrittenSupertypes<'a> {
    /// Splits `header`'s supertypes. `is_class` classifies a written entry that may be a parenless
    /// base; it is asked only when the declaration has no primary constructor call to its base and
    /// a secondary constructor delegates to `super`.
    pub(in crate::resolve) fn split(
        file: &crate::ast::File,
        class: &ClassDecl,
        header: &'a StreamedClassifierHeader,
        diags: &mut crate::diag::DiagSink,
        mut is_class: impl FnMut(&TypeRef) -> bool,
    ) -> Self {
        // A header constructor call without a primary is reported before an unresolved supertype.
        super::super::superclass_validation::report_header_constructor_without_primary(
            file, class, diags,
        );
        // The parser can promote only a SAME-FILE base; at this all-files signature pass, the
        // caller classifies an other-file module declaration or a library classifier, and both
        // origins feed the same superclass entry.
        let parenless = if class.primary_ctor_annotations.is_some()
            || header.base.is_some()
            || !class.secondary_ctors.iter().any(|constructor| {
                matches!(
                    constructor.delegation,
                    CtorDelegation::Super(_) | CtorDelegation::None
                )
            }) {
            None
        } else {
            header
                .supertypes
                .iter()
                .find(|&supertype| is_class(supertype))
        };
        let parenless_name = parenless.map(|base| base.name.as_str());
        let interfaces = header
            .supertypes
            .iter()
            // A function supertype through the numbered semantic classifier contributes both its
            // nominal `kotlin/FunctionN` edge and its exact callable shape. Only the unmaterialized
            // `<fun>` marker used by suspend/big-arity shapes lacks a nominal classifier and must
            // stay out of hierarchy traversal.
            .filter(|t| t.name != "<fun>")
            .filter(|t| parenless_name != Some(t.name.as_str()))
            .collect::<Vec<_>>();
        let superclass = header.base.as_ref().or(parenless);
        let before = superclass.map_or(0, |base| {
            interfaces
                .iter()
                .filter(|t| t.span.lo < base.span.lo)
                .count()
        });
        Self {
            superclass,
            interfaces,
            interfaces_before_superclass: u32::try_from(before)
                .expect("a classifier's interface count fits u32"),
        }
    }
}

/// The interfaces compiler plugins give a class beyond those it writes, as kotlinc's plugin
/// supertype generators do.
pub(in crate::resolve) struct GeneratedSupertypes {
    /// Each generated interface's position in the classifier's interface list, and its arguments.
    arguments: Vec<(usize, Vec<Ty>)>,
}

impl GeneratedSupertypes {
    /// Append to `interfaces` the ones `plugins` generate that the class does not already list.
    pub(in crate::resolve) fn append(
        plugins: &crate::plugins::PluginHost,
        header: &crate::plugins::FrontendClassifierHeader<'_>,
        interfaces: &mut Vec<String>,
    ) -> Self {
        let mut supertypes = Vec::new();
        plugins.generate_frontend_supertypes(header, &mut supertypes);
        let mut arguments = Vec::new();
        for supertype in supertypes {
            let Some(classifier) = supertype.kotlin_class_internal() else {
                continue;
            };
            if interfaces.iter().any(|listed| classifier.matches(listed)) {
                continue;
            }
            arguments.push((interfaces.len(), supertype.type_args().to_vec()));
            // The classifier signature lists its interfaces as text.
            interfaces.push(classifier.render());
        }
        Self { arguments }
    }

    /// The superclass kotlinc records for a class that writes no supertype at all but is
    /// generated one: its implicit `Any` stays in the list the generated one is appended to.
    pub(in crate::resolve) fn superclass_beside(&self) -> Option<String> {
        matches!(self.arguments.first(), Some((0, _))).then(|| "kotlin/Any".to_string())
    }

    /// The arguments of every interface, parallel to the classifier's interface list.
    pub(in crate::resolve) fn interface_type_args(
        self,
        written: &[&TypeRef],
        classes: &ClassNames,
        type_parameters: &TParams,
        diags: &mut crate::diag::DiagSink,
    ) -> Vec<Vec<Ty>> {
        let mut arguments = written
            .iter()
            .map(|interface| {
                interface
                    .targs
                    .iter()
                    .map(|argument| ty_of_ref(argument, classes, type_parameters, diags))
                    .collect()
            })
            .collect::<Vec<Vec<Ty>>>();
        for (ordinal, generated) in self.arguments {
            arguments.resize(ordinal, Vec::new());
            arguments.push(generated);
        }
        arguments
    }
}
