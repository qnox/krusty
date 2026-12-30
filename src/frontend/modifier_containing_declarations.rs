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
use crate::ast::{ClassDecl, Decl, DeclId, File, ModifierKeyword};
use crate::diag::names;
use crate::diag::{DiagSink, DiagnosticName, Span};
use crate::fx_hash::HashMap;

/// A `KotlinTarget` a containing declaration presents to the rule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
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
#[derive(Clone, Copy)]
struct Container {
    targets: &'static [Target],
    description: &'static str,
}

const CLASS: Container = Container {
    targets: &[Target::ClassOnly],
    description: "class",
};
const LOCAL_CLASS: Container = Container {
    targets: &[Target::LocalClass],
    description: "local class",
};
const ANNOTATION_CLASS: Container = Container {
    targets: &[Target::AnnotationClass],
    description: "annotation class",
};
const INTERFACE: Container = Container {
    targets: &[Target::Interface],
    description: "interface",
};
const INTERFACE_COMPANION_BLOCK: Container = Container {
    targets: &[Target::Interface, Target::InterfaceCompanionBlock],
    description: "interface",
};
const ENUM_CLASS: Container = Container {
    targets: &[Target::EnumClass],
    description: "enum class",
};
const ENUM_ENTRY: Container = Container {
    targets: &[Target::EnumEntry],
    description: "enum entry",
};
const STANDALONE_OBJECT: Container = Container {
    targets: &[Target::StandaloneObject, Target::Object],
    description: "standalone object",
};
const COMPANION_OBJECT: Container = Container {
    targets: &[Target::CompanionObject, Target::Object],
    description: "companion object",
};
const FILE: Container = Container {
    targets: &[Target::File],
    description: "file",
};

/// The containing targets that admit `modifier`, or `None` when the rule does not constrain it.
/// An object literal's members see the local-class list, so `OBJECT_LITERAL` never matches here.
/// A top-level `companion` (`CompanionBlocksAndExtensions`) is the parser's to accept or reject.
fn admitted(modifier: ModifierKeyword) -> Option<&'static [Target]> {
    use Target::*;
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

/// What a declaration is, for the modifiers kotlinc's target rule lets it carry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Declaration {
    Callable,
    /// A function or property declared in the file, which `description` names the way kotlinc's
    /// target rule does. A modifier it cannot carry is `WRONG_MODIFIER_TARGET`, not a wrong
    /// container.
    TopLevelCallable {
        description: &'static str,
    },
    Constructor,
    Class,
    OtherClassifier,
    Singleton,
}

impl Declaration {
    fn carries(self, modifier: ModifierKeyword) -> bool {
        match modifier {
            ModifierKeyword::Private | ModifierKeyword::Internal | ModifierKeyword::Protected => {
                true
            }
            ModifierKeyword::Override => self.is_callable(),
            ModifierKeyword::Final => self.is_callable() || self == Declaration::Class,
            ModifierKeyword::Inner => self == Declaration::Class,
            ModifierKeyword::Companion => self == Declaration::Singleton,
            _ => false,
        }
    }

    fn is_callable(self) -> bool {
        matches!(
            self,
            Declaration::Callable | Declaration::TopLevelCallable { .. }
        )
    }

    fn of_classifier(class: &ClassDecl) -> Declaration {
        if class.is_singleton() {
            Declaration::Singleton
        } else if class.kind == crate::ast::ClassKind::Class {
            Declaration::Class
        } else {
            Declaration::OtherClassifier
        }
    }
}

/// Each `companion object` with the class that declares it.
type Companions = HashMap<DeclId, DeclId>;

