//! An `actual` declaration with no `expect` to actualize.
//!
//! `actual` is a promise that some `expect` header exists to be filled; with nothing to fill it,
//! the modifier is meaningless and Kotlin rejects the declaration. The message names the
//! declaration the way the reference compiler's declaration renderer does, so the rendering — not
//! the check — is the substance of this module.
//!
//! The rendering is a HYBRID by necessity, and the split is where each side is authoritative.
//! Source syntax owns what the declaration WROTE: its kind, name, parameter names, and which
//! parameters carry `vararg` or a default. Resolution owns every TYPE, because the reference
//! compiler renders resolved types: an inferred return (`actual fun f() = 1` → `Int`) and an
//! expanded typealias have no written form to copy.
//!
//! The two halves are also read at different TIMES, which is why the syntactic half is copied into
//! [`UnmatchedActual`] rather than looked up later. Which `actual` actualizes nothing is a
//! question about the whole source set, answerable only while every file's syntax is live; the
//! resolved types it renders are not published until Pass-1 signature finalization, by which point
//! the parser arenas may already be released.
//!
//! Every shape is measured against the reference compiler, and
//! `tests/no_expect_for_actual_e2e.rs` compares krusty's message with kotlinc's on the same source
//! rather than with a transcription.
//!
//! Whether an `actual` actualized anything is decided by ACTUALIZATION'S OWN pairing, read by the
//! declaration's stable identity and by nothing else. There is no second authority: a name/arity
//! key differs on a receiver's spelling exactly where actualization follows an `actual typealias`,
//! so consulting it reported pairs that had matched. Nothing is passed over in silence either — a
//! declaration this check can find no identity or no rendering for reports an internal error at
//! its own name, because a declaration the source wrote disappearing is the failure mode a
//! diagnostic pass cannot have.
//!
//! A classifier's `actual` MEMBERS are a question of their own — a member actualizes by its own
//! identity, and the syntax it is found in is not the syntax the classifier itself is found in —
//! and they live in [`members`].

mod ambiguous;
mod ir_incompatibility;
pub(super) use ambiguous::{report as report_ambiguous_actuals, ModuleNames};
pub(super) use ir_incompatibility::{
    report_incompatible_classifiers, report_ir_unactualized_members, report_mismatched_callables,
    report_weak_incompatibilities,
};
mod candidates;
mod expected;
mod members;
mod resolved;

use crate::ast::{Decl, File};
use crate::diag::{DiagSink, Span};
use crate::resolve::{Signature, SymbolTable};
use crate::types::{Ty, Visibility};
use members::{actual_members, report_members, Member};
use resolved::{Resolved, ResolvedDeclarations};

/// What actualization recorded about counterparts that did not pair, and the text each of them is
/// listed with. The report reads all of it together, beneath whichever declaration it is about.
pub(in crate::frontend) struct Counterparts<'a> {
    /// `actual` members rejected only for naming their type parameters differently, each with the
    /// `expect` member it disagrees with.
    pub(in crate::frontend) incompatible_members:
        &'a crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::DeclarationId>,
    /// Every rejected comparison of a same-keyed `actual` with an `expect` declaration.
    pub(in crate::frontend) rejected: &'a [crate::fir::IncompatibleActual],
    /// Each declaration a listing can name, as the source wrote it.
    pub(in crate::frontend) written: &'a crate::fx_hash::HashMap<crate::fir::DeclarationId, String>,
    /// The members of `written` whose result type is inferred, so that their text stops at the
    /// colon.
    pub(in crate::frontend) inferred_returns:
        &'a crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    /// Each `expect` member as the declaration renderer shows it.
    pub(in crate::frontend) expect_members:
        &'a crate::fx_hash::HashMap<crate::fir::DeclarationId, String>,
    /// Each `expect` classifier's own name and shape, for an incompatibility with its `actual`.
    pub(in crate::frontend) expect_classifiers:
        &'a crate::fx_hash::HashMap<crate::fir::DeclarationId, ExpectClassifier>,
    /// Each paired `actual` that differs from its `expect` in a way checked after pairing.
    pub(in crate::frontend) weak_incompatibilities:
        &'a crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::WeakIncompatibilities>,
    /// Each non-`actual` `override` member of an `actual` classifier that differs from an
    /// inherited `expect` member from a supertype of its `expect` classifier.
    pub(in crate::frontend) inherited_weak_incompatibilities:
        &'a crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::WeakIncompatibilities>,
    /// Non-`actual` `override` members of an `actual` classifier that disagree with an inherited
    /// `expect` member only in the names of their type parameters.
    pub(in crate::frontend) inherited_incompatible_members:
        &'a crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::DeclarationId>,
    /// The type-parameter list and supertypes of each incompatible `expect` classifier.
    pub(in crate::frontend) expect_headers: &'a crate::fx_hash::HashMap<
        crate::fir::DeclarationId,
        crate::fir::header::actualization::RenderedClassifierHeader,
    >,
}

/// The syntactic half of an `expect` classifier's rendering. Its resolved half is the classifier's
/// own record, looked up by identity.
pub(in crate::frontend) struct ExpectClassifier {
    name: String,
    visibility: Visibility,
    shape: ClassifierShape,
}

/// Every `expect` classifier of the source set, read while its syntax is live.
pub(in crate::frontend) fn expect_classifiers(
    files: &[File],
    headers: &crate::fir::StreamedHeaderModule,
) -> crate::fx_hash::HashMap<crate::fir::DeclarationId, ExpectClassifier> {
    let mut classifiers = crate::fx_hash::HashMap::default();
    for (index, file) in files.iter().enumerate() {
        let identities =
            headers.source_declarations(crate::fir::SourceFileId::from_raw(index as u32));
        let companions = file
            .decls
            .iter()
            .filter_map(|&owner| match file.decl(owner) {
                Decl::Class(class) => class.companion,
                Decl::Fun(_) | Decl::Property(_) => None,
            })
            .collect::<crate::fx_hash::HashSet<_>>();
        for expectation in &file.expect_decls {
            let Decl::Class(class) = file.decl(expectation.declaration) else {
                continue;
            };
            let Some(stable) = file
                .decls
                .iter()
                .position(|declaration| *declaration == expectation.declaration)
                .and_then(|slot| identities.get(slot).copied())
            else {
                continue;
            };
            classifiers.insert(
                stable,
                ExpectClassifier {
                    name: simple_name(&class.name).to_string(),
                    visibility: class.visibility,
                    shape: ClassifierShape::of(
                        class,
                        companions.contains(&expectation.declaration),
                    ),
                },
            );
        }
    }
    classifiers
}

/// One top-level `actual` declaration that actualizes nothing: where its diagnostic is reported —
/// the declaration's NAME, which is where the reference compiler points — plus the syntactic half
/// of its rendering.
pub(super) struct UnmatchedActual {
    file: u32,
    name: Span,
    /// The declaration's stable identity, taken at the same moment its name and its syntactic
    /// half are: the inventory's positional record of what it interned each parsed declaration
    /// as, for a file declaration, and the inventory's own exact anchor for an `actual typealias`,
    /// which rides a list of its own.
    ///
    /// Identity and coordinate travel together from here on. Recovering the identity later from
    /// `(file, range)` made a range an identity, and a range is not one: a constructor property
    /// and its class share one, and a map keyed by range can only answer with whichever of them
    /// it met first.
    declaration: Option<crate::fir::DeclarationId>,
    /// The declaration's own source range, used only to restore source ORDER across the two lists
    /// a file keeps its `actual`s in.
    anchor: Span,
    target: Target,
}

