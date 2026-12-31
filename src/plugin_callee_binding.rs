//! The KLIB symbol of each classpath declaration a plugin's returned IR calls.
//!
//! This is the binding step at the plugin boundary: it runs once per function, before any KLIB
//! body is built, and records the symbol and its kind in an [`ExternalCallees`] table. The KLIB
//! body lowering consumes that table and never searches the classpath or decides an ambiguity.
//!
//! The plugin names the declaration by its owner and its signature, as kotlinc's IR spells them.
//! That names the declaration but does not carry what kotlinc's mangled signature also records: a
//! type parameter's bounds, a class's `expect` flag, a companion member's placement. The
//! declaration is therefore found in the classpath's Kotlin metadata, and signed from that
//! metadata exactly as the KLIB's own serialized IR signs it. An identity that names no
//! declaration, or several, is refused.

use krusty_plugin_api::ir::{
    CallableIdentity, CallableKind, Callee, ClassName, Classifier, ExpressionIr, ExpressionKind,
    FunctionIr, LoopBodyIr, StatementIr, TypeArgument, TypeIdentity, TypeParameterOwner,
};

use crate::klib_lowering::ExternalCallees;
use crate::metadata::id_signature::{
    constructor_signature, member_property_accessor_signature, member_signature,
    metadata_class_signature, package_function_signature, package_property_accessor_signature,
    KlibPublicIdSignature, MetadataAccessor, MetadataClass, MetadataContainer, SignatureType,
    TypeView,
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
            // A type's annotations (kotlinc marks an extension function type, and a plugin may add
            // its own) are not part of a declaration's mangled signature, so they never tell two
            // declarations apart.
            nullable == identity.nullable
                && fq_name == class_fq_name(class)
                && arguments.len() == declared.len()
                && arguments
                    .iter()
                    .zip(declared)
                    .all(|(argument, ty)| argument_matches(argument, ty, callable, chain))
        }
        (
            Classifier::TypeParameter {
                owner,
                index,
                definitely_non_null: false,
            },
            TypeView::Parameter { id, nullable },
        ) => nullable == identity.nullable && chain.parameter_matches(callable, owner, *index, id),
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
        CallableKind::Function { name }
        | CallableKind::Property { name }
        | CallableKind::PropertySetter { name } => name.as_str(),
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

/// Bind every external callee `function` calls, or refuse the first identity that names no
/// declaration or several.
pub fn bind_external_callees(
    function: &FunctionIr,
    packages: &dyn ClasspathPackages,
) -> Result<ExternalCallees, String> {
    let mut table = ExternalCallees::none();
    for statement in function.body.iter().flat_map(|body| &body.statements) {
        match statement {
            StatementIr::Variable(variable) => {
                if let Some(initializer) = &variable.initializer {
                    bind_expression(&mut table, initializer, packages)?;
                }
            }
            StatementIr::Expression(expression) => {
                bind_expression(&mut table, expression, packages)?;
            }
        }
    }
    Ok(table)
}

