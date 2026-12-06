//! Check the visibility of the classifiers a source type alias exposes after expansion.

use crate::assignable::{is_subtype, TyCtx};
use crate::diag::{DiagSink, DiagnosticName, Span};
use crate::fx_hash::HashSet;
use crate::libraries::{ClassifierAccess, LibraryType};
use crate::symbol_resolver::SourceOracle;
use crate::symbol_source::SymbolSource;
use crate::types::{ClassifierDeclarationName, Ty, TyKind, TypeName, Visibility};

#[derive(Clone, Copy)]
struct TypeAliasSite {
    visibility: Visibility,
    span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Privacy {
    Package,
    File,
    Class,
}

/// Accessibility restrictions combine along the declaring class chain. Internal and protected
/// impose independent restrictions, so neither of them can stand for their intersection.
#[derive(Default)]
struct EffectiveAccess {
    privacy: Option<Privacy>,
    internal: bool,
    protected: Vec<TypeName>,
}

impl EffectiveAccess {
    fn add(&mut self, access: ClassifierAccess, owner: Option<TypeName>) {
        let privacy = match access {
            ClassifierAccess::Public => return,
            ClassifierAccess::Internal => {
                self.internal = true;
                return;
            }
            ClassifierAccess::Protected => {
                if let Some(owner) = owner {
                    self.protected.push(owner);
                }
                return;
            }
            ClassifierAccess::Private if owner.is_some() => Privacy::Class,
            ClassifierAccess::Private => Privacy::File,
            ClassifierAccess::PackagePrivate => Privacy::Package,
        };
        self.privacy = self.privacy.max(Some(privacy));
    }

    fn includes(&self, alias: &Self, source: &dyn SymbolSource) -> bool {
        if let Some(privacy) = self.privacy {
            return alias.privacy >= Some(privacy);
        }
        if matches!(alias.privacy, Some(Privacy::File | Privacy::Class)) {
            return true;
        }
        if self.internal && !alias.internal {
            return false;
        }
        self.protected.iter().all(|target| {
            alias
                .protected
                .iter()
                .any(|declaring| restricts_to(*declaring, *target, source))
        })
    }