enum Target {
    Function {
        name: String,
        /// Context-parameter names in declaration order. They occupy the LEADING slots of the
        /// resolved parameter list, which is where their types come from; only the names are the
        /// declaration's own.
        context_parameters: Vec<String>,
        /// Value-parameter names in declaration order, excluding the extension receiver.
        parameters: Vec<String>,
        type_parameters: Vec<String>,
        /// The modifier words between `actual` and `fun`, already in the reference compiler's
        /// order — they are what the declaration WROTE, so syntax owns them.
        modifiers: String,
    },
    Property {
        name: String,
        /// `const ` / `lateinit `, between `actual` and `val`/`var`.
        modifiers: String,
    },
    Classifier {
        name: String,
        /// The syntactic half of a classifier's rendering: its kind, modality, and the modifier
        /// words that sit between `actual` and the kind keyword.
        shape: ClassifierShape,
        /// The classifier's own `actual` members, reported only when the classifier itself is —
        /// see [`report`].
        members: Vec<Member>,
    },
    TypeAlias {
        name: String,
        visibility: Visibility,
    },
}

/// Every `actual` in the source set — top-level and hoisted nested classifiers alike — with the
/// syntactic half of its rendering. Whether each one actualized anything is settled in [`report`],
/// from its stable declaration identity and nothing else.
/// Report every top-level implementation the source wrote WITHOUT `actual`.
///
/// A declaration sharing an `expect`'s package, kind, name, receiver and arity is the
/// implementation that header was written for. The reference compiler says so at the declaration's
/// own name and leaves the `expect` matched, rather than reporting the header as unfilled — the
/// coincidence is an error about the implementation, and treating it as a valid one instead let a
/// declaration that never claimed anything inherit the `expect`'s defaults in silence.
///
/// Reported while every file's syntax is still live, because the diagnostic points at the
/// declaration's NAME and the compact inventory records its whole range.
///
/// The declaration each identity came from is found through the inventory's own positional record
/// of what it interned — an identity-keyed lookup in both directions. Searching the files for a
/// declaration whose range matched would make a range an identity, and a class and its
/// constructor property share one.
pub(super) fn report_unmarked_implementations(
    unmarked: &[crate::fir::DeclarationId],
    files: &[File],
    headers: &crate::fir::StreamedHeaderModule,
    diags: &mut DiagSink,
) {
    if unmarked.is_empty() {
        return;
    }
    let slots = (0..files.len())
        .map(|index| {
            headers.source_declaration_slots(crate::fir::SourceFileId::from_raw(index as u32))
        })
        .collect::<Vec<_>>();
    for &declaration in unmarked {
        let Some(anchor) = headers.declarations.anchor(declaration) else {
            continue;
        };
        let file = anchor.source.raw();
        let Some(source) = files.get(file as usize) else {
            continue;
        };
        // A file declaration answers through the positional record.
        let declaration_slot = |declaration| {
            slots
                .get(file as usize)
                .and_then(|slots| slots.get(&declaration))
                .and_then(|slot| source.decls.get(*slot))
        };
        let name = if anchor.kind == crate::fir::DeclarationKind::Constructor {
            // A constructor has no name: kotlinc points at its signature, or at the whole
            // declaration of a secondary one.
            anchor
                .owner
                .and_then(declaration_slot)
                .and_then(|parsed| match source.decl(*parsed) {
                    Decl::Class(class) => match anchor.sibling {
                        0 => class.primary_constructor_signature_span,
                        sibling => class
                            .secondary_ctors
                            .get(sibling as usize - 1)
                            .map(|constructor| constructor.declaration_span),
                    },
                    _ => None,
                })
        } else if anchor.owner.is_some()
            && matches!(
                anchor.kind,
                crate::fir::DeclarationKind::Function | crate::fir::DeclarationKind::Property
            )
        {
            // A member is named at the name it wrote, found in its owner's own lists by the
            // position the inventory interned it at.
            anchor.owner.and_then(declaration_slot).and_then(|parsed| {
                match source.decl(*parsed) {
                    Decl::Class(class) => match anchor.kind {
                        crate::fir::DeclarationKind::Function => class
                            .methods
                            .get(anchor.sibling as usize)
                            .map(|function| function.name_span),
                        // A constructor property and a body property are interned under
                        // positions in lists of their own, so the range tells them apart.
                        _ => class
                            .props
                            .iter()
                            .find(|property| property.span == anchor.range)
                            .map(|property| property.span)
                            .or_else(|| {
                                class
                                    .body_props
                                    .iter()
                                    .find(|property| property.span == anchor.range)
                                    .map(|property| property.name_span)
                            }),
                    },
                    _ => None,
                }
            })
        } else {
            declaration_slot(declaration)
                .map(|parsed| match source.decl(*parsed) {
                    Decl::Fun(function) => function.name_span,
                    Decl::Property(property) => property.name_span,
                    Decl::Class(class) => class.name_span,
                })
                // A type ALIAS rides a list of its own, and the inventory interns it at its
                // position in that list.
                .or_else(|| {
                    (anchor.kind == crate::fir::DeclarationKind::TypeAlias)
                        .then(|| {
                            source
                                .type_alias_decls
                                .get(anchor.sibling as usize)
                                .map(|alias| alias.name_span)
                        })
                        .flatten()
                })
        };
        let Some(name) = name else {
            continue;
        };
        diags.set_file(file);
        diags.error_named(
            name,
            crate::diag::names::ACTUAL_MISSING,
            "Declaration must be marked with 'actual'.".to_string(),
        );
    }
}

