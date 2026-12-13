//! The names Kotlin gives a member classifier: its dotted qualified name and its simple name.
//!
//! A member classifier is one declared at top level or nested in another. Its qualified name is
//! its package, then each enclosing classifier, then itself, joined with `.`
//! (`ClassId.asFqNameString`); its simple name is its own segment. Both are read from the exact
//! nesting identities the name tree records, never by splitting a rendered spelling: a source
//! segment may itself contain `$` or `.`. Local classifiers and anonymous objects are not member
//! classifiers and have no name of this shape; [`source_class_names`] gives every source classifier
//! of a file the name Kotlin's IR gives it.

use crate::ir::{
    ClassId, IrClass, IrFile, IrLocalClassNameProvenance, IrLocalClassOwner, IrSiteClassContainer,
    IrSiteClassName,
};
use crate::libraries::ClassifierDeclarationKey;
use crate::types::{ClassifierDeclarationName, TypeName};

use super::BackendClassifierSource;

/// The simple name Kotlin's IR gives an anonymous object (`SpecialNames.NO_NAME_PROVIDED`).
pub const ANONYMOUS_OBJECT_NAME: &str = crate::ir::IrSiteClassName::ANONYMOUS_OBJECT;

/// The qualified and simple name of a classifier.
pub struct ClassNames {
    /// `pkg.Outer.Inner`.
    pub qualified: String,
    /// `Inner`.
    pub simple: String,
}

/// The names of the member classifier `name`.
pub fn member_class_names(name: TypeName) -> ClassNames {
    let mut nested = Vec::new();
    let mut outer = name;
    while let Some(owner) = outer.nested_owner() {
        nested.push(
            outer
                .nested_segment_within(owner)
                .unwrap_or_else(|| outer.nested_segment_ref()),
        );
        outer = owner;
    }
    let simple = nested
        .first()
        .copied()
        .unwrap_or_else(|| outer.segment_ref())
        .to_string();
    // Boundary conversion: the package path is spelled with `/` in the name tree.
    let mut qualified = outer.render().replace('/', ".");
    for segment in nested.iter().rev() {
        qualified.push('.');
        qualified.push_str(segment);
    }
    ClassNames { qualified, simple }
}

/// The declaration a call-site copy of an anonymous object was regenerated from, following copies
/// of copies; `class` itself when it is not a copy. Kotlin's IR names a regenerated class as it
/// names its declaration. A cyclic or dangling source chain has no declaration, so the copy has no
/// source names rather than the names of some class on the chain.
fn copied_declaration(ir: &IrFile, class: ClassId) -> Option<ClassId> {
    let mut current = class;
    let mut seen = crate::fx_hash::HashSet::default();
    while let Some(copy) = ir.specialized_anonymous_classes.get(&current) {
        if !seen.insert(current) {
            return None;
        }
        current = copy.source;
    }
    ir.classes.get(current as usize).map(|_| current)
}

/// The names of a classifier a plugin generates as a named member of a source class (the
/// `$serializer` of a serializable class): Kotlin's IR names it as it names any member classifier,
/// after its owner. `None` for any other generated classifier, which has no spelling from source.
fn plugin_member_class_names(ir: &IrFile, declaration: &crate::ir::IrClass) -> Option<ClassNames> {
    let name = declaration.fq_name_id();
    if !ir.is_synthetic_class(name) {
        return None;
    }
    let owner = ir.class_id_by_name(name.nested_owner()?)?;
    source_class_names(ir, owner)?;
    Some(member_class_names(name))
}