    fn render(&self, source: &dyn SymbolSource) -> String {
        if let Some(privacy) = self.privacy {
            return match privacy {
                Privacy::Package => "public/*package*/",
                Privacy::File => "private-in-file",
                Privacy::Class => "private-in-class",
            }
            .to_owned();
        }
        let mut restrictions = Vec::new();
        if self.internal {
            restrictions.push("internal".to_owned());
        }
        if let Some(owner) = self.protected.iter().find(|candidate| {
            self.protected
                .iter()
                .all(|other| restricts_to(**candidate, *other, source))
        }) {
            let name = source.classifier(*owner).and_then(|owner| {
                owner
                    .declaration_name
                    .as_ref()
                    .map(|name| name.name().to_owned())
            });
            restrictions.push(format!(
                "protected (in {})",
                name.unwrap_or_else(|| Ty::obj_name(*owner).source_name()),
            ));
        } else if !self.protected.is_empty() {
            restrictions.push("protected in different classes".to_owned());
        }
        if restrictions.is_empty() {
            "public".to_owned()
        } else {
            restrictions.join(" & ")
        }
    }
}

fn declaring_class(declaration: Option<&ClassifierDeclarationName>) -> Option<TypeName> {
    match declaration? {
        ClassifierDeclarationName::Nested { owner, .. } => Some(*owner),
        ClassifierDeclarationName::TopLevel { .. } => None,
    }
}

fn restricts_to(child: TypeName, parent: TypeName, source: &dyn SymbolSource) -> bool {
    child == parent
        || is_subtype(
            &TyCtx::new(),
            &SourceOracle(source),
            Ty::obj_name(child),
            Ty::obj_name(parent),
        )
}

fn access_through_owners(
    source: &dyn SymbolSource,
    own_access: ClassifierAccess,
    owner: Option<TypeName>,
) -> (EffectiveAccess, Option<Box<str>>) {
    let mut access = EffectiveAccess::default();
    access.add(own_access, owner);
    let mut representative = None;
    let mut seen = HashSet::default();
    let mut next = owner;
    while let Some(owner) = next.filter(|owner| seen.insert(*owner)) {
        let Some(class) = source.classifier(owner) else {
            break;
        };
        let previous_privacy = access.privacy;
        let previous_internal = access.internal;
        let previous_protected = access.protected.len();
        next = declaring_class(class.declaration_name.as_ref());
        access.add(class.access, next);
        if access.privacy > previous_privacy
            || (access.privacy.is_none()
                && !previous_internal
                && previous_protected == 0
                && access.internal)
            || (access.privacy.is_none()
                && !previous_internal
                && previous_protected == 0
                && !access.protected.is_empty())
        {
            representative = class
                .declaration_name
                .as_ref()
                .map(|name| Box::<str>::from(name.name()));
        }
    }
    (access, representative)
}

struct Exposure {
    visibility: String,
    name: Box<str>,
    position: &'static str,
    from_container: bool,
}

fn first_exposure(
    source: &dyn SymbolSource,
    alias: &EffectiveAccess,
    ty: Ty,
    argument: bool,
    seen: &mut HashSet<Ty>,
) -> Option<Exposure> {
    if !seen.insert(ty) {
        return None;
    }
    let TyKind::Obj(name, arguments) = ty.kind() else {
        return match ty.kind() {
            TyKind::Nullable(ty)
            | TyKind::PlatformNullable(ty)
            | TyKind::MutabilityFlexible(ty)
            | TyKind::InProjection(ty)
            | TyKind::OutProjection(ty)
            | TyKind::StarProjection(ty)
            | TyKind::RawProjection(ty) => first_exposure(source, alias, ty, argument, seen),
            TyKind::Fun(_) => first_exposure(
                source,
                alias,
                crate::libraries::function_classifiers::supertype_classifier(ty),
                argument,
                seen,
            ),
            _ => None,
        };
    };
    let class = source.classifier(name);
    if let Some(found) = class
        .as_ref()
        .and_then(|class| classifier_exposure(source, alias, class, argument))
    {
        return Some(found);
    }
    arguments
        .iter()
        .copied()
        .enumerate()
        .find_map(|(index, ty)| {
            if matches!(ty.kind(), TyKind::StarProjection(_)) {
                if let Some(bounds) = class
                    .as_ref()
                    .and_then(|class| class.type_param_bounds().get(index))
                {
                    return bounds
                        .iter()
                        .copied()
                        .find_map(|bound| first_exposure(source, alias, bound, true, seen));
                }
            }
            first_exposure(source, alias, ty, true, seen)
        })
}

fn classifier_exposure(
    source: &dyn SymbolSource,
    alias: &EffectiveAccess,
    class: &LibraryType,
    argument: bool,
) -> Option<Exposure> {
    let declaration = class.declaration_name.as_ref()?;
    let (access, container) =
        access_through_owners(source, class.access, declaring_class(Some(declaration)));
    if access.includes(alias, source) {
        return None;
    }
    let from_container = container.is_some();
    Some(Exposure {
        visibility: access.render(source),
        name: container.unwrap_or_else(|| declaration.name().into()),
        position: if argument { " argument" } else { "" },
        from_container,
    })
}

fn check(
    source: &dyn SymbolSource,
    site: TypeAliasSite,
    owner: Option<TypeName>,
    expansion: Ty,
    diags: &mut DiagSink,
) {
    let (alias, _) = access_through_owners(source, site.visibility.into(), owner);
    if let Some(exposure) =
        first_exposure(source, &alias, expansion, false, &mut HashSet::default())
    {
        let container = if exposure.from_container {
            " containing declaration"
        } else {
            ""
        };
        diags.error_named(
            site.span,
            DiagnosticName::parse("EXPOSED_TYPEALIAS_EXPANDED_TYPE")
                .expect("cataloged typealias visibility diagnostic"),
            format!(
                "'{}' typealias exposes '{}' in expanded type{}{} '{}'.",
                alias.render(source),
                exposure.visibility,
                exposure.position,
                container,
                exposure.name,
            ),
        );
    }
}

pub(super) fn check_published_aliases(
    table: &super::SymbolTable,
    files: &[crate::ast::File],
    headers: Option<&crate::fir::StreamedHeaderModule>,
    packages: &[TypeName],
    diags: &mut DiagSink,
) {
    use crate::ast::Decl;
    use crate::fir::DeclarationKind;
    use crate::module_symbols::ModuleSymbols;
    use crate::symbol_source::CompositeSource;
    use crate::types::{type_name, type_name_child};

    let saved = diags.current_file();
    let mut check_alias = |file: u32, owner: Option<TypeName>, name: &str, site: TypeAliasSite| {
        let identity = match owner {
            Some(owner) => match table.nested_type_aliases.get(&(owner, name.to_owned())) {
                Some(&identity) => identity,
                None => return,
            },
            None => type_name_child(packages[file as usize], name),
        };
        let Some(template) = table.source_alias_expansions.get(&identity) else {
            return;
        };
        let module = ModuleSymbols::for_file(table, file);
        let source = CompositeSource::new(vec![&module, &*table.libraries]);
        diags.set_file(file);
        check(&source, site, owner, template.expansion, diags);
    };

    if let Some(headers) = headers {
        for stub in &headers.stubs {
            if stub.kind != DeclarationKind::TypeAlias {
                continue;
            }
            let Some(anchor) = headers.declarations.anchor(stub.id) else {
                continue;
            };
            let owner = match anchor.owner {
                None => None,
                Some(owner) => {
                    let Some(owner_stub) = headers.stub(owner) else {
                        continue;
                    };
                    if owner_stub.kind != DeclarationKind::Classifier {
                        continue;
                    }
                    let mut ancestor = headers.declarations.anchor(owner);
                    while let Some(anchor) = ancestor {
                        if anchor.kind != DeclarationKind::Classifier {
                            break;
                        }
                        ancestor = anchor
                            .owner
                            .and_then(|owner| headers.declarations.anchor(owner));
                    }
                    if ancestor.is_some() {
                        continue;
                    }
                    let Some((_, identity)) =
                        super::compact_classifier_identity(headers, owner_stub)
                    else {
                        continue;
                    };
                    Some(identity)
                }
            };
            let Some(name) = stub.lookup_name.and_then(|id| headers.lookup_names.get(id)) else {
                continue;
            };
            let Some(span) = headers
                .syntax
                .declaration(stub.id)
                .and_then(|header| header.name_span)
            else {
                continue;
            };
            check_alias(
                stub.source.raw(),
                owner,
                name,
                TypeAliasSite {
                    visibility: stub.visibility,
                    span,
                },
            );
        }
    } else {
        for (index, file) in files.iter().enumerate() {
            for alias in &file.type_alias_decls {
                check_alias(
                    index as u32,
                    None,
                    &alias.name,
                    TypeAliasSite {
                        visibility: alias.visibility,
                        span: alias.name_span,
                    },
                );
            }
            for &declaration in &file.decls {
                let Decl::Class(class) = file.decl(declaration) else {
                    continue;
                };
                if class.type_aliases.is_empty() || file.is_local_declaration(declaration) {
                    continue;
                }
                let owner = type_name(&super::class_internal(file, &class.name));
                for alias in &class.type_aliases {
                    check_alias(
                        index as u32,
                        Some(owner),
                        &alias.name,
                        TypeAliasSite {
                            visibility: alias.visibility,
                            span: alias.name_span,
                        },
                    );
                }
            }
        }
    }
    diags.set_file(saved);
}
