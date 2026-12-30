//! An `expect` member that several compatible `actual` members implement.
//!
//! The matcher records which member and which `actual` scope competed; this reads the common
//! source's syntax, while it is live, for the one thing the report needs from it: where the member
//! writes its name, and what it is called from the top of its package.

use crate::ast::{Decl, File};
use crate::diag::{DiagSink, DiagnosticKind, Span};

use super::simple_name;

/// Where an `expect` member is written and how kotlinc qualifies it.
pub(super) struct MemberSite {
    pub(super) file: u32,
    pub(super) name: Span,
    /// The declaring classifier's simple name, absent for a top-level declaration.
    pub(super) owner: Option<String>,
    pub(super) package: Option<crate::types::TypeName>,
    pub(super) member: String,
}

/// Every `expect` member that can be named, by its stable identity.
pub(super) fn member_sites(
    files: &[File],
    headers: &crate::fir::StreamedHeaderModule,
) -> crate::fx_hash::HashMap<crate::fir::DeclarationId, MemberSite> {
    let mut sites = crate::fx_hash::HashMap::default();
    for (index, file) in files.iter().enumerate() {
        let source = crate::fir::SourceFileId::from_raw(index as u32);
        let identities = headers.source_declarations(source);
        let package = headers.sources.get(source).map(|header| header.package);
        let slots = file
            .decls
            .iter()
            .enumerate()
            .map(|(slot, declaration)| (*declaration, slot))
            .collect::<crate::fx_hash::HashMap<_, _>>();
        // A nested classifier is hoisted into `file.decls` under its owner's path, and an owed member
        // can be one: it is named at the name it wrote.
        for (slot, declaration) in file.decls.iter().enumerate() {
            let Decl::Class(class) = file.decl(*declaration) else {
                continue;
            };
            let (Some((owner_path, member)), Some(&nested)) =
                (class.name.rsplit_once('.'), identities.get(slot))
            else {
                continue;
            };
            sites.insert(
                nested,
                MemberSite {
                    file: source.raw(),
                    name: class.name_span,
                    owner: Some(owner_path.to_string()),
                    package,
                    member: member.to_string(),
                },
            );
        }
        for expectation in &file.expect_decls {
            let Some(owner) = slots
                .get(&expectation.declaration)
                .and_then(|slot| identities.get(*slot).copied())
            else {
                continue;
            };
            let site = |name, owner_name: Option<&str>, member: &str| MemberSite {
                file: source.raw(),
                name,
                owner: owner_name.map(str::to_string),
                package,
                member: member.to_string(),
            };
            match file.decl(expectation.declaration) {
                Decl::Fun(function) => {
                    sites.insert(owner, site(function.name_span, None, &function.name));
                }
                Decl::Property(property) => {
                    sites.insert(owner, site(property.name_span, None, &property.name));
                }
                Decl::Class(class) => {
                    let owner_name = simple_name(&class.name);
                    let identity = |range, kind, sibling: usize| {
                        headers.declaration_at(crate::fir::DeclarationAnchor {
                            source,
                            range,
                            owner: Some(owner),
                            kind,
                            sibling: u32::try_from(sibling).ok()?,
                        })
                    };
                    // A constructor has no name: kotlinc points at the primary one's signature or
                    // at the whole declaration of a secondary one, and spells it `<init>`.
                    if let Some(span) = class.primary_constructor_signature_span {
                        if let Some(stable) =
                            identity(class.span, crate::fir::DeclarationKind::Constructor, 0)
                        {
                            sites.insert(stable, site(span, Some(owner_name), "<init>"));
                        }
                    }
                    for (index, constructor) in class.secondary_ctors.iter().enumerate() {
                        if let Some(stable) = identity(
                            constructor.span,
                            crate::fir::DeclarationKind::Constructor,
                            index + 1,
                        ) {
                            sites.insert(
                                stable,
                                site(constructor.declaration_span, Some(owner_name), "<init>"),
                            );
                        }
                    }
                    for (sibling, function) in class.methods.iter().enumerate() {
                        if let Some(stable) = identity(
                            function.span,
                            crate::fir::DeclarationKind::Function,
                            sibling,
                        ) {
                            sites.insert(
                                stable,
                                site(function.name_span, Some(owner_name), &function.name),
                            );
                        }
                    }
                    for (sibling, property) in class.body_props.iter().enumerate() {
                        if let Some(stable) = identity(
                            property.span,
                            crate::fir::DeclarationKind::Property,
                            sibling,
                        ) {
                            sites.insert(
                                stable,
                                site(property.name_span, Some(owner_name), &property.name),
                            );
                        }
                    }
                }
            }
        }
    }
    sites
}

/// The modules a report names, as the compilation spells them.
pub(in crate::frontend) struct ModuleNames<'a> {
    pub(in crate::frontend) sources: &'a [crate::source::SourceInput<'a>],
    pub(in crate::frontend) compilation: &'a str,
}

impl ModuleNames<'_> {
    /// The module a source belongs to: its fragment's name, otherwise the compilation's own.
    pub(in crate::frontend) fn of_source(&self, source: u32) -> String {
        self.sources
            .get(source as usize)
            .and_then(|input| input.fragment)
            .and_then(crate::source::SourceFragment::name)
            .unwrap_or(self.compilation)
            .to_string()
    }
}

pub(in crate::frontend) fn report(
    ambiguous: &[crate::fir::AmbiguousExpect],
    files: &[File],
    headers: &crate::fir::StreamedHeaderModule,
    reference: crate::kotlin_version::ReferenceProfile,
    target: crate::compilation_target::CompilationTarget,
    modules: &ModuleNames<'_>,
    diags: &mut DiagSink,
) {
    if ambiguous.is_empty() {
        return;
    }
    let sites = member_sites(files, headers);
    let mut reported = crate::fx_hash::HashSet::default();
    for entry in ambiguous {
        if !reported.insert(entry.expect) {
            continue;
        }
        let Some(site) = sites.get(&entry.expect) else {
            continue;
        };
        let actual_source = headers
            .declarations
            .anchor(entry.actual)
            .map_or(site.file, |anchor| anchor.source.raw());
        diags.set_file(site.file);
        diags.error_named_kind(
            site.name,
            DiagnosticKind::Actualization,
            crate::diag::names::AMBIGUOUS_ACTUALS,
            crate::diagnostic_wording::ambiguous_actuals(
                reference,
                &crate::diagnostic_wording::AmbiguousExpectName {
                    package: site.package,
                    owner: site.owner.as_deref(),
                    member: &site.member,
                },
                &modules.of_source(site.file),
                &modules.of_source(actual_source),
                target,
            ),
        );
    }
}
