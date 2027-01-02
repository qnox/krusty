//! kotlinc's containing-declaration rule for modifiers (`WRONG_MODIFIER_CONTAINING_DECLARATION`).
//!
//! Some modifiers are applicable only inside some kinds of declaration: `protected` needs a class
//! that can be subclassed or a companion, `inner` needs a class an instance can be nested in, and
//! so on. kotlinc's `FirModifierChecker.checkParent` describes the containing declaration by a
//! list of targets (`KotlinTarget.classActualTargets`, or the file) and reports a modifier when
//! none of those targets is in that modifier's set (`possibleParentTargetPredicateMap`). The
//! report sits on the keyword and names the container's first target. The checks read the
//! modifier list as written, which the parser keeps in [`File::declaration_prefixes`].
//!
//! kotlinc runs the target rule first and skips this one when the declaration itself cannot carry
//! the modifier, so each modifier is checked here only on declarations it applies to.

use super::modifier_pairs;
use super::modifier_targets::{Storage, Target};
use crate::ast::{ClassDecl, ClassKind, Decl, DeclId, File, ModifierKeyword, PropDecl};
use crate::diag::names;
use crate::diag::{DiagSink, DiagnosticName, Span};
use crate::features::LangFeatures;
use crate::fx_hash::HashMap;

/// A `KotlinTarget` a containing declaration presents to the rule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ParentTarget {
    ClassOnly,
    LocalClass,
    AnnotationClass,
    Interface,
    InterfaceCompanionBlock,
    EnumClass,
    EnumEntry,
    Object,
    StandaloneObject,
    CompanionObject,
    File,
}

/// A containing declaration's target list (`KotlinTarget.*_LIST`): the first target names it in
/// the diagnostic. Every classifier list also holds `CLASS`, and an enum entry's `PROPERTY` and
/// `FIELD`; no modifier's set names those, so they are left out.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Container {
    targets: &'static [ParentTarget],
    description: &'static str,
}

const CLASS: Container = Container {
    targets: &[ParentTarget::ClassOnly],
    description: "class",
};
const LOCAL_CLASS: Container = Container {
    targets: &[ParentTarget::LocalClass],
    description: "local class",
};
const ANNOTATION_CLASS: Container = Container {
    targets: &[ParentTarget::AnnotationClass],
    description: "annotation class",
};
const INTERFACE: Container = Container {
    targets: &[ParentTarget::Interface],
    description: "interface",
};
const INTERFACE_COMPANION_BLOCK: Container = Container {
    targets: &[
        ParentTarget::Interface,
        ParentTarget::InterfaceCompanionBlock,
    ],
    description: "interface",
};
const ENUM_CLASS: Container = Container {
    targets: &[ParentTarget::EnumClass],
    description: "enum class",
};
const ENUM_ENTRY: Container = Container {
    targets: &[ParentTarget::EnumEntry],
    description: "enum entry",
};
const STANDALONE_OBJECT: Container = Container {
    targets: &[ParentTarget::StandaloneObject, ParentTarget::Object],
    description: "standalone object",
};
const COMPANION_OBJECT: Container = Container {
    targets: &[ParentTarget::CompanionObject, ParentTarget::Object],
    description: "companion object",
};
const FILE: Container = Container {
    targets: &[ParentTarget::File],
    description: "file",
};

/// The containing targets that admit `modifier`, or `None` when the rule does not constrain it.
/// An object literal's members see the local-class list, so `OBJECT_LITERAL` never matches here.
/// A top-level `companion` (`CompanionBlocksAndExtensions`) is the parser's to accept or reject.
fn admitted(modifier: ModifierKeyword) -> Option<&'static [ParentTarget]> {
    use ParentTarget::*;
    Some(match modifier {
        ModifierKeyword::Inner => &[ClassOnly, LocalClass, EnumClass, EnumEntry],
        ModifierKeyword::Override => &[
            ClassOnly, LocalClass, Object, Interface, EnumClass, EnumEntry,
        ],
        ModifierKeyword::Protected => &[ClassOnly, LocalClass, EnumClass, CompanionObject],
        ModifierKeyword::Internal => &[
            ClassOnly,
            LocalClass,
            Object,
            EnumClass,
            EnumEntry,
            File,
            InterfaceCompanionBlock,
        ],
        ModifierKeyword::Private => &[
            ClassOnly, LocalClass, Object, Interface, EnumClass, EnumEntry, File,
        ],
        ModifierKeyword::Companion => &[ClassOnly, Interface, EnumClass, AnnotationClass, File],
        ModifierKeyword::Final => &[
            ClassOnly,
            LocalClass,
            Object,
            EnumClass,
            EnumEntry,
            AnnotationClass,
            File,
        ],
        _ => return None,
    })
}

/// Each `companion object` with the class that declares it.
type Companions = HashMap<DeclId, DeclId>;