fn bind_expression(
    table: &mut ExternalCallees,
    expression: &ExpressionIr,
    packages: &dyn ClasspathPackages,
) -> Result<(), String> {
    match &expression.kind {
        ExpressionKind::Constant(_)
        | ExpressionKind::GetValue(_)
        | ExpressionKind::GetImplicitArgument(_)
        | ExpressionKind::GetInitializerParameter(_)
        | ExpressionKind::GetUpdatedValue(..)
        | ExpressionKind::GetObject(_)
        | ExpressionKind::Break(_)
        | ExpressionKind::Continue(_) => Ok(()),
        ExpressionKind::Loop(loop_ir) => {
            bind_expression(table, &loop_ir.condition, packages)?;
            match &loop_ir.body {
                LoopBodyIr::Empty => Ok(()),
                LoopBodyIr::Expression(body) => bind_expression(table, body, packages),
                LoopBodyIr::Braced { statements, .. } => {
                    bind_statements(table, statements, packages)
                }
            }
        }
        ExpressionKind::SetValue { to: inner, .. }
        | ExpressionKind::Return(inner)
        | ExpressionKind::Throw(inner) => bind_expression(table, inner, packages),
        ExpressionKind::TypeOperator(operation) => {
            bind_expression(table, &operation.argument, packages)
        }
        ExpressionKind::InstanceInitializerCall | ExpressionKind::GetEnumValue { .. } => Ok(()),
        ExpressionKind::SetField(write) => {
            if let Some(receiver) = &write.receiver {
                bind_expression(table, receiver, packages)?;
            }
            bind_expression(table, &write.value, packages)
        }
        ExpressionKind::Call(call) | ExpressionKind::DelegatingConstructorCall(call) => {
            if let Callee::External(callee) = &call.callee {
                if table.symbol(callee).is_none() {
                    let symbol = link_callee(callee, packages)?;
                    table.insert((**callee).clone(), symbol);
                }
            }
            call.arguments
                .iter()
                .flatten()
                .try_for_each(|argument| bind_expression(table, argument, packages))
        }
        ExpressionKind::Block(block) => bind_statements(table, &block.statements, packages),
        ExpressionKind::StringConcatenation(parts) => parts
            .iter()
            .try_for_each(|part| bind_expression(table, part, packages)),
        ExpressionKind::FunctionExpression(lambda) => {
            bind_statements(table, &lambda.body.statements, packages)
        }
        ExpressionKind::When(when) => when.branches.iter().try_for_each(|branch| {
            bind_expression(table, &branch.condition, packages)?;
            bind_expression(table, &branch.result, packages)
        }),
        ExpressionKind::Try(try_expr) => {
            bind_expression(table, &try_expr.try_result, packages)?;
            for catch in &try_expr.catches {
                if let Some(init) = &catch.parameter.initializer {
                    bind_expression(table, init, packages)?;
                }
                bind_expression(table, &catch.result, packages)?;
            }
            if let Some(finally) = &try_expr.finally {
                bind_expression(table, finally, packages)?;
            }
            Ok(())
        }
    }
}

fn bind_statements(
    table: &mut ExternalCallees,
    statements: &[StatementIr],
    packages: &dyn ClasspathPackages,
) -> Result<(), String> {
    for statement in statements {
        match statement {
            StatementIr::Variable(variable) => {
                if let Some(initializer) = &variable.initializer {
                    bind_expression(table, initializer, packages)?;
                }
            }
            StatementIr::Expression(expression) => {
                bind_expression(table, expression, packages)?;
            }
        }
    }
    Ok(())
}

