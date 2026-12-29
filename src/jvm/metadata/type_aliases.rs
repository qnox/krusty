//! Kotlin metadata typealias declarations and their source-level spelling templates.

pub(super) mod type_annotations;

use super::string_table::{resolve_class_name, resolve_string, Rec};
use super::{
    decode_metadata_type, flags_visibility, parse_type_class_name, type_param_bodies, MetaCtx,
    MetadataResult, MetadataTypeSource, TYPE_ALIAS_TYPE_PARAMETER_FIELD, VIS_PUBLIC,
};
use crate::fx_hash::HashMap;
use crate::metadata::decode::{parse_type_node, parse_type_param, ParsedTypeParam, Pb};
use crate::types::{type_name, ClassifierDeclarationName, Ty, TypeName};
use type_annotations::bind_type_annotations;

/// One public `typealias` from a file facade's `Package` metadata.
#[derive(krusty_core::canonical::Canonical, Clone, Debug, PartialEq)]
pub struct MetaTypeAlias {
    /// The alias's declaring identity (`package/Name`, or the classifier owner's path plus
    /// `/Name`). The classpath index keys this identity; it is not a rendered spelling.
    pub name: TypeName,
    /// The alias's own declaration container and exact source segment, when supplied by metadata.
    pub declaration_name: Option<ClassifierDeclarationName>,
    /// The expanded target's class internal name.
    pub target: String,
    /// The alias's own type-parameter names, in declaration order — the substitution domain.
    pub formals: Vec<String>,
    /// The target applied to its own arguments, with the alias's parameters as `Ty::TyParam`.
    /// Metadata decoding is authoritative: an alias is not published when this type cannot decode.
    pub expansion: Ty,
    /// How the right-hand side SPELLED the arguments it passes to its target — see
    /// [`crate::spelling`]. A consuming module inherits these into every use site's expansion.
    pub expansion_spelling: crate::spelling::Spelled,
}