/// Every `expect` classifier's members and top-level `expect` callable, rendered as the source
/// wrote them and keyed by the identity actualization pairs them under.
///
/// The check otherwise walks `actual` declarations only. A classifier that implements none of its
/// expectation's members has to name what it owes, and those are `expect` declarations — read here
/// from the same syntax, with the same identities, while that syntax is still live.
///
/// The second map's keys are the members whose text stops at the colon because their result is
/// inferred; a listing joins the resolved type to them.
pub(in crate::frontend) fn expected_members(
    files: &[File],
    headers: &crate::fir::StreamedHeaderModule,
) -> (
    crate::fx_hash::HashMap<crate::fir::DeclarationId, String>,
    crate::fx_hash::HashSet<crate::fir::DeclarationId>,
) {
    let mut expected = crate::fx_hash::HashMap::default();
    let mut inferred_returns = crate::fx_hash::HashSet::default();
    for (index, file) in files.iter().enumerate() {
        let source = crate::fir::SourceFileId::from_raw(index as u32);
        let identities = headers.source_declarations(source);
        let slots = file
            .decls
            .iter()
            .enumerate()
            .map(|(slot, declaration)| (*declaration, slot))
            .collect::<crate::fx_hash::HashMap<_, _>>();
        // The members an `actual` classifier wrote are what a rejected comparison lists as its
        // candidates, in the form they were written.
        for (slot, declaration) in file.decls.iter().enumerate() {
            let Decl::Class(class) = file.decl(*declaration) else {
                continue;
            };
            let Some(owner) = identities.get(slot).copied() else {
                continue;
            };
            let identity = |range, kind, sibling: usize| {
                headers.declaration_at(crate::fir::DeclarationAnchor {
                    source,
                    range,
                    owner: Some(owner),
                    kind,
                    sibling: u32::try_from(sibling).ok()?,
                })
            };
            let owner_name = simple_name(&class.name);
            if class.primary_ctor_annotations.is_some() && !class.is_interface() {
                // The reference compiler marks the primary constructor of an actual ANNOTATION
                // class `actual` and no other primary one; that is what was measured.
                let prefix = if class.kind == crate::ast::ClassKind::Annotation {
                    "actual "
                } else {
                    ""
                };
                if let Some(stable) =
                    identity(class.span, crate::fir::DeclarationKind::Constructor, 0)
                {
                    expected.insert(
                        stable,
                        expected::written_primary_constructor(class, prefix, owner_name),
                    );
                }
            }
            for (index, constructor) in class.secondary_ctors.iter().enumerate() {
                if let Some(stable) = identity(
                    constructor.span,
                    crate::fir::DeclarationKind::Constructor,
                    index + 1,
                ) {
                    expected.insert(
                        stable,
                        expected::written_secondary_constructor(
                            &constructor.params,
                            if constructor.is_actual { "actual " } else { "" },
                            owner_name,
                        ),
                    );
                }
            }
            // Every member of an implementing class can be a rejected candidate, one it inherited
            // from an ordinary class included, and is listed as it was written: `actual` only
            // where it wrote the modifier.
            for (sibling, function) in class.methods.iter().enumerate() {
                if let Some(stable) = identity(
                    function.span,
                    crate::fir::DeclarationKind::Function,
                    sibling,
                ) {
                    let keyword = if function.is_actual() { "actual" } else { "" };
                    expected.insert(stable, expected::written_function(function, keyword));
                    if expected::awaits_inferred_return(function) {
                        inferred_returns.insert(stable);
                    }
                }
            }
            for (sibling, property) in class.body_props.iter().enumerate() {
                if let (Some(stable), Some(rendered)) = (
                    identity(
                        property.span,
                        crate::fir::DeclarationKind::Property,
                        sibling,
                    ),
                    expected::written_property(
                        property,
                        if property.is_actual { "actual" } else { "" },
                    ),
                ) {
                    expected.insert(stable, rendered);
                }
            }
        }
        for expectation in &file.expect_decls {
            let Some(owner) = slots
                .get(&expectation.declaration)
                .and_then(|slot| identities.get(*slot).copied())
            else {
                continue;
            };
            // A top-level `expect` function or property is listed beneath the implementation
            // that was written for it and did not match.
            let class = match file.decl(expectation.declaration) {
                Decl::Class(class) => class,
                Decl::Fun(function) => {
                    expected.insert(owner, expected::written_function(function, "expect"));
                    continue;
                }
                Decl::Property(property) => {
                    if let Some(rendered) = expected::written_property(property, "expect") {
                        expected.insert(owner, rendered);
                    }
                    continue;
                }
            };
            // The inventory interns a member under its owner, its range, its kind and its position
            // in the list the classifier keeps it in — the same anchor the `actual` side is read
            // with, so the two name the same declaration.
            let identity = |range, kind, sibling: usize| {
                headers.declaration_at(crate::fir::DeclarationAnchor {
                    source,
                    range,
                    owner: Some(owner),
                    kind,
                    sibling: u32::try_from(sibling).ok()?,
                })
            };
            // Its constructors are owed too: the primary one when the header wrote one, and each
            // secondary, behind the `expect` modifier.
            let owner_name = simple_name(&class.name);
            if class.primary_ctor_annotations.is_some() && !class.is_interface() {
                if let Some(stable) =
                    identity(class.span, crate::fir::DeclarationKind::Constructor, 0)
                {
                    expected.insert(
                        stable,
                        expected::written_primary_constructor(class, "expect ", owner_name),
                    );
                }
            }
            for (index, constructor) in class.secondary_ctors.iter().enumerate() {
                if let Some(stable) = identity(
                    constructor.span,
                    crate::fir::DeclarationKind::Constructor,
                    index + 1,
                ) {
                    expected.insert(
                        stable,
                        expected::written_secondary_constructor(
                            &constructor.params,
                            "expect ",
                            owner_name,
                        ),
                    );
                }
            }
            // Methods and body properties are the whole of what an `expect` classifier can owe:
            // the reference compiler rejects a property parameter on an expected class's
            // constructor outright, so `class.props` is empty for any source that reached here.
            for (sibling, function) in class.methods.iter().enumerate() {
                if let Some(stable) = identity(
                    function.span,
                    crate::fir::DeclarationKind::Function,
                    sibling,
                ) {
                    expected.insert(stable, expected::written_function(function, "expect"));
                }
            }
            for (sibling, property) in class.body_props.iter().enumerate() {
                if let (Some(stable), Some(rendered)) = (
                    identity(
                        property.span,
                        crate::fir::DeclarationKind::Property,
                        sibling,
                    ),
                    expected::written_property(property, "expect"),
                ) {
                    expected.insert(stable, rendered);
                }
            }
        }
    }
    (expected, inferred_returns)
}