/// The symbol `callee` links to in the classpath's KLIB IR.
fn link_callee(
    callee: &CallableIdentity,
    packages: &dyn ClasspathPackages,
) -> Result<KlibIrSymbol, String> {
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
        link_member(callee, &package, packages, &fragments)?
    };
    Ok(symbol)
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
        CallableKind::Property { name } | CallableKind::PropertySetter { name } => {
            let setter = matches!(callee.kind, CallableKind::PropertySetter { .. });
            for fragment in fragments {
                let container = MetadataContainer {
                    package,
                    classes: &[],
                    native_interop_library: fragment.native_interop_library,
                };
                for property in &fragment.package.properties {
                    if setter && !property.is_var {
                        continue;
                    }
                    let shape = DeclaredShape {
                        formals: &property.formals,
                        contexts: &property.context_params,
                        receiver: property.receiver.as_ref(),
                        params: if setter {
                            std::slice::from_ref(&property.ty)
                        } else {
                            &[]
                        },
                    };
                    if &property.name == name && shape_matches(callee, &shape, &chain) {
                        let accessor = if setter {
                            MetadataAccessor::Setter
                        } else {
                            MetadataAccessor::Getter
                        };
                        matches.push((
                            KlibIrSignature::Accessor(
                                package_property_accessor_signature(container, property, accessor)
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

/// The metadata of the class at `classes` (outermost first) of `package` in `fragment`, with the
/// metadata of each class around it.
fn class_chain<'a>(
    fragment: &PackageFragment<'a>,
    package: &[String],
    classes: &[String],
) -> Option<Vec<&'a KotlinClass>> {
    let prefix = if package.is_empty() {
        String::new()
    } else {
        format!("{}/", package.join("/"))
    };
    (0..classes.len())
        .map(|depth| {
            fragment
                .package
                .classes
                .get(&format!("{prefix}{}", classes[..=depth].join(".")))
        })
        .collect()
}

/// `ty` with each type parameter of `substitution` replaced by its type.
fn substitute(ty: &KotlinType, substitution: &[(KotlinTypeParameterId, KotlinType)]) -> KotlinType {
    match ty {
        KotlinType::Param { id, nullable, .. } => {
            let Some((_, replacement)) = substitution.iter().find(|(parameter, _)| parameter == id)
            else {
                return ty.clone();
            };
            let mut replacement = replacement.clone();
            if *nullable {
                match &mut replacement {
                    KotlinType::Class { nullable, .. } | KotlinType::Param { nullable, .. } => {
                        *nullable = true;
                    }
                    _ => {}
                }
            }
            replacement
        }
        KotlinType::Class {
            internal,
            args,
            nullable,
            shape,
        } => KotlinType::Class {
            internal: internal.clone(),
            args: args
                .iter()
                .map(|arg| substitute(arg, substitution))
                .collect(),
            nullable: *nullable,
            shape: shape.clone(),
        },
        KotlinType::InProjection(inner) => {
            KotlinType::InProjection(Box::new(substitute(inner, substitution)))
        }
        KotlinType::OutProjection(inner) => {
            KotlinType::OutProjection(Box::new(substitute(inner, substitution)))
        }
        KotlinType::Dynamic | KotlinType::Star => ty.clone(),
    }
}

/// The members of a class `callee` names, declared by it or inherited from a supertype, whose
/// identity matches. A member inherited through a supertype keeps the member id of its declaration
/// under the named class's paths, as kotlinc's fake override does. The inherited member's types
/// are those of its declaration with the supertype's type arguments in place of its parameters.
struct MemberSearch<'a, 'b> {
    callee: &'a CallableIdentity,
    packages: &'a dyn ClasspathPackages,
    /// The class the callee names, and the classes around it.
    chain: &'a ClassChain<'b>,
    named: &'a KlibPublicIdSignature,
    matches: Vec<(KlibIrSignature, KlibIrSymbolKind)>,
}

impl MemberSearch<'_, '_> {
    fn declared(
        &mut self,
        members: &[crate::metadata::semantic::KotlinMember],
        container: MetadataContainer<'_>,
        substitution: &[(KotlinTypeParameterId, KotlinType)],
        inherited: bool,
    ) -> Result<bool, String> {
        let setter = matches!(self.callee.kind, CallableKind::PropertySetter { .. });
        let property = setter || matches!(self.callee.kind, CallableKind::Property { .. });
        let (CallableKind::Function { name }
        | CallableKind::Property { name }
        | CallableKind::PropertySetter { name }) = &self.callee.kind
        else {
            return Ok(false);
        };
        let mut found = false;
        for member in members {
            if &member.name != name || member.is_property != property || (setter && !member.is_var)
            {
                continue;
            }
            let contexts: Vec<KotlinType> = member
                .context_params
                .iter()
                .map(|ty| substitute(ty, substitution))
                .collect();
            let receiver = member
                .receiver
                .as_ref()
                .map(|ty| substitute(ty, substitution));
            // A setter's one parameter is the property's type.
            let params: Vec<KotlinType> = if setter {
                vec![substitute(&member.ret, substitution)]
            } else {
                member
                    .params
                    .iter()
                    .map(|ty| substitute(ty, substitution))
                    .collect()
            };
            let shape = DeclaredShape {
                formals: &member.formals,
                contexts: &contexts,
                receiver: receiver.as_ref(),
                params: &params,
            };
            if !shape_matches(self.callee, &shape, self.chain) {
                continue;
            }
            found = true;
            let signature = if property {
                let accessor = if setter {
                    MetadataAccessor::Setter
                } else {
                    MetadataAccessor::Getter
                };
                let getter = member_property_accessor_signature(container, member, accessor)
                    .map_err(error)?;
                KlibIrSignature::Accessor(if inherited {
                    getter
                        .as_member_of(self.named)
                        .ok_or("an inherited property without a name")?
                } else {
                    getter
                })
            } else {
                let function = member_signature(container, member).map_err(error)?;
                KlibIrSignature::Public(if inherited {
                    function
                        .as_member_of(self.named)
                        .ok_or("an inherited function without a name")?
                } else {
                    function
                })
            };
            let linked = (signature, KlibIrSymbolKind::Function);
            if !self.matches.contains(&linked) {
                self.matches.push(linked);
            }
        }
        Ok(found)
    }

    /// The nearest supertypes of `class` that declare a matching member, breadth first.
    fn inherited(&mut self, class: &KotlinClass) -> Result<(), String> {
        let mut pending: Vec<(KotlinType, Vec<(KotlinTypeParameterId, KotlinType)>)> = class
            .supertype_tys
            .iter()
            .map(|ty| (ty.clone(), Vec::new()))
            .collect();
        let mut visited = std::collections::HashSet::new();
        while !pending.is_empty() {
            let mut next = Vec::new();
            for (ty, outer) in pending {
                let KotlinType::Class { internal, args, .. } = substitute(&ty, &outer) else {
                    continue;
                };
                if !visited.insert(internal.clone()) {
                    continue;
                }
                let (package, classes) = match internal.rsplit_once('/') {
                    Some((package, classes)) => (
                        package.split('/').map(str::to_owned).collect::<Vec<_>>(),
                        classes,
                    ),
                    None => (Vec::new(), internal.as_str()),
                };
                let classes: Vec<String> = classes.split('.').map(str::to_owned).collect();
                for fragment in self.packages.fragments(&package) {
                    let Some(chain) = class_chain(&fragment, &package, &classes) else {
                        continue;
                    };
                    let declaring = chain[chain.len() - 1];
                    let substitution: Vec<(KotlinTypeParameterId, KotlinType)> = declaring
                        .type_params
                        .iter()
                        .zip(&args)
                        .map(|(parameter, argument)| (parameter.id, argument.clone()))
                        .collect();
                    let metadata: Vec<MetadataClass<'_>> = classes
                        .iter()
                        .zip(&chain)
                        .map(|(name, class)| MetadataClass::of(name, class))
                        .collect();
                    let container = MetadataContainer {
                        package: &package,
                        classes: &metadata,
                        native_interop_library: fragment.native_interop_library,
                    };
                    if !self.declared(&declaring.members, container, &substitution, true)? {
                        next.extend(
                            declaring
                                .supertype_tys
                                .iter()
                                .map(|ty| (ty.clone(), substitution.clone())),
                        );
                    }
                }
            }
            pending = next;
        }
        Ok(())
    }
}

fn link_member(
    callee: &CallableIdentity,
    package: &[String],
    packages: &dyn ClasspathPackages,
    fragments: &[PackageFragment<'_>],
) -> Result<KlibIrSymbol, String> {
    let mut matches: Vec<(KlibIrSignature, KlibIrSymbolKind)> = Vec::new();
    for fragment in fragments {
        let Some(classes) = class_chain(fragment, package, &callee.classes) else {
            continue;
        };
        let names = (0..callee.classes.len())
            .map(|depth| ClassName {
                package: callee.package.clone(),
                classes: callee.classes[..=depth].to_vec(),
            })
            .collect();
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
            CallableKind::Function { .. }
            | CallableKind::Property { .. }
            | CallableKind::PropertySetter { .. } => {
                let (own, around) = metadata.split_last().ok_or("a member without a class")?;
                let named = metadata_class_signature(
                    MetadataContainer {
                        classes: around,
                        ..container
                    },
                    *own,
                );
                let mut search = MemberSearch {
                    callee,
                    packages,
                    chain: &chain,
                    named: &named,
                    matches: Vec::new(),
                };
                if !search.declared(&class.members, container, &[], false)? {
                    search.inherited(class)?;
                }
                matches.extend(search.matches);
            }
        }
    }
    let (signature, kind) = single(matches, callee)?;
    Ok(KlibIrSymbol { kind, signature })
}

#[cfg(test)]
pub(crate) mod fixture {
    use super::*;
    use crate::klib::KlibArchive;
    use crate::metadata::semantic::parse_package_fragment_checked;
    use std::path::Path;

    /// kotlinc-native's library for `tests/fixtures/klib_signatures`.
    pub(crate) struct Fixture(Vec<(String, KotlinPackage)>);

    impl Fixture {
        pub(crate) fn open() -> Self {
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

    impl Fixture {
        /// The fragments of `package`, with every class keyed as a fragment of the root
        /// package keys it: by its name, without the package.
        pub(crate) fn into_root_package(self, package: &str) -> Vec<KotlinPackage> {
            let prefix = format!("{}/", package.replace('.', "/"));
            let unprefixed = |key: String| key.strip_prefix(&prefix).unwrap_or(&key).to_owned();
            self.0
                .into_iter()
                .filter(|(name, _)| name == package)
                .map(|(_, mut declared)| {
                    declared.classes = std::mem::take(&mut declared.classes)
                        .into_iter()
                        .map(|(key, class)| (unprefixed(key), class))
                        .collect();
                    declared.class_order = std::mem::take(&mut declared.class_order)
                        .into_iter()
                        .map(unprefixed)
                        .collect();
                    declared
                })
                .collect()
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
            classifier: Classifier::TypeParameter {
                owner,
                index,
                definitely_non_null: false,
            },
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
        link_callee(callee, &Fixture::open())
    }

    fn public(symbol: KlibIrSymbol) -> crate::metadata::id_signature::KlibPublicIdSignature {
        let KlibIrSignature::Public(signature) = symbol.signature else {
            panic!("a public signature: {:?}", symbol.signature);
        };
        signature
    }

    /// The fixture's declarations in the root package, which has no package segments.
    struct RootPackage(Vec<KotlinPackage>);

    impl ClasspathPackages for RootPackage {
        fn fragments(&self, package: &[String]) -> Vec<PackageFragment<'_>> {
            if package.is_empty() {
                self.0
                    .iter()
                    .map(|package| PackageFragment {
                        package,
                        native_interop_library: false,
                    })
                    .collect()
            } else {
                Vec::new()
            }
        }
    }

    fn root_link(callee: &CallableIdentity) -> Result<KlibIrSymbol, String> {
        let root = RootPackage(Fixture::open().into_root_package(PACKAGE));
        link_callee(callee, &root)
    }

    #[test]
    fn a_declaration_of_the_root_package_has_no_package_segments() {
        let mut bounded = function("bounded", &[]);
        bounded.package = String::new();
        bounded.type_parameters = 1;
        let a = || parameter(TypeParameterOwner::Callable, 0);
        bounded.value_parameters = vec![a(), a()];
        let signature = public(root_link(&bounded).unwrap());
        assert!(signature.package().segments().is_empty());
        assert_eq!(signature.declaration().segments(), ["bounded"]);
        assert_eq!(
            signature.member_id(),
            Some(mangled_id("bounded(0:0;0:0){0§<kotlin.Comparable<0:0>>}"))
        );
        let mut constructor = callee(CallableKind::Constructor, &["Derived"]);
        constructor.package = String::new();
        constructor.value_parameters = vec![class("kotlin", "String")];
        let signature = public(root_link(&constructor).unwrap());
        assert!(signature.package().segments().is_empty());
        assert_eq!(signature.declaration().segments(), ["Derived", "<init>"]);
    }

    #[test]
    fn a_member_of_a_nested_class_names_the_type_parameters_of_both_levels() {
        // `fun both(outer: T, inner: U)` of `Outer<T>.Inner<U>`.
        let class_name = |classes: &[&str]| ClassName {
            package: PACKAGE.to_string(),
            classes: classes.iter().map(ToString::to_string).collect(),
        };
        let mut both = function("both", &["Outer", "Inner"]);
        both.value_parameters = vec![
            parameter(TypeParameterOwner::Class(class_name(&["Outer"])), 0),
            parameter(
                TypeParameterOwner::Class(class_name(&["Outer", "Inner"])),
                0,
            ),
        ];
        let signature = public(link(&both).unwrap());
        assert_eq!(
            signature.declaration().segments(),
            ["Outer", "Inner", "both"]
        );
        assert_eq!(signature.member_id(), Some(mangled_id("both(2:0;1:0){}")));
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
    fn an_inherited_member_keeps_its_declarations_member_id_under_the_named_class() {
        // `Derived` inherits `Shape.describe()` and, through `Base<String>`, `Base<T>.label: T`.
        let describe = public(link(&function("describe", &["Derived"])).unwrap());
        assert_eq!(describe.declaration().segments(), ["Derived", "describe"]);
        assert_eq!(describe.member_id(), Some(mangled_id("describe(){}")));
        let label = callee(
            CallableKind::Property {
                name: "label".to_string(),
            },
            &["Derived"],
        );
        let KlibIrSignature::Accessor(getter) = link(&label).unwrap().signature else {
            panic!("an accessor signature");
        };
        assert_eq!(
            getter.property().declaration().segments(),
            ["Derived", "label"]
        );
    }

    #[test]
    fn a_type_annotation_does_not_change_which_declaration_an_identity_names() {
        let marked = |mut ty: TypeIdentity| {
            ty.annotations = vec![ClassName {
                package: "kotlin".to_string(),
                classes: vec!["ExtensionFunctionType".to_string()],
            }];
            ty
        };
        let mut plain = function("varargs", &[]);
        plain.value_parameters = vec![
            class("kotlin", "Int"),
            TypeIdentity {
                classifier: Classifier::Class {
                    class: ClassName {
                        package: "kotlin".to_string(),
                        classes: vec!["Array".to_string()],
                    },
                    arguments: vec![TypeArgument::Out(class("kotlin", "String"))],
                },
                nullable: false,
                annotations: Vec::new(),
            },
        ];
        let mut annotated = plain.clone();
        annotated.value_parameters[0] = marked(class("kotlin", "Int"));
        assert_eq!(link(&annotated).unwrap(), link(&plain).unwrap());
        // `fun <A : Comparable<A>> bounded(first: A, second: A)`, with an annotated type parameter.
        let a = || parameter(TypeParameterOwner::Callable, 0);
        let mut bounded = function("bounded", &[]);
        bounded.type_parameters = 1;
        bounded.value_parameters = vec![marked(a()), a()];
        assert_eq!(
            public(link(&bounded).unwrap()).member_id(),
            Some(mangled_id("bounded(0:0;0:0){0§<kotlin.Comparable<0:0>>}"))
        );
    }

    #[test]
    fn a_property_setter_links_its_setter_and_a_val_has_none() {
        let setter = |name: &str, classes: &[&str], ty: TypeIdentity| {
            let mut setter = callee(
                CallableKind::PropertySetter {
                    name: name.to_string(),
                },
                classes,
            );
            setter.value_parameters = vec![ty];
            setter
        };
        // `var counter: Int` at the top level, `var mutable: Int` of `Outer<T>`.
        for (name, classes) in [("counter", &[][..]), ("mutable", &["Outer"][..])] {
            let KlibIrSignature::Accessor(accessor) =
                link(&setter(name, classes, class("kotlin", "Int")))
                    .unwrap()
                    .signature
            else {
                panic!("an accessor signature");
            };
            assert_eq!(accessor.name(), format!("<set-{name}>"));
            assert_eq!(
                accessor.member_id(),
                mangled_id(&format!("<set-{name}>(kotlin.Int){{}}"))
            );
        }
        // The getter of the same property is another accessor.
        let KlibIrSignature::Accessor(getter) = link(&callee(
            CallableKind::Property {
                name: "counter".to_string(),
            },
            &[],
        ))
        .unwrap()
        .signature
        else {
            panic!("an accessor signature");
        };
        assert_eq!(getter.name(), "<get-counter>");
        // `val area` has no setter.
        assert_eq!(
            link(&setter("area", &["Derived"], class("kotlin", "Int"))).unwrap_err(),
            "a call to a classpath declaration `fixture.signatures.Derived.area` that no metadata declares"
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