/// Report each modifier written inside a declaration kind that does not admit it, in source order.
pub(super) fn check(file: &File, diagnostics: &mut DiagSink) {
    let mut findings = Findings {
        file,
        reports: Vec::new(),
    };
    let companions = file.companion_object_owners();
    for &id in &file.decls {
        match file.decl(id) {
            Decl::Class(class) => {
                if let Some(container) = classifier_container(file, &companions, id) {
                    findings.declaration(
                        class.name_span,
                        Declaration::of_classifier(class),
                        container,
                    );
                }
                findings.members(class, container_of(file, &companions, id, class));
            }
            Decl::Fun(function)
                if !function.is_companion_block_member() && is_top_level(file, id) =>
            {
                findings.declaration(
                    function.span,
                    Declaration::TopLevelCallable {
                        description: "top level function",
                    },
                    FILE,
                )
            }
            Decl::Property(property)
                if !property.is_companion_block_member && is_top_level(file, id) =>
            {
                findings.declaration(
                    property.span,
                    Declaration::TopLevelCallable {
                        description: top_level_property_description(property),
                    },
                    FILE,
                )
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
/// classifier whose body declares it, or the enum entry whose body does. A classifier nested in a
/// local class or an object literal has no recorded owner and is not checked here.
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

/// kotlinc's `KotlinTarget` description of a top-level property by its storage.
fn top_level_property_description(property: &crate::ast::PropDecl) -> &'static str {
    if crate::ast::has_backing_field(property) {
        "top level property with backing field"
    } else if property.delegate.is_some() {
        "top level property with delegate"
    } else {
        "top level property without backing field or delegate"
    }
}

struct Findings<'f> {
    file: &'f File,
    reports: Vec<(Span, DiagnosticName, String)>,
}

impl Findings<'_> {
    /// Check the modifier list found at `anchor`, a token offset that keys it, for a declaration
    /// of kind `declaration` inside `container`.
    fn declaration(&mut self, anchor: Span, declaration: Declaration, container: Container) {
        let prefixes = &self.file.declaration_prefixes;
        let Some(prefix) = prefixes.at(anchor.lo) else {
            return;
        };
        let first_report = self.reports.len();
        let written = prefixes.keywords(prefix);
        for &(modifier, span) in written {
            let Some(admitted) = admitted(modifier) else {
                continue;
            };
            if !declaration.carries(modifier)
                || container
                    .targets
                    .iter()
                    .any(|target| admitted.contains(target))
            {
                continue;
            }
            self.reports.push(match declaration {
                Declaration::TopLevelCallable { description } => (
                    span,
                    names::WRONG_MODIFIER_TARGET,
                    format!(
                        "Modifier '{}' is not applicable to '{description}'.",
                        modifier.keyword()
                    ),
                ),
                _ => (
                    span,
                    names::WRONG_MODIFIER_CONTAINING_DECLARATION,
                    format!(
                        "Modifier '{}' is not applicable inside '{}'.",
                        modifier.keyword(),
                        container.description
                    ),
                ),
            });
        }
        let reported: Vec<Span> = self.reports[first_report..]
            .iter()
            .map(|(span, ..)| *span)
            .collect();
        let declared = modifier_pairs::Declared {
            classifier: matches!(
                declaration,
                Declaration::Class | Declaration::OtherClassifier | Declaration::Singleton
            ),
        };
        let pairs =
            modifier_pairs::reports(written, &reported, declared, self.file.language.reference);
        self.reports.extend(pairs);
    }

    fn members(&mut self, class: &ClassDecl, container: Container) {
        for parameter in class.props.iter().filter(|parameter| parameter.is_property) {
            self.declaration(parameter.declaration_span, Declaration::Callable, container);
        }
        for function in &class.methods {
            self.declaration(function.span, Declaration::Callable, container);
        }
        for property in &class.body_props {
            self.declaration(property.span, Declaration::Callable, container);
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
            let anchor = match self.file.decl(member.declaration) {
                Decl::Fun(function) => function.span,
                Decl::Property(property) => property.span,
                _ => continue,
            };
            self.declaration(anchor, Declaration::Callable, block_container);
        }
        for constructor in &class.secondary_ctors {
            self.declaration(constructor.span, Declaration::Constructor, container);
        }
        for entry in &class.enum_entries {
            for function in &entry.methods {
                self.declaration(function.span, Declaration::Callable, ENUM_ENTRY);
            }
            for property in &entry.props {
                self.declaration(property.span, Declaration::Callable, ENUM_ENTRY);
            }
        }
    }
}
