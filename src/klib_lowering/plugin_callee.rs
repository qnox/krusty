//! The KLIB signature of a classpath declaration a plugin's returned IR calls.
//!
//! The plugin names the declaration by its owner and its signature, as kotlinc's IR spells them.
//! That names the declaration but does not carry what kotlinc's mangled signature also records: a
//! type parameter's bounds, a class's `expect` flag, a companion member's placement. The
//! declaration is therefore found in the classpath's Kotlin metadata, and signed from that
//! metadata exactly as the KLIB's own serialized IR signs it. An identity that names no
//! declaration, or several, is refused.

use krusty_plugin_api::ir::{
    CallableIdentity, CallableKind, ClassName, Classifier, TypeArgument, TypeIdentity,
    TypeParameterOwner,
};

use crate::metadata::id_signature::{
    constructor_signature, member_property_accessor_signature, member_signature,
    package_function_signature, package_property_accessor_signature, MetadataAccessor,
    MetadataClass, MetadataContainer, SignatureType, TypeView,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::metadata::semantic::{
    KotlinClass, KotlinPackage, KotlinType, KotlinTypeParameter, KotlinTypeParameterId,
};

/// One package fragment of a classpath library.
pub struct PackageFragment<'a> {
    pub package: &'a KotlinPackage,
    /// The library is a C-interop library, whose signatures are mangled differently.
    pub native_interop_library: bool,
}

/// The classpath's Kotlin metadata, by package.
pub trait ClasspathPackages {
    /// Every fragment of `package` on the classpath.
    fn fragments(&self, package: &[String]) -> Vec<PackageFragment<'_>>;
}

/// The classes around a callee, outermost first, each with its metadata.
struct ClassChain<'a> {
    names: Vec<ClassName>,
    classes: Vec<&'a KotlinClass>,
}

/// The declared shape of a callee: what its identity is compared with.
struct DeclaredShape<'a> {
    formals: &'a [KotlinTypeParameter],
    contexts: &'a [KotlinType],
    receiver: Option<&'a KotlinType>,
    params: &'a [KotlinType],
}

fn class_fq_name(class: &ClassName) -> String {
    let mut fq_name = class.package.clone();
    for name in &class.classes {
        if !fq_name.is_empty() {
            fq_name.push('.');
        }
        fq_name.push_str(name);
    }
    fq_name
}

impl ClassChain<'_> {
    fn parameter_matches(
        &self,
        callable: &[KotlinTypeParameter],
        owner: &TypeParameterOwner,
        index: u32,
        id: KotlinTypeParameterId,
    ) -> bool {
        let index = index as usize;
        let declared = match owner {
            TypeParameterOwner::Callable => callable.get(index),
            TypeParameterOwner::Class(name) => self
                .names
                .iter()
                .position(|candidate| candidate == name)
                .and_then(|depth| self.classes[depth].type_params.get(index)),
        };
        declared.is_some_and(|parameter| parameter.id == id)
    }
}

fn type_matches(
    identity: &TypeIdentity,
    ty: &KotlinType,
    callable: &[KotlinTypeParameter],
    chain: &ClassChain<'_>,
) -> bool {
    let Ok(view) = ty.view() else {
        return false;
    };
    match (&identity.classifier, view) {
        (
            Classifier::Class { class, arguments },
            TypeView::Class {
                fq_name,
                arguments: declared,
                nullable,
            },
        ) => {
            // kotlinc's IR marks an extension function type with its annotation, and no other
            // type of a KLIB's metadata carries one.
            let extension = matches!(ty, KotlinType::Class { shape, .. } if shape.receiver);
            let marker = ClassName {
                package: "kotlin".to_string(),
                classes: vec!["ExtensionFunctionType".to_string()],
            };
            let annotated = identity.annotations == [marker];
            nullable == identity.nullable
                && fq_name == class_fq_name(class)
                && (annotated == extension)
                && (extension || identity.annotations.is_empty())
                && arguments.len() == declared.len()
                && arguments
                    .iter()
                    .zip(declared)
                    .all(|(argument, ty)| argument_matches(argument, ty, callable, chain))
        }
        (Classifier::TypeParameter { owner, index }, TypeView::Parameter { id, nullable }) => {
            nullable == identity.nullable
                && identity.annotations.is_empty()
                && chain.parameter_matches(callable, owner, *index, id)
        }
        _ => false,
    }
}