/// Every member of every `expect` classifier as the reference compiler's declaration renderer
/// shows it, keyed by the identity actualization pairs it under. An incompatibility between two
/// counterparts renders both sides; an `expect` subtree has no resolved signature, so its side is
/// the written declaration behind the visibility and modality slots the renderer adds.
pub(in crate::frontend) fn expect_members(
    files: &[File],
    headers: &crate::fir::StreamedHeaderModule,
) -> crate::fx_hash::HashMap<crate::fir::DeclarationId, String> {
    let mut rendered = crate::fx_hash::HashMap::default();
    for (index, file) in files.iter().enumerate() {
        let source = crate::fir::SourceFileId::from_raw(index as u32);
        let identities = headers.source_declarations(source);
        for expectation in &file.expect_decls {
            let Some(owner) = file
                .decls
                .iter()
                .position(|declaration| *declaration == expectation.declaration)
                .and_then(|slot| identities.get(slot).copied())
            else {
                continue;
            };
            match file.decl(expectation.declaration) {
                Decl::Class(_) => continue,
                // A top-level callable has no owner to take a modality from: it is `final`.
                Decl::Fun(function) => {
                    rendered.insert(
                        owner,
                        format!(
                            "{} final {}",
                            visibility(function.visibility),
                            expected::written_function(function, "expect"),
                        ),
                    );
                }
                Decl::Property(property) => {
                    if let Some(written) = expected::written_property(property, "expect") {
                        rendered.insert(
                            owner,
                            format!("{} final {written}", visibility(property.visibility)),
                        );
                    }
                }
            }
        }
        for (slot, &declaration) in file.decls.iter().enumerate() {
            let Decl::Class(class) = file.decl(declaration) else {
                continue;
            };
            let Some(owner) = identities.get(slot).copied() else {
                continue;
            };
            if headers
                .stub(owner)
                .is_some_and(|stub| stub.flags.has(crate::fir::DeclarationFlags::ACTUAL))
            {
                continue;
            }
            let keyword = if headers
                .stub(owner)
                .is_some_and(|stub| stub.flags.has(crate::fir::DeclarationFlags::EXPECT))
            {
                "expect"
            } else {
                ""
            };
            let interface =
                class.kind == crate::ast::ClassKind::Interface || class.is_fun_interface;
            let identity = |range, kind, sibling: usize| {
                headers.declaration_at(crate::fir::DeclarationAnchor {
                    source,
                    range,
                    owner: Some(owner),
                    kind,
                    sibling: u32::try_from(sibling).ok()?,
                })
            };
            for (sibling, function) in class.methods.iter().enumerate() {
                if let Some(stable) = identity(
                    function.span,
                    crate::fir::DeclarationKind::Function,
                    sibling,
                ) {
                    rendered.insert(
                        stable,
                        format!(
                            "{} {} {}",
                            visibility(function.visibility),
                            members::member_modality(
                                function.is_abstract(),
                                function.is_open(),
                                interface,
                                !matches!(function.body, crate::ast::FunBody::None),
                            ),
                            expected::written_function(function, keyword),
                        ),
                    );
                }
            }
            for (sibling, property) in class.body_props.iter().enumerate() {
                if let (Some(stable), Some(written)) = (
                    identity(
                        property.span,
                        crate::fir::DeclarationKind::Property,
                        sibling,
                    ),
                    expected::written_property(property, keyword),
                ) {
                    rendered.insert(
                        stable,
                        format!(
                            "{} {} {written}",
                            visibility(property.visibility),
                            members::member_modality(
                                property.is_abstract,
                                property.is_open,
                                interface,
                                property.init.is_some() || property.getter.is_some(),
                            ),
                        ),
                    );
                }
            }
        }
    }
    rendered
}

pub(super) fn collect(
    files: &[File],
    headers: &crate::fir::StreamedHeaderModule,
) -> Vec<UnmatchedActual> {
    let mut unmatched = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let file_start = unmatched.len();
        let source = crate::fir::SourceFileId::from_raw(index as u32);
        // Positional with the parser's own declaration array, which is how the inventory recorded
        // what it interned each one as. Reading it here pairs every `actual` with its identity at
        // the moment its syntax is copied, rather than leaving the identity to be looked up by a
        // coordinate later.
        let identities = headers.source_declarations(source);
        let slots = file
            .decls
            .iter()
            .enumerate()
            .map(|(slot, declaration)| (*declaration, slot))
            .collect::<crate::fx_hash::HashMap<_, _>>();
        // Which hoisted classifier is a `companion object` is an edge its OWNER records; the
        // companion itself is an ordinary singleton declaration. The reference compiler renders
        // the word, so the edge is read back here rather than guessed from the name `Companion`,
        // which `companion object Named` does not write.
        let companions = file
            .decls
            .iter()
            .filter_map(|&owner| match file.decl(owner) {
                Decl::Class(class) => class.companion,
                Decl::Fun(_) | Decl::Property(_) => None,
            })
            .collect::<crate::fx_hash::HashSet<_>>();
        for &declaration in &file.actual_decls {
            let (name, anchor, target) = match file.decl(declaration) {
                Decl::Fun(function) => (
                    function.name_span,
                    function.span,
                    Target::Function {
                        name: function.name.clone(),
                        context_parameters: function
                            .params
                            .iter()
                            .take(function.context_count)
                            .map(|parameter| parameter.name.clone())
                            .collect(),
                        parameters: function
                            .params
                            .iter()
                            .skip(function.context_count)
                            .map(|parameter| parameter.name.clone())
                            .collect(),
                        type_parameters: function.type_params.clone(),
                        modifiers: callable_modifiers(function),
                    },
                ),
                Decl::Property(property) => (
                    property.name_span,
                    property.span,
                    Target::Property {
                        name: property.name.clone(),
                        modifiers: property_modifiers(property),
                    },
                ),
                Decl::Class(class) => (
                    class.name_span,
                    class.span,
                    Target::Classifier {
                        // A nested classifier is hoisted under its owner's path (`Holder.Inner`),
                        // and the reference compiler renders the declaration's own simple name.
                        name: simple_name(&class.name).to_string(),
                        shape: ClassifierShape::of(class, companions.contains(&declaration)),
                        members: actual_members(
                            class,
                            simple_name(&class.name),
                            source,
                            slots
                                .get(&declaration)
                                .and_then(|slot| identities.get(*slot))
                                .copied(),
                            headers,
                        ),
                    },
                ),
            };
            unmatched.push(UnmatchedActual {
                file: index as u32,
                name,
                declaration: slots
                    .get(&declaration)
                    .and_then(|slot| identities.get(*slot))
                    .copied(),
                anchor,
                target,
            });
        }
        for &alias in &file.actual_type_aliases {
            let Some(declaration) = file.type_alias_decls.get(alias) else {
                continue;
            };
            unmatched.push(UnmatchedActual {
                file: index as u32,
                name: declaration.name_span,
                // A file's type aliases ride a list of their own, so the inventory's positional
                // record of `File::decls` does not cover them. The inventory's own anchor does,
                // exactly: an alias is interned under its file, its range, no owner, the type
                // alias kind, and its position in that list.
                declaration: headers.declaration_at(crate::fir::DeclarationAnchor {
                    source,
                    range: declaration.span,
                    owner: None,
                    kind: crate::fir::DeclarationKind::TypeAlias,
                    sibling: alias as u32,
                }),
                anchor: declaration.span,
                target: Target::TypeAlias {
                    name: declaration.name.clone(),
                    visibility: file
                        .type_alias_visibility
                        .get(&declaration.name)
                        .copied()
                        .unwrap_or(Visibility::Public),
                },
            });
        }
        // A file's `actual` declarations and its `actual typealias`es are two lists, and a report
        // that emptied one after the other put every alias last however the source interleaved
        // them. Diagnostic order is source order, so they are merged on the one coordinate both
        // carry — the declaration's own range.
        unmatched[file_start..].sort_by_key(|entry| (entry.anchor.lo, entry.anchor.hi));
    }
    unmatched
}