/// The names Kotlin's IR gives the source classifier `class` of `ir`. Its qualified name
/// (`kotlinFqName`) is the package, then each enclosing classifier, then the classifier itself,
/// joined with `.`; its simple name is its own segment. An executable scope contributes no segment,
/// so a local classifier declared in a function of `Outer` is `pkg.Outer.Local`, and an anonymous
/// object's own segment is [`ANONYMOUS_OBJECT_NAME`].
///
/// The names are read from the declaration-owned naming provenance a local classifier records (its
/// lexical owner and its source segment), or from the declaration site recorded for one that a
/// serialized body declares or an inline call regenerates; never from its physical identity. A
/// call-site copy with no recorded site takes its declaration's names. `None` for a classifier the
/// compiler generated without a published name, for a copy whose source chain does not end in a
/// declaration, and for one nested in an enum entry body, whose segment Kotlin does not spell
/// from source.
pub fn source_class_names(ir: &IrFile, class: ClassId) -> Option<ClassNames> {
    if let Some(site) = &ir.classes[class as usize].site_name {
        if ir.classes[class as usize].is_enum_entry {
            return None;
        }
        return site_class_names(ir, site);
    }
    let class = copied_declaration(ir, class)?;
    let declaration = &ir.classes[class as usize];
    if declaration.is_enum_entry {
        return None;
    }
    if let Some(site) = &declaration.site_name {
        return site_class_names(ir, site);
    }
    if !declaration.is_source_declared {
        return plugin_member_class_names(ir, declaration);
    }
    let Some(provenance) = ir.local_class_name_provenance.get(&class) else {
        if declaration.is_local_class || declaration.is_anonymous_object {
            return None;
        }
        // A member classifier. An owner this file declares with naming provenance of its own is
        // local, and then so would this classifier be: it has no member name.
        let mut owner = declaration.fq_name_id().nested_owner();
        while let Some(name) = owner {
            if ir
                .class_id_by_name(name)
                .is_some_and(|owner| ir.local_class_name_provenance.contains_key(&owner))
            {
                return None;
            }
            owner = name.nested_owner();
        }
        return Some(member_class_names(declaration.fq_name_id()));
    };
    let own = provenance_own_segment(declaration, provenance)?;
    let mut qualified = match provenance.lexical_owner {
        Some(IrLocalClassOwner::Class(owner)) => source_class_names(ir, owner)?.qualified,
        Some(IrLocalClassOwner::External(owner)) => member_class_names(owner).qualified,
        // Boundary conversion: the package path is spelled with `/` in the name tree.
        None => provenance.source.package().render().replace('/', "."),
    };
    if !qualified.is_empty() {
        qualified.push('.');
    }
    qualified.push_str(own);
    Some(ClassNames {
        qualified,
        simple: own.to_string(),
    })
}

/// The own segment the naming provenance of `declaration` records: [`ANONYMOUS_OBJECT_NAME`] for an
/// anonymous object, otherwise its last source segment. `None` for a classifier an ordinal numbers
/// instead of a source name.
fn provenance_own_segment<'a>(
    declaration: &IrClass,
    provenance: &'a IrLocalClassNameProvenance,
) -> Option<&'a str> {
    if declaration.is_anonymous_object {
        Some(ANONYMOUS_OBJECT_NAME)
    } else if provenance.ordinal.is_none() {
        provenance.segments.last().map(String::as_str)
    } else {
        None
    }
}

/// The names of a local classifier with no source provenance: its container's qualified name,
/// then its own name.
fn site_class_names(ir: &IrFile, site: &IrSiteClassName) -> Option<ClassNames> {
    let mut qualified = site_container_name(ir, site.container)?;
    if !qualified.is_empty() {
        qualified.push('.');
    }
    qualified.push_str(&site.name);
    Some(ClassNames {
        qualified,
        simple: site.name.to_string(),
    })
}

/// The qualified name of the declaration container `container`, which prefixes the names of the
/// classes Kotlin places in it; empty for the root package. `None` for a local container Kotlin
/// does not name from source.
pub fn site_container_name(ir: &IrFile, container: IrSiteClassContainer) -> Option<String> {
    Some(match container {
        // Boundary conversion: the package path is spelled with `/` in the name tree.
        IrSiteClassContainer::Package(package) => package.render().replace('/', "."),
        IrSiteClassContainer::Classifier(owner) => member_class_names(owner).qualified,
        IrSiteClassContainer::Class(owner) => source_class_names(ir, owner)?.qualified,
    })
}