fn argument_matches(
    argument: &TypeArgument,
    ty: &KotlinType,
    callable: &[KotlinTypeParameter],
    chain: &ClassChain<'_>,
) -> bool {
    match (argument, ty) {
        (TypeArgument::Star, KotlinType::Star) => true,
        (TypeArgument::In(inner), KotlinType::InProjection(declared))
        | (TypeArgument::Out(inner), KotlinType::OutProjection(declared)) => {
            type_matches(inner, declared, callable, chain)
        }
        (TypeArgument::Invariant(inner), KotlinType::Class { .. } | KotlinType::Param { .. }) => {
            type_matches(inner, ty, callable, chain)
        }
        _ => false,
    }
}

fn types_match(
    identities: &[TypeIdentity],
    declared: &[KotlinType],
    callable: &[KotlinTypeParameter],
    chain: &ClassChain<'_>,
) -> bool {
    identities.len() == declared.len()
        && identities
            .iter()
            .zip(declared)
            .all(|(identity, ty)| type_matches(identity, ty, callable, chain))
}

fn shape_matches(
    callee: &CallableIdentity,
    shape: &DeclaredShape<'_>,
    chain: &ClassChain<'_>,
) -> bool {
    shape.formals.len() == callee.type_parameters as usize
        && types_match(
            &callee.context_parameters,
            shape.contexts,
            shape.formals,
            chain,
        )
        && match (&callee.extension_receiver, shape.receiver) {
            (None, None) => true,
            (Some(identity), Some(ty)) => type_matches(identity, ty, shape.formals, chain),
            _ => false,
        }
        && types_match(&callee.value_parameters, shape.params, shape.formals, chain)
}

/// What a callee links to: the signature, and the kind of symbol it names.
pub(super) struct Linked {
    pub symbol: KlibIrSymbol,
}

fn single<T>(mut matches: Vec<T>, callee: &CallableIdentity) -> Result<T, String> {
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => Err(format!(
            "a call to a classpath declaration `{}` that no metadata declares",
            describe(callee)
        )),
        _ => Err(format!(
            "a call to a classpath declaration `{}` that several declare",
            describe(callee)
        )),
    }
}

fn describe(callee: &CallableIdentity) -> String {
    let name = match &callee.kind {
        CallableKind::Function { name } | CallableKind::Property { name } => name.as_str(),
        CallableKind::Constructor => "<init>",
    };
    let mut path = callee.package.clone();
    for segment in callee.classes.iter().map(String::as_str).chain([name]) {
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(segment);
    }
    path
}

fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The symbol `callee` links to in the classpath's KLIB IR.
pub(super) fn link_callee(
    callee: &CallableIdentity,
    packages: &dyn ClasspathPackages,
) -> Result<Linked, String> {
    let package: Vec<String> = callee
        .package
        .split('.')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    let fragments = packages.fragments(&package);
    let symbol = if callee.classes.is_empty() {
        link_top_level(callee, &package, &fragments)?
    } else {
        link_member(callee, &package, &fragments)?
    };
    Ok(Linked { symbol })
}