/// Report every `actual` that actualized nothing.
///
/// `actualized` is the set of declarations actualization PAIRED with an `expect`, keyed by stable
/// declaration identity — the only authority. That matcher compares resolved type shapes and
/// follows an `actual typealias`, so it pairs `expect val S.tag: S` with
/// `actual val String.tag: String` where a name/arity key differing on the receiver spelling
/// cannot; consulting such a key as a second answer reported pairs that had matched.
/// Report each matched classifier that left `expect` members unimplemented.
///
/// A member actualizes by its own identity, so a matched owner says nothing about them and an
/// owner that implements none of them is otherwise accepted in silence. The implementation is the
/// declaration that got it wrong, and the reference compiler names it once — at its own name —
/// rather than reporting every `expect` member as unfilled from the side that did not.
pub(super) fn report_unactualized_members(
    owed: &[crate::fir::UnactualizedMembers],
    unmatched: &[UnmatchedActual],
    counterparts: &Counterparts<'_>,
    symbols: &SymbolTable,
    headers: &crate::fir::StreamedHeaderModule,
    diags: &mut DiagSink,
) {
    if owed.is_empty() {
        return;
    }
    let declarations = ResolvedDeclarations::publish(symbols, headers);
    let inferred_return = |declaration| -> Result<Option<String>, &'static str> {
        if !counterparts.inferred_returns.contains(&declaration) {
            return Ok(None);
        }
        match declarations.get(declaration) {
            Some(Resolved::Function(signature)) => {
                let result = callable_result(signature);
                if result.mentions_pending() {
                    Err("has an inferred return type that did not resolve")
                } else {
                    Ok(Some(result.source_name().to_string()))
                }
            }
            _ => Err("has no resolved signature for its inferred return type"),
        }
    };
    for owed in owed {
        // The classifier's coordinate comes from the same collection every other diagnostic in
        // this pass is positioned by, keyed by the one identity a declaration has.
        let Some(actual) = unmatched
            .iter()
            .find(|actual| actual.declaration == Some(owed.classifier))
        else {
            continue;
        };
        diags.set_file(actual.file);
        let subject = match &actual.target {
            Target::Classifier { name, shape, .. } => match declarations.get(owed.classifier) {
                Some(Resolved::Classifier(signature)) => {
                    render_classifier_subject(signature, name, shape)
                }
                _ => Err("has no resolved classifier signature"),
            },
            // An `actual typealias` owes the members of the class it names.
            Target::TypeAlias { name, .. } => {
                render_type_alias_subject(&declarations, owed.classifier, name)
            }
            // Only a classifier or an alias owns members, and only those are recorded as owing any.
            Target::Function { .. } | Target::Property { .. } => continue,
        };
        // The reference compiler lists what the classifier owes under the line that names it,
        // each member as the common source declared it, and beneath an alias's member the
        // members of its target that did not implement it.
        let mut listing = String::new();
        let mut unlisted = None;
        for member in &owed.expected {
            let Some(written) = counterparts.written.get(&member.declaration) else {
                continue;
            };
            listing.push_str("\n\n    ");
            listing.push_str(written);
            if matches!(actual.target, Target::TypeAlias { .. }) {
                match candidates::listing(&member.candidates) {
                    Ok(candidates) => listing.push_str(&candidates),
                    Err(reason) => unlisted = Some(reason),
                }
            } else {
                match candidates::actual_listing(
                    member.declaration,
                    counterparts.rejected,
                    counterparts.written,
                    &inferred_return,
                ) {
                    Ok(candidates) => listing.push_str(&candidates),
                    Err(reason) => unlisted = Some(reason),
                }
            }
        }
        let subject = match (subject, unlisted) {
            (Ok(_), Some(reason)) => Err(reason),
            (subject, _) => subject,
        };
        match subject {
            Ok(rendered) => diags.error_named(
                actual.name,
                crate::diag::names::NO_ACTUAL_CLASS_MEMBER_FOR_EXPECTED_CLASS,
                crate::diagnostic_wording::no_actual_class_members(&rendered, &listing),
            ),
            Err(unreachable) => diags.internal_error(
                actual.name,
                format!("internal error: this actual declaration {unreachable}"),
            ),
        }
    }
}

pub(super) fn report(
    unmatched: &[UnmatchedActual],
    actualized: &crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    counterparts: &Counterparts<'_>,
    symbols: &SymbolTable,
    headers: &crate::fir::StreamedHeaderModule,
    diags: &mut DiagSink,
) {
    // Published once, and only looked up below: this pass never walks a resolved table itself, and
    // never searches the inventory for a declaration either. Both are indexed by the one identity
    // a declaration has.
    let declarations = ResolvedDeclarations::publish(symbols, headers);
    for actual in unmatched {
        // Every diagnostic this iteration writes belongs to this declaration's file, members
        // included. Setting it only before the owner's own error left a member's inheriting
        // whichever file was active last, which in a single-file test is invisible and across files
        // points the message at the wrong source.
        diags.set_file(actual.file);
        // The owner's own diagnostic is written BEFORE its members', which is the order the source
        // declares them in — the declaration opens the body its members live in.
        //
        // Nothing is passed over in silence: an `actual` this check cannot answer for reports an
        // internal error at its own name, so a declaration the source wrote never disappears
        // because a lookup returned nothing.
        let stable = actual.declaration;
        if let Some((stable, weak)) = stable.and_then(|stable| {
            counterparts
                .weak_incompatibilities
                .get(&stable)
                .map(|weak| (stable, weak))
        }) {
            actual.report_weak_incompatibilities(stable, weak, counterparts, &declarations, diags);
        }
        match stable
            .ok_or("has no stable declaration identity")
            .and_then(|stable| {
                if declarations.is_conflicted(stable) {
                    // Two published records claimed one identity. Rendering either of them is
                    // rendering whichever arrived second, which is not an answer.
                    return Err("resolves to more than one published record");
                }
                if actualized.contains(&stable) {
                    Ok(None)
                } else {
                    actual.render(stable, &declarations).map(Some)
                }
            }) {
            Ok(None) => {}
            Ok(Some(rendered))
                if type_parameter_mismatch_expect(stable, counterparts).is_some() =>
            {
                match actual.incompatible_classifier(&rendered, counterparts) {
                    Ok((name, message)) => diags.error_named(actual.name, name, message),
                    Err(unreachable) => diags.internal_error(
                        actual.name,
                        format!("internal error: this actual declaration {unreachable}"),
                    ),
                }
            }
            Ok(Some(rendered)) => {
                let listing = stable.map_or(Ok(String::new()), |stable| {
                    candidates::expect_listing(stable, counterparts.rejected, counterparts.written)
                });
                match listing {
                    Ok(listing) => diags.error_named(
                        actual.name,
                        crate::diag::names::ACTUAL_WITHOUT_EXPECT,
                        crate::diagnostic_wording::actual_without_expect(&rendered, &listing),
                    ),
                    Err(unreachable) => diags.internal_error(
                        actual.name,
                        format!("internal error: this actual declaration {unreachable}"),
                    ),
                }
            }
            Err(unreachable) => diags.internal_error(
                actual.name,
                format!("internal error: this actual declaration {unreachable}"),
            ),
        }
        // A member is a declaration of its own: it actualizes, or fails to, by its own identity.
        // Actualization pairs a matched owner's members individually (see
        // `fir::actualized_declaration_pairs`), so the owner's own outcome decides only the
        // owner's diagnostic — an unmatched member under a MATCHED owner is reported here just
        // the same, and so is every member of an owner whose own rendering could not be produced.
        // The members of a classifier that is not its `expect`'s counterpart are not compared with
        // it, so none of them answers for an `expect` it was never measured against.
        if let (Target::Classifier { members, .. }, None) = (
            &actual.target,
            type_parameter_mismatch_expect(stable, counterparts),
        ) {
            report_members(
                members,
                actualized,
                counterparts,
                &declarations,
                stable,
                diags,
            );
        }
    }
}