/// What Kotlin reflection names one classifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflectionNames {
    /// The dotted package the classifier is declared in, empty for the root package.
    pub package: String,
    /// `simpleName`: absent for an anonymous object.
    pub simple: Option<String>,
    /// `qualifiedName`: absent for a local class and an anonymous object.
    pub qualified: Option<String>,
}

impl ReflectionNames {
    /// What kind of declaration the names describe.
    pub fn kind(&self) -> ReflectionNameKind {
        match (&self.qualified, &self.simple) {
            (Some(_), _) => ReflectionNameKind::Member,
            (None, Some(_)) => ReflectionNameKind::Local,
            (None, None) => ReflectionNameKind::Anonymous,
        }
    }
}

/// Which names a classifier publishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReflectionNameKind {
    /// A top-level or nested classifier: both names.
    Member,
    /// A local class: a simple name only.
    Local,
    /// An anonymous object, or a classifier the compiler generated: neither.
    Anonymous,
}

/// The reflection names of the class `class` that `ir` declares.
pub fn declared_class(ir: &IrFile, class: ClassId) -> ReflectionNames {
    let declaration = &ir.classes[class as usize];
    let mut outer = declaration.fq_name;
    while let Some(owner) = outer.nested_owner() {
        outer = owner;
    }
    // Boundary conversion: the package path is spelled with `/` in the name tree.
    let package = outer.package().replace('/', ".");
    if declaration.is_anonymous_object || !declaration.is_source_declared {
        return ReflectionNames {
            package,
            simple: None,
            qualified: None,
        };
    }
    // A local class's simple name is the own segment its declaration recorded, as in its source
    // names, even inside a scope Kotlin gives no qualified name, such as an enum entry body. One
    // that recorded none has no name, never one spelled from its physical identity.
    if declaration.is_local_class {
        let simple = match &declaration.site_name {
            Some(site) => Some(site.name.to_string()),
            None => ir
                .local_class_name_provenance
                .get(&class)
                .and_then(|provenance| provenance_own_segment(declaration, provenance))
                .map(str::to_owned),
        };
        return ReflectionNames {
            package,
            simple,
            qualified: None,
        };
    }
    // A dependency's file-private classifier keeps its declared name, which its naming provenance
    // records; its physical identity is a synthetic local one.
    if let Some(provenance) = ir.local_class_name_provenance.get(&class) {
        let names = source_class_names(ir, class);
        return ReflectionNames {
            // Boundary conversion: the package path is spelled with `/` in the name tree.
            package: provenance.source.package().render().replace('/', "."),
            simple: names.as_ref().map(|names| names.simple.clone()),
            qualified: names.map(|names| names.qualified),
        };
    }
    let ClassNames { qualified, simple } = member_class_names(declaration.fq_name);
    ReflectionNames {
        package,
        simple: Some(simple),
        qualified: Some(qualified),
    }
}

/// The reflection names of a non-local classifier from the declaration name its provider
/// published, or `None` when the provider published none for it or for one of its lexical owners.
pub fn published_classifier(
    classifiers: &dyn BackendClassifierSource,
    classifier: TypeName,
) -> Option<ReflectionNames> {
    let mut segments = Vec::new();
    let mut current = classifier;
    // Each step leaves a classifier for its lexical owner; a chain longer than any real nesting
    // is a cycle in the published facts.
    for _ in 0..64 {
        let declaration = classifiers
            .classifier_declaration_name(ClassifierDeclarationKey::Ordinary(current))
            .flatten()?;
        match declaration {
            ClassifierDeclarationName::TopLevel { package, name } => {
                segments.push(name.to_string());
                segments.reverse();
                // Boundary conversion: the names are emitted text, not a lookup key.
                let package = package.render().replace('/', ".");
                let simple = segments.last().cloned();
                let path = segments.join(".");
                let qualified = if package.is_empty() {
                    path
                } else {
                    format!("{package}.{path}")
                };
                return Some(ReflectionNames {
                    package,
                    simple,
                    qualified: Some(qualified),
                });
            }
            ClassifierDeclarationName::Nested { owner, name } => {
                segments.push(name.to_string());
                current = owner;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