fn link_top_level(
    callee: &CallableIdentity,
    package: &[String],
    fragments: &[PackageFragment<'_>],
) -> Result<KlibIrSymbol, String> {
    let chain = ClassChain {
        names: Vec::new(),
        classes: Vec::new(),
    };
    let mut matches = Vec::new();
    match &callee.kind {
        CallableKind::Constructor => return Err("a constructor without a class".to_string()),
        CallableKind::Function { name } => {
            for fragment in fragments {
                let container = MetadataContainer {
                    package,
                    classes: &[],
                    native_interop_library: fragment.native_interop_library,
                };
                for function in &fragment.package.functions {
                    let Some((contexts, params)) =
                        function.params.split_at_checked(function.context_count)
                    else {
                        continue;
                    };
                    let shape = DeclaredShape {
                        formals: &function.formals,
                        contexts,
                        receiver: function.receiver.as_ref(),
                        params,
                    };
                    if &function.name == name && shape_matches(callee, &shape, &chain) {
                        matches.push((
                            KlibIrSignature::Public(
                                package_function_signature(container, function).map_err(error)?,
                            ),
                            KlibIrSymbolKind::Function,
                        ));
                    }
                }
            }
        }
        CallableKind::Property { name } => {
            for fragment in fragments {
                let container = MetadataContainer {
                    package,
                    classes: &[],
                    native_interop_library: fragment.native_interop_library,
                };
                for property in &fragment.package.properties {
                    let shape = DeclaredShape {
                        formals: &property.formals,
                        contexts: &property.context_params,
                        receiver: property.receiver.as_ref(),
                        params: &[],
                    };
                    if &property.name == name && shape_matches(callee, &shape, &chain) {
                        matches.push((
                            KlibIrSignature::Accessor(
                                package_property_accessor_signature(
                                    container,
                                    property,
                                    MetadataAccessor::Getter,
                                )
                                .map_err(error)?,
                            ),
                            KlibIrSymbolKind::Function,
                        ));
                    }
                }
            }
        }
    }
    let (signature, kind) = single(matches, callee)?;
    Ok(KlibIrSymbol { kind, signature })
}

fn link_member(
    callee: &CallableIdentity,
    package: &[String],
    fragments: &[PackageFragment<'_>],
) -> Result<KlibIrSymbol, String> {
    let prefix = if package.is_empty() {
        String::new()
    } else {
        format!("{}/", package.join("/"))
    };
    let mut matches: Vec<(KlibIrSignature, KlibIrSymbolKind)> = Vec::new();
    for fragment in fragments {
        let mut names = Vec::new();
        let mut classes = Vec::new();
        for depth in 0..callee.classes.len() {
            let key = format!("{prefix}{}", callee.classes[..=depth].join("."));
            let Some(class) = fragment.package.classes.get(&key) else {
                break;
            };
            names.push(ClassName {
                package: callee.package.clone(),
                classes: callee.classes[..=depth].to_vec(),
            });
            classes.push(class);
        }
        if classes.len() != callee.classes.len() {
            continue;
        }
        let metadata: Vec<MetadataClass<'_>> = callee
            .classes
            .iter()
            .zip(&classes)
            .map(|(name, class)| MetadataClass::of(name, class))
            .collect();
        let container = MetadataContainer {
            package,
            classes: &metadata,
            native_interop_library: fragment.native_interop_library,
        };
        let chain = ClassChain { names, classes };
        let class = chain.classes[chain.classes.len() - 1];
        match &callee.kind {
            CallableKind::Constructor => {
                for constructor in &class.constructors {
                    let shape = DeclaredShape {
                        formals: &[],
                        contexts: &[],
                        receiver: None,
                        params: &constructor.params,
                    };
                    if shape_matches(callee, &shape, &chain) {
                        matches.push((
                            KlibIrSignature::Public(
                                constructor_signature(container, constructor).map_err(error)?,
                            ),
                            KlibIrSymbolKind::Constructor,
                        ));
                    }
                }
            }
            CallableKind::Function { name } | CallableKind::Property { name } => {
                let property = matches!(callee.kind, CallableKind::Property { .. });
                for member in &class.members {
                    if &member.name != name || member.is_property != property {
                        continue;
                    }
                    let shape = DeclaredShape {
                        formals: &member.formals,
                        contexts: &member.context_params,
                        receiver: member.receiver.as_ref(),
                        params: &member.params,
                    };
                    if !shape_matches(callee, &shape, &chain) {
                        continue;
                    }
                    let signature = if property {
                        KlibIrSignature::Accessor(
                            member_property_accessor_signature(
                                container,
                                member,
                                MetadataAccessor::Getter,
                            )
                            .map_err(error)?,
                        )
                    } else {
                        KlibIrSignature::Public(member_signature(container, member).map_err(error)?)
                    };
                    matches.push((signature, KlibIrSymbolKind::Function));
                }
            }
        }
    }
    let (signature, kind) = single(matches, callee)?;
    Ok(KlibIrSymbol { kind, signature })
}

#[cfg(test)]
pub(super) mod fixture {
    use super::*;
    use crate::klib::KlibArchive;
    use crate::metadata::semantic::parse_package_fragment_checked;
    use std::path::Path;

    /// kotlinc-native's library for `tests/fixtures/klib_signatures`.
    pub(in crate::klib_lowering) struct Fixture(Vec<(String, KotlinPackage)>);

    impl Fixture {
        pub(in crate::klib_lowering) fn open() -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/klib_signatures/signatures.klib");
            let archive = KlibArchive::open(&path).expect("the signature fixture KLIB opens");
            Fixture(
                archive
                    .package_fragments()
                    .into_iter()
                    .map(|fragment| {
                        let bytes = archive.read(&fragment.entry).expect("fragment reads");
                        (
                            fragment.package_fqname,
                            parse_package_fragment_checked(&bytes).expect("fragment decodes"),
                        )
                    })
                    .collect(),
            )
        }
    }

    impl ClasspathPackages for Fixture {
        fn fragments(&self, package: &[String]) -> Vec<PackageFragment<'_>> {
            self.0
                .iter()
                .filter(|(name, _)| *name == package.join("."))
                .map(|(_, package)| PackageFragment {
                    package,
                    native_interop_library: false,
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::Fixture;
    use super::*;
    use crate::metadata::id_signature::mangled_id;

    const PACKAGE: &str = "fixture.signatures";

    fn class(package: &str, name: &str) -> TypeIdentity {
        TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: package.to_string(),
                    classes: vec![name.to_string()],
                },
                arguments: Vec::new(),
            },
            nullable: false,
            annotations: Vec::new(),
        }
    }

    fn parameter(owner: TypeParameterOwner, index: u32) -> TypeIdentity {
        TypeIdentity {
            classifier: Classifier::TypeParameter { owner, index },
            nullable: false,
            annotations: Vec::new(),
        }
    }

    fn callee(kind: CallableKind, classes: &[&str]) -> CallableIdentity {
        CallableIdentity {
            kind,
            package: PACKAGE.to_string(),
            classes: classes.iter().map(ToString::to_string).collect(),
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: Vec::new(),
        }
    }

    fn function(name: &str, classes: &[&str]) -> CallableIdentity {
        callee(
            CallableKind::Function {
                name: name.to_string(),
            },
            classes,
        )
    }

    fn link(callee: &CallableIdentity) -> Result<KlibIrSymbol, String> {
        link_callee(callee, &Fixture::open()).map(|linked| linked.symbol)
    }

    fn public(symbol: KlibIrSymbol) -> crate::metadata::id_signature::KlibPublicIdSignature {
        let KlibIrSignature::Public(signature) = symbol.signature else {
            panic!("a public signature: {:?}", symbol.signature);
        };
        signature
    }

    #[test]
    fn a_generic_function_is_signed_with_the_bounds_its_metadata_declares() {
        // `fun <A : Comparable<A>> bounded(first: A, second: A): A`
        let mut bounded = function("bounded", &[]);
        bounded.type_parameters = 1;
        let a = || parameter(TypeParameterOwner::Callable, 0);
        bounded.value_parameters = vec![a(), a()];
        let signature = public(link(&bounded).unwrap());
        assert_eq!(signature.declaration().segments(), ["bounded"]);
        assert_eq!(
            signature.member_id(),
            Some(mangled_id("bounded(0:0;0:0){0§<kotlin.Comparable<0:0>>}"))
        );
    }

    #[test]
    fn a_member_names_the_type_parameter_of_its_own_class_or_of_the_callable() {
        let outer = || ClassName {
            package: PACKAGE.to_string(),
            classes: vec!["Outer".to_string()],
        };
        // `fun <T> shadow(value: T): T` and `fun keep(value: T): T` of `Outer<T>`.
        let mut shadow = function("shadow", &["Outer"]);
        shadow.type_parameters = 1;
        shadow.value_parameters = vec![parameter(TypeParameterOwner::Callable, 0)];
        let mut keep = function("keep", &["Outer"]);
        keep.value_parameters = vec![parameter(TypeParameterOwner::Class(outer()), 0)];
        assert_eq!(
            public(link(&shadow).unwrap()).member_id(),
            Some(mangled_id("shadow(0:0){0§<kotlin.Any?>}"))
        );
        assert_eq!(
            public(link(&keep).unwrap()).member_id(),
            Some(mangled_id("keep(1:0){}"))
        );
        // A callee that names the class's parameter where the declaration has its own is another
        // declaration, and none is declared.
        shadow.value_parameters = vec![parameter(TypeParameterOwner::Class(outer()), 0)];
        assert_eq!(
            link(&shadow).unwrap_err(),
            "a call to a classpath declaration `fixture.signatures.Outer.shadow` that no metadata declares"
        );
    }

    #[test]
    fn a_constructor_links_as_a_constructor_symbol() {
        let mut constructor = callee(CallableKind::Constructor, &["Derived"]);
        constructor.value_parameters = vec![class("kotlin", "String")];
        let symbol = link(&constructor).unwrap();
        assert_eq!(symbol.kind, KlibIrSymbolKind::Constructor);
        let signature = public(symbol);
        assert_eq!(signature.declaration().segments(), ["Derived", "<init>"]);
        assert_eq!(
            signature.member_id(),
            Some(mangled_id("<init>(kotlin.String){}"))
        );
    }

    #[test]
    fn a_property_links_its_getter() {
        let area = callee(
            CallableKind::Property {
                name: "area".to_string(),
            },
            &["Derived"],
        );
        let KlibIrSignature::Accessor(getter) = link(&area).unwrap().signature else {
            panic!("an accessor signature");
        };
        assert_eq!(
            getter.property().declaration().segments(),
            ["Derived", "area"]
        );
        let top_level = callee(
            CallableKind::Property {
                name: "contextual".to_string(),
            },
            &[],
        );
        let mut top_level = top_level;
        top_level.context_parameters = vec![class("kotlin", "String")];
        let KlibIrSignature::Accessor(getter) = link(&top_level).unwrap().signature else {
            panic!("an accessor signature");
        };
        assert_eq!(getter.property().declaration().segments(), ["contextual"]);
    }

    #[test]
    fn a_vararg_function_is_named_by_its_array_parameter() {
        let mut varargs = function("varargs", &[]);
        let array = TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".to_string(),
                    classes: vec!["Array".to_string()],
                },
                arguments: vec![TypeArgument::Out(class("kotlin", "String"))],
            },
            nullable: false,
            annotations: Vec::new(),
        };
        varargs.value_parameters = vec![class("kotlin", "Int"), array];
        assert_eq!(
            public(link(&varargs).unwrap()).member_id(),
            Some(mangled_id(
                "varargs(kotlin.Int;kotlin.Array<out|kotlin.String>...){}"
            ))
        );
    }

    #[test]
    fn an_identity_that_names_no_declaration_is_refused() {
        let mut wrong = function("bounded", &[]);
        wrong.value_parameters = vec![class("kotlin", "Int")];
        assert_eq!(
            link(&wrong).unwrap_err(),
            "a call to a classpath declaration `fixture.signatures.bounded` that no metadata declares"
        );
        let constructor = callee(CallableKind::Constructor, &[]);
        assert_eq!(
            link(&constructor).unwrap_err(),
            "a constructor without a class"
        );
    }
}
