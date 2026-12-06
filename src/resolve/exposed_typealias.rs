//! A typealias must not publish a type less visible than the alias itself.
//!
//! kotlinc reports `EXPOSED_TYPEALIAS_EXPANDED_TYPE` on the alias name when the fully expanded
//! type, or one of its arguments, is less visible than the alias or the two visibilities are
//! incomparable. A local alias is not a published declaration and is left alone.

use crate::diag::Span;
use crate::fir::{DeclarationId, ResolvedModuleIndex, SourceFileId, StreamedHeaderModule};
use crate::fx_hash::HashMap;
use crate::types::{Ty, TyKind, TypeName, Visibility};

/// One exposure, already worded the way kotlinc prints it.
pub(in crate::resolve) struct ExposedTypealiasReport {
    pub(in crate::resolve) declaration: DeclarationId,
    pub(in crate::resolve) source: SourceFileId,
    pub(in crate::resolve) span: Span,
    pub(in crate::resolve) message: String,
}

/// Visibility as kotlinc's exposure check compares it. `Protected` remembers the containing
/// classifier's simple name because the diagnostic writes `protected (in Outer)`.
#[derive(Clone, PartialEq, Eq)]
enum Effective {
    Public,
    Internal,
    Protected(String),
    PrivateInClass,
    PrivateInFile,
}

impl Effective {
    fn text(&self) -> String {
        match self {
            Self::Public => "public".to_string(),
            Self::Internal => "internal".to_string(),
            Self::Protected(owner) => format!("protected (in {owner})"),
            Self::PrivateInClass => "private-in-class".to_string(),
            Self::PrivateInFile => "private-in-file".to_string(),
        }
    }
}

/// `symbol` is less visible than `alias`, or the two cannot be ordered. Either is an exposure.
fn exposes(symbol: &Effective, alias: &Effective) -> bool {
    if symbol == alias {
        return false;
    }
    match (symbol, alias) {
        (Effective::Public, _) => false,
        (_, Effective::Public) => true,
        (Effective::Internal, Effective::Internal) => false,
        (Effective::Internal, Effective::Protected(_)) => true,
        (Effective::Internal, Effective::PrivateInClass | Effective::PrivateInFile) => false,
        (Effective::Protected(symbol), Effective::Protected(alias)) => symbol != alias,
        (Effective::Protected(_), Effective::Internal) => true,
        (Effective::Protected(_), Effective::PrivateInClass | Effective::PrivateInFile) => false,
        (Effective::PrivateInClass, Effective::PrivateInClass) => false,
        (Effective::PrivateInClass, _) => true,
        (Effective::PrivateInFile, Effective::PrivateInFile) => false,
        (Effective::PrivateInFile, _) => true,
    }
}

/// A member is no more visible than the classifier that contains it.
fn cap(member: Effective, container: &Effective) -> Effective {
    match container {
        Effective::Public => member,
        Effective::PrivateInClass => Effective::PrivateInClass,
        Effective::PrivateInFile => Effective::PrivateInFile,
        Effective::Internal => match member {
            Effective::Public | Effective::Protected(_) => Effective::Internal,
            other => other,
        },
        Effective::Protected(owner) => match member {
            Effective::Public => Effective::Protected(owner.clone()),
            other => other,
        },
    }
}

fn effective_visibility(index: &ResolvedModuleIndex, classifier: TypeName) -> Option<Effective> {
    let declaration = index.classifier_declaration(classifier)?;
    declared_effective(index, declaration)
}

fn declared_effective(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Option<Effective> {
    let header = index.declaration_header(declaration)?;
    let own = match header.visibility {
        Visibility::Private => {
            if header.owner.is_some() {
                Effective::PrivateInClass
            } else {
                Effective::PrivateInFile
            }
        }
        Visibility::Protected => {
            let owner = header
                .owner
                .and_then(|owner| index.declaration_name(owner))
                .unwrap_or("");
            Effective::Protected(simple_name(owner).to_string())
        }
        Visibility::Internal | Visibility::PackagePrivate => Effective::Internal,
        Visibility::Public => Effective::Public,
    };
    match header.owner {
        Some(owner) => {
            let owner = index.classifier_header(owner)?.classifier;
            Some(cap(own, &effective_visibility(index, owner)?))
        }
        None => Some(own),
    }
}

fn simple_name(source_name: &str) -> &str {
    source_name.rsplit('.').next().unwrap_or(source_name)
}

struct Exposure {
    symbol: Effective,
    name: String,
    from_argument: bool,
}

fn peel(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::DefinitelyNotNull(inner) => peel(inner),
        _ => ty,
    }
}