/// The `expect` classifier this `actual` disagrees with on its type parameters.
fn type_parameter_mismatch_expect(
    stable: Option<crate::fir::DeclarationId>,
    counterparts: &Counterparts<'_>,
) -> Option<crate::fir::DeclarationId> {
    candidates::type_parameter_counterpart(stable?, counterparts.rejected).map(|(expect, _)| expect)
}

impl UnmatchedActual {
    /// This declaration is paired with `weak.expect` and differs from it in every way `weak` lists.
    fn report_weak_incompatibilities(
        &self,
        stable: crate::fir::DeclarationId,
        weak: &crate::fir::WeakIncompatibilities,
        counterparts: &Counterparts<'_>,
        declarations: &ResolvedDeclarations<'_>,
        diags: &mut DiagSink,
    ) {
        let rendered = self.render(stable, declarations).and_then(|actual| {
            counterparts
                .expect_members
                .get(&weak.expect)
                .cloned()
                .ok_or("has an expect counterpart whose syntax was not read")
                .map(|expect| (expect, actual))
        });
        for &reason in &weak.reasons {
            let (name, text) = crate::diagnostic_wording::weak_incompatibility(reason);
            match &rendered {
                Ok((expect, actual)) => diags.error_named(
                    self.name,
                    name,
                    crate::diagnostic_wording::expect_actual_incompatible(expect, actual, &text),
                ),
                Err(unreachable) => diags.internal_error(
                    self.name,
                    format!("internal error: this actual declaration {unreachable}"),
                ),
            }
        }
    }

    /// The incompatibility between this classifier, already rendered as `actual`, and the
    /// `expect` it declares another number of type parameters than.
    fn incompatible_classifier(
        &self,
        actual: &str,
        counterparts: &Counterparts<'_>,
    ) -> Result<(crate::diag::DiagnosticName, String), &'static str> {
        let (expect, mismatch) = self
            .declaration
            .and_then(|stable| {
                candidates::type_parameter_counterpart(stable, counterparts.rejected)
            })
            .ok_or("has no incompatible counterpart")?;
        let (name, reason) = match mismatch {
            crate::fir::ShapeMismatch::TypeParameterVariance => (
                crate::diag::names::EXPECT_ACTUAL_INCOMPATIBLE_TYPE_PARAMETER_VARIANCE,
                "declaration-site variances of type parameters are different",
            ),
            _ => (
                crate::diag::names::EXPECT_ACTUAL_INCOMPATIBLE_CLASS_TYPE_PARAMETER_COUNT,
                crate::diagnostic_wording::CLASS_TYPE_PARAMETER_COUNT_REASON,
            ),
        };
        let written = counterparts
            .expect_classifiers
            .get(&expect)
            .ok_or("has an expect counterpart whose syntax was not read")?;
        let header = counterparts
            .expect_headers
            .get(&expect)
            .ok_or("has an expect counterpart whose header could not be read back")?;
        let supertypes = if header.supertypes.is_empty() {
            written.shape.implicit_supertype(&written.name)
        } else {
            header.supertypes.join(", ")
        };
        let expect = format!(
            "{} {} expect {} {}{} : {supertypes}",
            visibility(written.visibility),
            written.shape.modality(),
            written.shape.keyword(),
            written.name,
            header.formals,
        );
        Ok((
            name,
            crate::diagnostic_wording::expect_actual_incompatible(&expect, actual, reason),
        ))
    }

    /// This declaration as the reference compiler's declaration renderer names it, or what about
    /// it could not be reached.
    ///
    /// Every resolved fact comes from the published contract, looked up by the declaration's own
    /// identity. The syntactic half — kind, name, parameter names, modifier words — was copied out
    /// of this declaration while its syntax was live and travels on [`Self::target`].
    fn render(
        &self,
        stable: crate::fir::DeclarationId,
        declarations: &ResolvedDeclarations<'_>,
    ) -> Result<String, &'static str> {
        match &self.target {
            Target::Function {
                name,
                context_parameters,
                parameters,
                type_parameters,
                modifiers,
            } => {
                let Some(Resolved::Function(signature)) = declarations.get(stable) else {
                    return Err("has no resolved signature");
                };
                render_function(
                    signature,
                    name,
                    context_parameters,
                    parameters,
                    type_parameters,
                    modifiers,
                )
            }
            Target::Property { name, modifiers } => match declarations.get(stable) {
                Some(Resolved::Property(signature)) => render_property(signature, name, modifiers),
                Some(Resolved::ExtensionProperty(signature)) => {
                    render_extension_property(signature, name, modifiers)
                }
                _ => Err("has no resolved property signature"),
            },
            Target::Classifier { name, shape, .. } => {
                let Some(signature) = declarations.classifier(stable) else {
                    return Err("has no resolved signature");
                };
                render_classifier(signature, name, shape)
            }
            Target::TypeAlias { name, visibility } => {
                render_type_alias(declarations, stable, name, *visibility)
            }
        }
    }
}

/// The modifier words a function writes between `actual` and `fun`, in the reference compiler's
/// measured order: `external` precedes `override`, and `inline` precedes `operator`, `infix` and
/// `suspend`. Each was measured alone and the ordering pairs that are legal Kotlin were measured
/// together.
fn callable_modifiers(function: &crate::ast::FunDecl) -> String {
    [
        ("external", function.is_external()),
        ("override", function.is_override()),
        ("inline", function.is_inline()),
        ("operator", function.is_operator()),
        ("infix", function.is_infix()),
        ("tailrec", function.is_tailrec()),
        ("suspend", function.is_suspend()),
    ]
    .into_iter()
    .filter_map(|(word, written)| written.then_some(word))
    .fold(String::new(), |mut words, word| {
        words.push_str(word);
        words.push(' ');
        words
    })
}

/// The same for a property, between `actual` and `val`/`var`. `const` and `lateinit` cannot both
/// be written (one implies `val`, the other `var`), so their relative order never arises.
fn property_modifiers(property: &crate::ast::PropDecl) -> String {
    [
        ("external", property.is_external),
        ("override", property.is_override),
        ("const", property.is_const),
        ("lateinit", property.is_lateinit),
    ]
    .into_iter()
    .filter_map(|(word, written)| written.then_some(word))
    .fold(String::new(), |mut words, word| {
        words.push_str(word);
        words.push(' ');
        words
    })
}

/// `public`/`internal`/`protected`/`private`, the way the reference compiler spells it.
fn visibility(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Internal => "internal",
        Visibility::Protected => "protected",
        Visibility::Private => "private",
        // A Java-origin package-private declaration cannot carry `actual`, so `public` is the only
        // remaining Kotlin spelling.
        Visibility::Public | Visibility::PackagePrivate => "public",
    }
}