/// Report each modifier written inside a declaration kind that does not admit it, in source order.
pub(super) fn check(file: &File, features: &LangFeatures, diagnostics: &mut DiagSink) {
    let mut findings = Findings {
        file,
        full_value_classes: features.has("FullValueClasses"),
        reports: Vec::new(),
    };
    let companions = file.companion_object_owners();
    for &id in &file.decls {
        match file.decl(id) {
            Decl::Class(class) => {
                if let Some(container) = classifier_container(file, &companions, id) {
                    let own = classifier_target(file, &companions, id, class, container);
                    findings.declaration(class.name_span, container, |_| own);
                }
                findings.members(class, container_of(file, &companions, id, class));
            }
            Decl::Fun(function)
                if !function.is_companion_block_member() && is_top_level(file, id) =>
            {
                findings.declaration(function.span, FILE, |_| Target::TopLevelFunction)
            }
            Decl::Property(property)
                if !property.is_companion_block_member && is_top_level(file, id) =>
            {
                findings.declaration(property.span, FILE, |written| Target::TopLevelProperty {
                    storage: storage(property, written),
                    mutable: property.is_var,
                });
                findings.accessors(property, FILE);
            }
            _ => {}
        }
    }
    findings.reports.sort_by_key(|(span, ..)| span.lo);
    for (span, name, message) in findings.reports {
        diagnostics.error_named(span, name, message);
    }
}

fn is_top_level(file: &File, id: DeclId) -> bool {
    !file.is_local_declaration(id)
}

/// The declaration containing classifier `id`, when the parser records it: the file, the
/// classifier whose body declares it, the enum entry whose body does, or the local class whose body
/// does. An object literal has no container to check.
fn classifier_container(file: &File, companions: &Companions, id: DeclId) -> Option<Container> {
    // A local class's companion has no hoisted owner; the class's own edge names it.
    let owner = companions.get(&id).copied();
    if let Some(owner) = owner.or_else(|| file.hoisted_classifier_owner(id)) {
        let Decl::Class(class) = file.decl(owner) else {
            return None;
        };
        return Some(container_of(file, companions, owner, class));
    }
    if file.enum_entry_nested_classifier_owners.contains_key(&id) {
        return Some(ENUM_ENTRY);
    }
    let in_local_class = file
        .local_class_nested
        .values()
        .any(|nested| nested.contains(&id));
    if in_local_class && !file.is_anonymous_object_class(id) {
        return Some(LOCAL_CLASS);
    }
    let top_level = !file.hoisted_classifier_source_names.contains_key(&id)
        && !file.is_local_declaration(id)
        && !file.local_class_enclosing_declarations.contains_key(&id)
        && !file.is_anonymous_object_class(id);
    top_level.then_some(FILE)
}

/// The target list classifier `id` presents to its own members (`classActualTargets`).
fn container_of(file: &File, companions: &Companions, id: DeclId, class: &ClassDecl) -> Container {
    use crate::ast::ClassKind;
    let local = file.local_class_enclosing_declarations.contains_key(&id)
        || file
            .local_class_nested
            .values()
            .any(|nested| nested.contains(&id));
    if file.is_anonymous_object_class(id) {
        return LOCAL_CLASS;
    }
    match class.kind {
        ClassKind::Annotation => ANNOTATION_CLASS,
        ClassKind::Interface => INTERFACE,
        ClassKind::Enum if local => LOCAL_CLASS,
        ClassKind::Enum => ENUM_CLASS,
        ClassKind::Class if class.is_singleton() => {
            if companions.contains_key(&id) {
                COMPANION_OBJECT
            } else {
                STANDALONE_OBJECT
            }
        }
        ClassKind::Class if local && class.inner_of.is_none() => LOCAL_CLASS,
        ClassKind::Class => CLASS,
    }
}

/// How `property` stores its value, as kotlinc's target description spells it. A delegate wins,
/// and a property written `abstract` or `expect` has no backing field whatever its initializer says.
fn storage(property: &PropDecl, written: &[(ModifierKeyword, Span)]) -> Storage {
    if property.delegate.is_some() {
        Storage::Delegate
    } else if written.iter().any(|(modifier, _)| {
        matches!(
            modifier,
            ModifierKeyword::Abstract | ModifierKeyword::Expect
        )
    }) || !crate::ast::has_backing_field(property)
    {
        Storage::Absent
    } else {
        Storage::BackingField
    }
}

/// The target classifier `id` presents to the own-target rule, inside `container`.
fn classifier_target(
    file: &File,
    companions: &Companions,
    id: DeclId,
    class: &ClassDecl,
    container: Container,
) -> Target {
    let nested = container != FILE;
    match container_of(file, companions, id, class) {
        own if own == ANNOTATION_CLASS => Target::AnnotationClass { nested },
        own if own == INTERFACE => Target::Interface { nested },
        own if own == ENUM_CLASS => Target::EnumClass { nested },
        own if own == COMPANION_OBJECT => Target::CompanionObject,
        own if own == STANDALONE_OBJECT => Target::StandaloneObject { nested },
        _ => {
            debug_assert!(class.kind == ClassKind::Class || class.kind == ClassKind::Enum);
            Target::Class { nested }
        }
    }
}