/// Type aliases declared in a file facade's `Package` `@Metadata` (`typealias Alias = Real` →
/// `("Alias", "pkg/Real")`). Reads the `Package.typeAlias` entries (field 5) from the proto
/// directly: each alias's name (field 2, a string-table id) and its EXPANDED type (field 6, fully
/// resolved to the concrete class, so an alias chain collapses to the final class; falls back to
/// the immediate underlying type, field 4). This is robust where the older `d2` `$annotations`
/// heuristic was not — a file facade also carries annotated top-level properties whose
/// `$annotations` markers that heuristic would misread as aliases.
pub(super) fn decode_type_aliases(
    ctx: &MetaCtx,
    package: Option<&str>,
    this_class: TypeName,
    classifier_owner: bool,
    string_table: &[u8],
) -> MetadataResult<Vec<MetaTypeAlias>> {
    let owner = declaring_owner(package, this_class, classifier_owner);
    let declared_in = if classifier_owner {
        super::class_identity::class_declaration_name(ctx, string_table)?
            .map(|name| TypeAliasContainer::Classifier(name.identity()))
    } else {
        Some(TypeAliasContainer::Package(owner))
    };
    let field = if classifier_owner { 11 } else { 5 };
    let mut out = Vec::new();
    let records = ctx.records;
    let d2 = ctx.d2;
    let mut pb = Pb::new(ctx.msg);
    while !pb.at_end() {
        let Some(tag) = pb.varint() else { break };
        match (tag >> 3, tag & 7) {
            (candidate, 2) if candidate == field => {
                let Some(len) = pb.varint() else { break };
                let Some(body) = pb.bytes(len as usize) else {
                    break;
                };
                if let Some(alias) = parse_type_alias(owner, declared_in, body, records, d2)? {
                    // Key the alias by its FULL internal name — its DECLARING package plus the
                    // alias's simple name — so `kotlin/collections/ArrayList` is distinct from any
                    // other package's `ArrayList`. `resolve_type` looks it up by that identity, and
                    // an `import kotlin.test.Test` spells the DECLARED package, never the relocated
                    // one.
                    out.push(alias);
                }
            }
            (_, wire) => {
                if pb.skip(wire).is_none() {
                    break;
                }
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum TypeAliasContainer {
    Package(TypeName),
    Classifier(TypeName),
}

/// The semantic declaration owner of a package or classifier metadata typealias table.
fn declaring_owner(
    package: Option<&str>,
    this_class: TypeName,
    classifier_owner: bool,
) -> TypeName {
    // `@Metadata`'s `pn` is authoritative when `@JvmPackageName` moved a facade out of its source
    // package (`package kotlin.test` emitted under `kotlin/test/junit5/...`). Otherwise the class's
    // JVM package is the declaring package.
    if !classifier_owner {
        return package.map_or_else(|| this_class.namespace(), type_name);
    }

    // A classifier's classfile identity uses `$` for nested ownership. Typealias declarations live
    // in the source classifier namespace, so retain the already-parsed nested segments and publish
    // `pkg/Outer/Inner`, never a manufactured `pkg/Outer$Inner/Alias` classifier identity.
    let classifier = this_class;
    let mut segments = Vec::new();
    let mut current = classifier;
    while let Some(parent) = current.nested_owner() {
        segments.push(
            current
                .nested_segment_within(parent)
                .unwrap_or_else(|| current.nested_segment_ref()),
        );
        current = parent;
    }
    segments.push(current.segment_ref());
    segments.reverse();
    let mut owner = classifier.namespace();
    for segment in segments {
        owner = crate::types::type_name_child(owner, segment);
    }
    owner
}

/// Decode a public `TypeAlias` message → its name, the expanded/underlying class internal name,
/// and the EXPANSION TEMPLATE: the target applied to its own arguments, with the alias's parameters
/// left as `Ty::TyParam`. `typealias Lens<S, A> = PLens<S, S, A, A>` declares two parameters for a
/// four-parameter target, so a use site's arguments must be substituted into the template rather
/// than pasted onto the target — the template is the only place that mapping exists.
fn parse_type_alias(
    owner: TypeName,
    declared_in: Option<TypeAliasContainer>,
    body: &[u8],
    records: &[Rec],
    d2: &[String],
) -> MetadataResult<Option<MetaTypeAlias>> {
    let type_parameters = type_param_bodies(body, TYPE_ALIAS_TYPE_PARAMETER_FIELD)
        .into_iter()
        .map(parse_type_param)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(parse_type_alias_decoded(
        owner,
        declared_in,
        body,
        records,
        d2,
        type_parameters,
    ))
}

fn parse_type_alias_decoded(
    owner: TypeName,
    declared_in: Option<TypeAliasContainer>,
    body: &[u8],
    records: &[Rec],
    d2: &[String],
    type_parameters: Vec<ParsedTypeParam>,
) -> Option<MetaTypeAlias> {
    let mut pb = Pb::new(body);
    let mut flags = 6u64;
    let mut name_id: Option<u64> = None;
    let mut expanded_class: Option<u64> = None;
    let mut underlying_class: Option<u64> = None;
    let mut expanded_body: Option<&[u8]> = None;
    let mut underlying_body: Option<&[u8]> = None;
    while !pb.at_end() {
        let tag = pb.varint()?;
        match (tag >> 3, tag & 7) {
            (1, 0) => flags = pb.varint()?,
            (2, 0) => name_id = pb.varint(),
            (4, 2) => {
                let len = pb.varint()? as usize;
                let type_body = pb.bytes(len)?;
                underlying_class = parse_type_class_name(type_body);
                underlying_body = Some(type_body);
            }
            (6, 2) => {
                let len = pb.varint()? as usize;
                let type_body = pb.bytes(len)?;
                expanded_class = parse_type_class_name(type_body);
                expanded_body = Some(type_body);
            }
            (_, wire) => pb.skip(wire)?,
        }
    }
    if flags_visibility(flags) != VIS_PUBLIC {
        return None;
    }
    let simple_name = d2.get(name_id? as usize)?;
    let name = crate::types::type_name_child(owner, simple_name);
    let class_id = expanded_class.or(underlying_class)?;
    let internal = resolve_class_name(records, d2, class_id as usize)?;
    // The alias's OWN type parameters, by metadata id, so the expansion decodes their uses as
    // `TyParam` rather than as unknown classifiers.
    let mut parameters: HashMap<u64, String> = HashMap::default();
    let mut formals = Vec::new();
    for parameter in type_parameters {
        if let Some(parameter_name) = resolve_string(records, d2, parameter.name_id as usize) {
            parameters.insert(parameter.id, parameter_name.clone());
            formals.push(parameter_name);
        }
    }
    let expansion = expanded_body.or(underlying_body).and_then(|type_body| {
        decode_metadata_type(
            type_body,
            &MetadataTypeSource {
                type_table: None,
                records,
                d2,
                tparams: &parameters,
                bounds: &HashMap::default(),
            },
            false,
            0,
        )
    })?;
    // How the right-hand side SPELLED its arguments, so a use site in another module inherits the
    // abbreviation (`typealias CargoBox = PBox<Cargo, Cargo>` abbreviates both expanded arguments).
    // The expanded root's annotations are everything a use inherits: kotlinc already placed the
    // right-hand side's own and the ones IT inherited from an alias it names there, in order.
    let expansion_spelling = match expanded_body {
        Some(type_body) => {
            let node = parse_type_node(type_body)?;
            crate::spelling::Spelled {
                definitely_non_null: node.definitely_non_null,
                use_site_definitely_non_null: node.definitely_non_null,
                args: parse_type_argument_spellings(type_body, records, d2)?,
                annotations: bind_type_annotations(&node.annotations, records, d2)?
                    .into_iter()
                    .map(crate::spelling::TypeUseAnnotation::Checked)
                    .collect(),
                ..crate::spelling::Spelled::default()
            }
        }
        None => crate::spelling::Spelled::default(),
    };
    Some(MetaTypeAlias {
        name,
        declaration_name: declared_in.map(|container| match container {
            TypeAliasContainer::Package(package) => ClassifierDeclarationName::TopLevel {
                package,
                name: simple_name.as_str().into(),
            },
            TypeAliasContainer::Classifier(owner) => ClassifierDeclarationName::Nested {
                owner,
                name: simple_name.as_str().into(),
            },
        }),
        target: internal,
        formals,
        expansion,
        expansion_spelling,
    })
}

/// The `typealias` spellings and annotations recorded on a `Type`'s arguments. `None` when an
/// argument's annotation cannot be bound.
fn parse_type_argument_spellings(
    body: &[u8],
    records: &[Rec],
    d2: &[String],
) -> Option<Vec<crate::spelling::Spelled>> {
    let mut arguments = Vec::new();
    let mut pb = Pb::new(body);
    while !pb.at_end() {
        let tag = pb.varint()?;
        match (tag >> 3, tag & 7) {
            // Type.argument = 2, each an `Argument { projection = 1, type = 2 }`.
            (2, 2) => {
                let len = pb.varint()?;
                let argument = pb.bytes(len as usize)?;
                arguments.push(parse_argument_spelling(argument, records, d2)?);
            }
            (_, wire) => pb.skip(wire)?,
        }
    }
    if arguments.iter().all(crate::spelling::Spelled::is_none) {
        return Some(Vec::new());
    }
    Some(arguments)
}

/// One `Argument`'s spelling: its inner `Type`'s own abbreviation and annotations plus,
/// recursively, its arguments'.
fn parse_argument_spelling(
    body: &[u8],
    records: &[Rec],
    d2: &[String],
) -> Option<crate::spelling::Spelled> {
    let mut pb = Pb::new(body);
    while !pb.at_end() {
        let tag = pb.varint()?;
        match (tag >> 3, tag & 7) {
            (2, 2) => {
                let len = pb.varint()?;
                return type_spelling(pb.bytes(len as usize)?, records, d2);
            }
            (_, wire) => pb.skip(wire)?,
        }
    }
    Some(crate::spelling::Spelled::default())
}

/// A `Type`'s spelling: its own abbreviation and annotations plus, recursively, its arguments'.
/// `None` when an annotation cannot be bound.
pub(super) fn type_spelling(
    body: &[u8],
    records: &[Rec],
    d2: &[String],
) -> Option<crate::spelling::Spelled> {
    let node = parse_type_node(body)?;
    let (annotations, parameter_name) =
        occurrence_annotations(bind_type_annotations(&node.annotations, records, d2)?)?;
    Some(crate::spelling::Spelled {
        definitely_non_null: node.definitely_non_null,
        use_site_definitely_non_null: node.definitely_non_null,
        alias: parse_type_alias_name(body, records, d2),
        args: parse_type_argument_spellings(body, records, d2)?,
        annotations,
        parameter_name,
        ..crate::spelling::Spelled::default()
    })
}

/// Split the applications a `Type` records into those its occurrence wrote and the name of a
/// function-type parameter. The writer derives `@ExtensionFunctionType`,
/// `@ContextFunctionTypeParams` and a parameter's `@ParameterName` from the type's shape, so they
/// are not occurrence annotations; `@ParameterName` contributes its `name` argument instead. `None`
/// when a `@ParameterName` carries no string `name`, which kotlinc never writes.
fn occurrence_annotations(
    annotations: Vec<crate::types::ResolvedAnnotation>,
) -> Option<(Vec<crate::spelling::TypeUseAnnotation>, Option<Box<str>>)> {
    let shape = [
        type_name("kotlin/ExtensionFunctionType"),
        type_name("kotlin/ContextFunctionTypeParams"),
    ];
    let parameter_name_class = type_name("kotlin/ParameterName");
    let mut parameter_name = None;
    let mut written = Vec::new();
    for annotation in annotations {
        if annotation.annotation == parameter_name_class {
            let name = annotation
                .arguments
                .iter()
                .find_map(|(argument, value)| match value {
                    crate::types::AnnotationValue::String(name) if argument == "name" => {
                        name.as_str()
                    }
                    _ => None,
                })?;
            parameter_name = Some(name.into());
        } else if !shape.contains(&annotation.annotation) {
            written.push(crate::spelling::TypeUseAnnotation::Checked(annotation));
        }
    }
    Some((written, parameter_name))
}

/// The alias a `Type` was spelled as: its `abbreviated_type` (f13) and that message's
/// `type_alias_name` (f12), resolved to a fully-qualified identity.
pub(super) fn parse_type_alias_name(
    body: &[u8],
    records: &[Rec],
    d2: &[String],
) -> Option<TypeName> {
    let mut pb = Pb::new(body);
    while !pb.at_end() {
        let tag = pb.varint()?;
        match (tag >> 3, tag & 7) {
            (13, 2) => {
                let len = pb.varint()? as usize;
                let abbreviated = pb.bytes(len)?;
                let mut inner = Pb::new(abbreviated);
                while !inner.at_end() {
                    let tag = inner.varint()?;
                    match (tag >> 3, tag & 7) {
                        (12, 0) => {
                            let id = inner.varint()?;
                            return resolve_class_name(records, d2, id as usize)
                                .map(|name| type_name(&name));
                        }
                        (_, wire) => inner.skip(wire)?,
                    }
                }
                return None;
            }
            (_, wire) => pb.skip(wire)?,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const OMITTED_FLAGS: [u8; 6] = [0x10, 0x00, 0x32, 0x02, 0x30, 0x01];
    const INTERNAL_FLAGS: [u8; 8] = [0x08, 0x00, 0x10, 0x00, 0x32, 0x02, 0x30, 0x01];

    fn alias(
        owner: TypeName,
        declared_in: Option<TypeAliasContainer>,
        body: &[u8],
    ) -> Option<MetaTypeAlias> {
        parse_type_alias(
            owner,
            declared_in,
            body,
            &[],
            &["Alias".to_string(), "sample/Real".to_string()],
        )
        .expect("valid alias metadata")
    }

    #[test]
    fn visibility_and_package_owner_are_semantic_identities() {
        let public = alias(
            TypeName::ROOT,
            Some(TypeAliasContainer::Package(TypeName::ROOT)),
            &OMITTED_FLAGS,
        )
        .expect("public alias decodes");
        assert_eq!(public.name, type_name("Alias"));
        let packaged = alias(
            type_name("sample"),
            Some(TypeAliasContainer::Package(type_name("sample"))),
            &OMITTED_FLAGS,
        )
        .expect("public alias decodes");
        assert_eq!(packaged.name, type_name("sample/Alias"));
        assert_eq!(public.target, "sample/Real");
        assert!(public.formals.is_empty());
        assert_eq!(public.expansion, Ty::obj("sample/Real"));
        assert!(alias(
            TypeName::ROOT,
            Some(TypeAliasContainer::Package(TypeName::ROOT)),
            &INTERNAL_FLAGS,
        )
        .is_none());
    }

    #[test]
    fn nested_classifier_owner_uses_source_identity_not_classfile_spelling() {
        let owner = declaring_owner(None, type_name("sample/Outer$Middle$Inner"), true);
        assert_eq!(owner, type_name("sample/Outer/Middle/Inner"));
        let declared_owner =
            super::super::class_identity::metadata_classifier_name("sample/Outer.Middle.Inner");
        let decoded = alias(
            owner,
            Some(TypeAliasContainer::Classifier(declared_owner)),
            &OMITTED_FLAGS,
        )
        .expect("public nested alias decodes");
        assert_eq!(decoded.name, type_name("sample/Outer/Middle/Inner/Alias"));
        assert_eq!(
            decoded.declaration_name,
            Some(ClassifierDeclarationName::Nested {
                owner: declared_owner,
                name: "Alias".into(),
            })
        );
    }

    #[test]
    fn alias_declaration_names_follow_raw_metadata_containers_and_package_relocation() {
        let d2 = vec![
            "Alias$Name".into(),
            "alias_dependency/Real".into(),
            "alias_metadata/Host$Literal.Inner$Literal".into(),
        ];
        for (classifier, class_name, expected) in [
            (
                false,
                false,
                Some(ClassifierDeclarationName::TopLevel {
                    package: type_name("alias_relocated"),
                    name: "Alias$Name".into(),
                }),
            ),
            (
                true,
                true,
                Some(ClassifierDeclarationName::Nested {
                    owner: super::super::class_identity::metadata_classifier_name(
                        "alias_metadata/Host$Literal.Inner$Literal",
                    ),
                    name: "Alias$Name".into(),
                }),
            ),
            (true, false, None),
        ] {
            let mut message = Vec::new();
            if class_name {
                message.extend_from_slice(&[0x18, 0x02]);
            }
            message.extend_from_slice(&[if classifier { 0x5a } else { 0x2a }, 0x06]);
            message.extend_from_slice(&OMITTED_FLAGS);
            let ctx = MetaCtx {
                msg: &message,
                records: &[],
                d2: &d2,
                enclosing: &[],
            };
            let decoded = decode_type_aliases(
                &ctx,
                Some("alias_relocated"),
                type_name("physical/Carrier"),
                classifier,
                &[],
            )
            .unwrap();
            let identity = if classifier {
                type_name("physical/Carrier/Alias$Name")
            } else {
                type_name("alias_relocated/Alias$Name")
            };
            assert_eq!(
                decoded,
                vec![MetaTypeAlias {
                    name: identity,
                    declaration_name: expected,
                    target: "alias_dependency/Real".into(),
                    formals: Vec::new(),
                    expansion: Ty::obj("alias_dependency/Real"),
                    expansion_spelling: Default::default(),
                }]
            );
        }
    }
}