/// `<T, U : Bound> `, or nothing when the declaration is not generic. A bound is rendered only
/// where one was declared: a bare `<T>` carries Kotlin's implicit `Any?`, which the reference
/// compiler omits.
fn type_parameters(names: &[String], bound: &dyn Fn(usize) -> Option<Ty>) -> String {
    if names.is_empty() {
        return String::new();
    }
    let rendered = names
        .iter()
        .enumerate()
        .map(|(index, name)| match bound(index) {
            Some(bound) => format!("{name} : {}", bound.source_name()),
            None => name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("<{rendered}> ")
}

fn render_function(
    signature: &Signature,
    name: &str,
    context_parameters: &[String],
    parameters: &[String],
    formals: &[String],
    modifiers: &str,
) -> Result<String, &'static str> {
    let context = context_prefix(
        context_parameters,
        signature
            .params
            .get(..signature.context_count)
            .unwrap_or(&[]),
    )?;
    // A top-level declaration is always `final`.
    let rendered = render_callable(
        signature, "final", modifiers, formals, name, parameters, "actual",
    )
    .ok_or("has a resolved signature that did not resolve to concrete types")?;
    Ok(format!("{context}{rendered}"))
}

/// The result a callable's source declared: the generic signature's where it has one, because the
/// plain `ret` is erased.
fn callable_result(signature: &Signature) -> Ty {
    signature
        .generic_sig
        .as_ref()
        .map_or(signature.ret, |generic| generic.ret)
}

/// Render one callable — top-level or member — from its resolved signature and the syntax it wrote.
fn render_callable(
    signature: &Signature,
    modality: &str,
    modifiers: &str,
    formals: &[String],
    name: &str,
    parameters: &[String],
    keyword: &str,
) -> Option<String> {
    // A generic callable's `params`/`ret` are ERASED (`fun <T> id(t: T): T` keys as `Any`); its
    // declared shape lives on the generic signature, which is what the source spells and what the
    // reference compiler renders.
    let generic = signature.generic_sig.as_ref();
    let declared_types: &[Ty] =
        generic.map_or(&signature.params[..], |generic| &generic.params[..]);
    let result = callable_result(signature);
    if result.mentions_pending() {
        return None;
    }
    let receiver = match generic
        .and_then(|generic| generic.receiver)
        .or(signature.source_receiver)
    {
        Some(receiver) => format!("{}.", receiver.source_name()),
        None => String::new(),
    };
    // The extension receiver and any context parameters occupy LEADING slots of the resolved
    // parameter list; the rendered list is the declaration's own, so they are skipped rather than
    // named.
    let leading = declared_types.len().checked_sub(parameters.len())?;
    let rendered = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let slot = index + leading;
            let declared = *declared_types.get(slot)?;
            let vararg = signature.vararg_index == Some(slot);
            // A `vararg` parameter's declared type is the ARRAY it arrives as; the reference
            // compiler renders the element type beside the keyword.
            let ty = if vararg {
                declared.array_elem()?
            } else {
                declared
            };
            if ty.mentions_pending() {
                return None;
            }
            // The presence of a default is rendered, never its value — literally `...`.
            let default = if signature.param_defaults.get(slot).copied().unwrap_or(false) {
                " = ..."
            } else {
                ""
            };
            Some(format!(
                "{}{parameter}: {}{default}",
                if vararg { "vararg " } else { "" },
                ty.source_name()
            ))
        })
        .collect::<Option<Vec<_>>>()?
        .join(", ");
    let formals = type_parameters(formals, &|index| declared_formal_bound(signature, index));
    let keyword = if keyword.is_empty() {
        String::new()
    } else {
        format!("{keyword} ")
    };
    Some(format!(
        "{} {modality} {keyword}{modifiers}fun {formals}{receiver}{name}({rendered}): {}",
        visibility(signature.visibility),
        result.source_name()
    ))
}

/// The resolved signature of a top-level source function. A top-level EXTENSION function lives in
/// its own receiver-keyed table rather than beside the ordinary overloads, so both are searched by
/// The DECLARED upper bound of a callable's type parameter, or `None` for Kotlin's implicit `Any?`
/// (which the reference compiler leaves unwritten).
fn declared_formal_bound(signature: &Signature, index: usize) -> Option<Ty> {
    let generic = signature.generic_sig.as_ref()?;
    let bounds = generic.formal_bounds.get(index)?;
    bounds.first().copied().and_then(declared_bound)
}

/// Kotlin's implicit upper bound is nullable `Any`, which the reference compiler never writes; any
/// other bound it renders. Providers spell the implicit one either as an absent bound or as `Any?`,
/// so both are folded here.
fn declared_bound(bound: Ty) -> Option<Ty> {
    (bound != Ty::nullable(Ty::obj("kotlin/Any"))).then_some(bound)
}

fn render_property(
    signature: &crate::resolve::SourcePropertySig,
    name: &str,
    modifiers: &str,
) -> Result<String, &'static str> {
    if signature.ty.mentions_pending() {
        return Err("has a type that did not resolve");
    }
    Ok(format!(
        "{}{} final actual {modifiers}{} {name}: {}",
        context_prefix(&signature.context_param_names, &signature.context_params)?,
        visibility(signature.visibility),
        if signature.is_var { "var" } else { "val" },
        signature.ty.source_name()
    ))
}

/// An extension property lives in its own receiver-keyed table, which is also the only place its
/// receiver survives resolution — and the receiver is what its rendering adds.
fn render_extension_property(
    signature: &crate::resolve::ExtPropSig,
    name: &str,
    modifiers: &str,
) -> Result<String, &'static str> {
    if signature.ty.mentions_pending() || signature.receiver.mentions_pending() {
        return Err("has a type that did not resolve");
    }
    let formals = if signature.formal_names.is_empty() {
        signature.formals.iter().map(ToString::to_string).collect()
    } else {
        signature.formal_names.clone()
    };
    let formals = type_parameters(&formals, &|index| {
        signature
            .formal_bounds
            .get(index)
            .copied()
            .and_then(declared_bound)
    });
    Ok(format!(
        "{} final actual {modifiers}{} {formals}{}.{name}: {}",
        visibility(signature.visibility),
        if signature.is_var { "var" } else { "val" },
        signature.receiver.source_name(),
        signature.ty.source_name()
    ))
}