struct Findings<'f> {
    file: &'f File,
    /// `FullValueClasses` lets an object be a value object.
    full_value_classes: bool,
    reports: Vec<(Span, DiagnosticName, String)>,
}

impl Findings<'_> {
    /// Check the modifier list found at `anchor`, a token offset that keys it, for the declaration
    /// `target` builds from the written modifiers, inside `container`. A modifier the declaration
    /// cannot carry is wrong for its target; one it carries is checked against the container.
    fn declaration(
        &mut self,
        anchor: Span,
        container: Container,
        target: impl FnOnce(&[(ModifierKeyword, Span)]) -> Target,
    ) {
        let prefixes = &self.file.declaration_prefixes;
        let Some(prefix) = prefixes.at(anchor.lo) else {
            return;
        };
        let first_report = self.reports.len();
        let written = prefixes.keywords(prefix);
        let target = target(written);
        for &(modifier, span) in written {
            if let Some(description) = target.rejection(modifier, self.full_value_classes) {
                self.reports.push((
                    span,
                    names::WRONG_MODIFIER_TARGET,
                    format!(
                        "Modifier '{}' is not applicable to '{description}'.",
                        modifier.keyword()
                    ),
                ));
                continue;
            }
            let Some(admitted) = admitted(modifier) else {
                continue;
            };
            if container
                .targets
                .iter()
                .any(|container_target| admitted.contains(container_target))
            {
                continue;
            }
            self.reports.push((
                span,
                names::WRONG_MODIFIER_CONTAINING_DECLARATION,
                format!(
                    "Modifier '{}' is not applicable inside '{}'.",
                    modifier.keyword(),
                    container.description
                ),
            ));
        }
        let reported: Vec<Span> = self.reports[first_report..]
            .iter()
            .map(|(span, ..)| *span)
            .collect();
        let declared = modifier_pairs::Declared {
            classifier: target.is_classifier(),
        };
        let pairs =
            modifier_pairs::reports(written, &reported, declared, self.file.language.reference);
        self.reports.extend(pairs);
    }

    fn member_property(&mut self, property: &PropDecl, container: Container) {
        self.declaration(property.span, container, |written| Target::MemberProperty {
            storage: storage(property, written),
            mutable: property.is_var,
        });
        self.accessors(property, container);
    }

    /// The modifier lists of a property's getter and setter, keyed by their `get`/`set` keyword.
    fn accessors(&mut self, property: &PropDecl, container: Container) {
        if let Some(getter) = property.getter_span {
            self.declaration(getter, container, |_| Target::PropertyGetter);
        }
        if let Some(setter) = &property.setter {
            self.declaration(setter.span, container, |_| Target::PropertySetter);
        }
        if let Some(field) = &property.explicit_backing_field {
            self.declaration(field.keyword, container, |_| Target::BackingField);
        }
    }

    fn members(&mut self, class: &ClassDecl, container: Container) {
        for parameter in class.props.iter().filter(|parameter| parameter.is_property) {
            self.declaration(parameter.declaration_span, container, |_| {
                Target::ConstructorProperty {
                    mutable: parameter.is_var,
                }
            });
        }
        for function in &class.methods {
            self.declaration(function.span, container, |_| Target::MemberFunction);
        }
        for property in &class.body_props {
            self.member_property(property, container);
        }
        // Hoisted companion block members retain their lexical classifier. Later releases also
        // admit internal members in an interface's block, while ordinary interface members still
        // use the interface's own targets.
        let block_container =
            if class.kind == crate::ast::ClassKind::Interface
                && !self.file.language.reference.has(
                    crate::kotlin_version::Quirk::InternalInterfaceCompanionBlockMemberIsRejected,
                )
            {
                INTERFACE_COMPANION_BLOCK
            } else {
                container
            };
        for member in &class.companion_block_members {
            match self.file.decl(member.declaration) {
                Decl::Fun(function) => {
                    self.declaration(function.span, block_container, |_| Target::MemberFunction)
                }
                Decl::Property(property) => self.member_property(property, block_container),
                _ => {}
            }
        }
        for constructor in &class.secondary_ctors {
            self.declaration(constructor.span, container, |_| Target::Constructor);
        }
        for entry in &class.enum_entries {
            for function in self.file.enum_entry_methods(entry) {
                self.declaration(function.span, ENUM_ENTRY, |_| Target::MemberFunction);
            }
            for property in self.file.enum_entry_properties(entry) {
                self.member_property(property, ENUM_ENTRY);
            }
        }
    }
}