/// Exposures of every published typealias, in source order.
pub(in crate::resolve) fn exposed_typealias_reports(
    headers: &StreamedHeaderModule,
    index: &ResolvedModuleIndex,
) -> Vec<ExposedTypealiasReport> {
    let mut aliases = HashMap::default();
    for stub in headers
        .stubs
        .iter()
        .filter(|stub| stub.kind == crate::fir::DeclarationKind::TypeAlias)
    {
        let Some(header) = index.type_alias_header(stub.id) else {
            continue;
        };
        let formals = index
            .type_alias_substitution_formals(stub.id)
            .unwrap_or_default();
        aliases.insert(header.identity, (formals, header.expansion.get()));
    }
    let mut reports = Vec::new();
    for stub in headers
        .stubs
        .iter()
        .filter(|stub| stub.kind == crate::fir::DeclarationKind::TypeAlias)
    {
        let declaration = stub.id;
        let Some(header) = index.type_alias_header(declaration) else {
            continue;
        };
        let Some(syntax) = headers.syntax.declaration(declaration) else {
            continue;
        };
        let Some(span) = syntax.name_span else {
            continue;
        };
        let Some(alias_visibility) = declared_effective(index, declaration) else {
            continue;
        };
        let Some(exposure) = find_exposure(
            index,
            header.expansion.get(),
            &alias_visibility,
            false,
            &aliases,
            8,
        ) else {
            continue;
        };
        let relation = if exposure.from_argument {
            " argument"
        } else {
            ""
        };
        reports.push(ExposedTypealiasReport {
            declaration,
            source: stub.source,
            span,
            message: format!(
                "'{}' typealias exposes '{}' in expanded type{relation} '{}'.",
                alias_visibility.text(),
                exposure.symbol.text(),
                exposure.name
            ),
        });
    }
    reports.sort_by_key(|report| (report.source.raw(), report.span.lo));
    reports
}

fn classifier_exposure(
    index: &ResolvedModuleIndex,
    classifier: TypeName,
    alias: &Effective,
    from_argument: bool,
) -> Option<Exposure> {
    let symbol = effective_visibility(index, classifier)?;
    if !exposes(&symbol, alias) {
        return None;
    }
    let declaration = index.classifier_declaration(classifier)?;
    let source = index.declaration_name(declaration).unwrap_or("");
    Some(Exposure {
        symbol,
        name: simple_name(source).to_string(),
        from_argument,
    })
}

fn find_exposure(
    index: &ResolvedModuleIndex,
    ty: Ty,
    alias: &Effective,
    from_argument: bool,
    aliases: &HashMap<TypeName, (Vec<String>, Ty)>,
    fuel: u32,
) -> Option<Exposure> {
    if fuel == 0 {
        return None;
    }
    let peeled = peel(ty);
    let TyKind::Obj(name, arguments) = peeled.kind() else {
        return None;
    };
    if let Some(exposure) = classifier_exposure(index, name, alias, from_argument) {
        return Some(exposure);
    } else if let Some((formals, expansion)) = aliases.get(&name) {
        let expanded = if formals.len() == arguments.len() && !formals.is_empty() {
            let binds = formals
                .iter()
                .cloned()
                .zip(arguments.iter().copied())
                .collect::<HashMap<_, _>>();
            crate::types::ty_subst(*expansion, &binds)
        } else {
            *expansion
        };
        return find_exposure(index, expanded, alias, from_argument, aliases, fuel - 1);
    }
    for argument in arguments {
        if let Some(found) = find_exposure(index, *argument, alias, true, aliases, fuel - 1) {
            return Some(found);
        }
    }
    None
}