/// `context(tally: Tally) `, or nothing where the declaration has no context parameters.
///
/// The reference compiler renders each parameter's NAME with its RESOLVED type, and prints the
/// whole group before the visibility slot — ahead of everything else the rendering says.
fn context_prefix(names: &[String], types: &[Ty]) -> Result<String, &'static str> {
    if types.is_empty() {
        return Ok(String::new());
    }
    if names.len() != types.len() {
        return Err("has context parameters whose names and resolved types do not line up");
    }
    if types.iter().any(|ty| ty.mentions_pending()) {
        return Err("has a context parameter whose type did not resolve");
    }
    Ok(format!(
        "context({}) ",
        names
            .iter()
            .zip(types)
            .map(|(name, ty)| format!("{name}: {}", ty.source_name()))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// A hoisted nested classifier's own name. The parser prefixes each hoisted declaration with its
/// owner's path so the two never collide in one arena; the declaration itself wrote only the last
/// segment, and that is what every diagnostic about it names.
fn simple_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The syntactic half of a classifier's rendering, copied out while its syntax is live.
struct ClassifierShape {
    kind: crate::ast::ClassKind,
    modality: crate::ast::Modality,
    singleton: bool,
    is_data: bool,
    is_value: bool,
    is_inner: bool,
    is_fun_interface: bool,
    /// Whether this singleton is its owner's `companion object`, which the reference compiler
    /// renders as a modifier word before `object`.
    is_companion: bool,
}

impl ClassifierShape {
    fn of(class: &crate::ast::ClassDecl, is_companion: bool) -> Self {
        Self {
            kind: class.kind,
            modality: class.modality,
            singleton: class.singleton,
            is_data: class.is_data,
            is_value: class.is_value,
            is_inner: class.inner_of.is_some(),
            is_fun_interface: class.is_fun_interface,
            is_companion,
        }
    }

    /// The supertype Kotlin supplies a classifier that declares none: `Any`, or the superclass of
    /// an enum or an annotation class.
    fn implicit_supertype(&self, name: &str) -> String {
        match self.kind {
            crate::ast::ClassKind::Enum => format!("Enum<{name}>"),
            crate::ast::ClassKind::Annotation => "Annotation".to_string(),
            _ => "Any".to_string(),
        }
    }

    /// The modality slot. Kotlin's default is `final`, except that an interface is `abstract`
    /// unless it declares a stronger modality — `sealed interface` renders `sealed` (measured).
    fn modality(&self) -> &'static str {
        match self.modality {
            crate::ast::Modality::Sealed => "sealed",
            crate::ast::Modality::Abstract => "abstract",
            crate::ast::Modality::Open => "open",
            crate::ast::Modality::Final
                if self.kind == crate::ast::ClassKind::Interface || self.is_fun_interface =>
            {
                "abstract"
            }
            crate::ast::Modality::Final => "final",
        }
    }

    /// The modifier words and kind keyword, in the reference compiler's order — `inner` precedes
    /// `data` (measured: `public final actual inner data class InnerData : Any`), and `enum` /
    /// `annotation` belong to the kind keyword itself.
    fn keyword(&self) -> String {
        let mut words = Vec::new();
        if self.is_inner {
            words.push("inner");
        }
        if self.is_data {
            words.push("data");
        }
        if self.is_value {
            words.push("value");
        }
        if self.is_fun_interface {
            words.push("fun");
        }
        if self.is_companion {
            words.push("companion");
        }
        words.push(match self.kind {
            crate::ast::ClassKind::Interface => "interface",
            crate::ast::ClassKind::Enum => "enum class",
            crate::ast::ClassKind::Annotation => "annotation class",
            crate::ast::ClassKind::Class if self.singleton => "object",
            crate::ast::ClassKind::Class => "class",
        });
        words.join(" ")
    }
}

fn render_classifier(
    signature: &crate::resolve::ClassSig,
    name: &str,
    shape: &ClassifierShape,
) -> Result<String, &'static str> {
    Ok(format!(
        "{} {} {}",
        visibility(signature.visibility),
        shape.modality(),
        render_classifier_subject(signature, name, shape)?
    ))
}

/// The classifier alone, without the visibility and modality a full signature leads with. The
/// members report names the declaration that owes the members, not its whole signature.
fn render_classifier_subject(
    signature: &crate::resolve::ClassSig,
    name: &str,
    shape: &ClassifierShape,
) -> Result<String, &'static str> {
    // A classifier's type parameters are stored as SEMANTIC identities; their source spelling is
    // what the declaration wrote and what the reference compiler renders.
    let names = signature
        .type_params()
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let variance = match signature.type_param_variances().get(index) {
                Some(crate::types::TypeVariance::In) => "in ",
                Some(crate::types::TypeVariance::Out) => "out ",
                Some(crate::types::TypeVariance::Invariant) | None => "",
            };
            format!(
                "{variance}{}",
                crate::types::type_parameter_source_name(parameter)
            )
        })
        .collect::<Vec<_>>();
    let formals = type_parameters(&names, &|index| {
        signature
            .type_param_bounds()
            .get(index)
            .copied()
            .and_then(declared_bound)
    })
    // A classifier's type parameters bind directly to its name — `class Generic<T> : Any`, with no
    // space before the `<` that a callable's leading `<T> ` keeps.
    .trim_end()
    .to_string();
    // The reference compiler always prints a supertype, including the one Kotlin supplies: `Any`
    // for an ordinary classifier, and the classifier's own superclass for an enum or an annotation
    // class, neither of which krusty models as a declared supertype.
    let supertypes = match shape.kind {
        crate::ast::ClassKind::Enum | crate::ast::ClassKind::Annotation => {
            shape.implicit_supertype(name)
        }
        _ => {
            let base = signature
                .super_internal_name()
                .map(|base| Ty::obj_args_name(base, &signature.super_type_args));
            let interfaces = signature
                .interface_names()
                .enumerate()
                .map(|(index, interface)| {
                    Ty::obj_args_name(
                        interface,
                        signature
                            .interface_type_args
                            .get(index)
                            .map_or(&[][..], |arguments| &arguments[..]),
                    )
                });
            let rendered = base
                .into_iter()
                .chain(interfaces)
                .map(Ty::source_name)
                .collect::<Vec<_>>();
            if rendered.is_empty() {
                shape.implicit_supertype(name)
            } else {
                rendered.join(", ")
            }
        }
    };
    Ok(format!(
        "actual {} {name}{formals} : {supertypes}",
        shape.keyword()
    ))
}

/// An alias's type parameters and the type it expands to, as the reference compiler renders them:
/// `<T> = Box<T>` for `actual typealias Foo<T> = Box<T>`.
fn alias_head_and_target(
    declarations: &ResolvedDeclarations<'_>,
    stable: crate::fir::DeclarationId,
) -> Result<(String, String), &'static str> {
    let template = declarations
        .alias_expansion(stable)
        .ok_or("has no resolved expansion")?;
    let formals = &template.formals;
    let target = template.expansion;
    if target.mentions_pending() {
        return Err("expands to a type that did not resolve");
    }
    let formals = if formals.is_empty() {
        String::new()
    } else {
        format!("<{}>", formals.join(", "))
    };
    Ok((formals, target.source_name()))
}

fn render_type_alias(
    declarations: &ResolvedDeclarations<'_>,
    stable: crate::fir::DeclarationId,
    name: &str,
    declared: Visibility,
) -> Result<String, &'static str> {
    let (formals, target) = alias_head_and_target(declarations, stable)?;
    Ok(format!(
        "{} final actual typealias {name}{formals} = {target}",
        visibility(declared)
    ))
}

/// The alias as the subject of a members report, which names no visibility or modality: the
/// reference compiler renders `'actual typealias Foo = Box'` there, as it does `'actual class
/// Foo : Any'` for a class.
fn render_type_alias_subject(
    declarations: &ResolvedDeclarations<'_>,
    stable: crate::fir::DeclarationId,
    name: &str,
) -> Result<String, &'static str> {
    let (formals, target) = alias_head_and_target(declarations, stable)?;
    Ok(format!("actual typealias {name}{formals} = {target}"))
}
