//! The runtime declarations native plugins' generated code calls, frozen by resolution.
//!
//! A plugin declares up front which runtime functions it may call ([`RuntimeRequirement`]: the
//! declaring package or classifier, the name and the exact signature). Resolution reads those
//! declarations from the provider once, while the compilation's symbols are built, and selects each
//! requirement's one overload there. The handoff then only looks the selection up: it never queries
//! a provider or chooses among overloads, and a request for a function no plugin declared is an
//! error.

use crate::fir::{ExternalCallableId, SourceFileId};
use crate::libraries::{Callables, FnKind, FunctionInfo, InlineKind, PropKind};
use crate::plugins::runtime_declarations::{
    BoundRuntimeFunction, OverloadDeclaration, RuntimeDeclaration, RuntimeFunction,
    RuntimeOverload, RuntimeOverloads, RuntimeRequirement,
};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{
    ty_canonicalize_params, ty_map_symbols, ty_without_type_use_annotations, Ty, TyKind, TypeName,
    Visibility,
};
use std::cell::RefCell;
use std::collections::HashMap;

/// The runtime function each requirement selected among the provider's declarations, or why none
/// could be.
#[derive(Default)]
pub(crate) struct PluginRuntimeInventory {
    selected: HashMap<RuntimeRequirement, Result<BoundRuntimeFunction, String>>,
    overloads: HashMap<RuntimeOverloads, Vec<RuntimeOverload>>,
}

impl PluginRuntimeInventory {
    /// Select every requirement's declaration from `source`, the only time the provider is asked.
    /// Each declaring package or classifier is queried once, however many signatures it is asked for.
    pub(super) fn freeze(source: &dyn SymbolSource, required: &[RuntimeRequirement]) -> Self {
        let mut declared: HashMap<(RuntimeDeclaration, &str), Vec<Declared>> = HashMap::new();
        let mut selected = HashMap::new();
        for requirement in required {
            if selected.contains_key(requirement) {
                continue;
            }
            let overloads = declared
                .entry((requirement.declaration, requirement.name))
                .or_insert_with(|| declared_overloads(source, requirement));
            selected.insert(requirement.clone(), select(overloads, requirement));
        }
        Self {
            selected,
            overloads: HashMap::new(),
        }
    }

    /// Read every overload of each function a plugin chooses among at the handoff, from what the
    /// module declares and from its dependencies.
    pub(super) fn with_overloads(
        mut self,
        sources: [&dyn SymbolSource; 2],
        required: &[RuntimeOverloads],
    ) -> Self {
        for requirement in required {
            let overloads = sources
                .iter()
                .flat_map(|source| declared_top_level(*source, requirement))
                .collect();
            self.overloads.insert(requirement.clone(), overloads);
        }
        self
    }

    /// The overloads frozen for `package.name`.
    pub(crate) fn overloads(&self, package: TypeName, name: &str) -> Vec<RuntimeOverload> {
        self.overloads
            .get(&RuntimeOverloads {
                package,
                name: name.to_string(),
            })
            .cloned()
            .unwrap_or_default()
    }

    /// The selection frozen for a plugin's runtime contract.
    pub(crate) fn select(
        &self,
        function: &RuntimeFunction,
    ) -> Result<BoundRuntimeFunction, String> {
        self.selected
            .get(&function.requirement())
            .cloned()
            .unwrap_or_else(|| {
                Err(format!(
                    "`{}` was not declared by an enabled plugin as a runtime function it calls",
                    function.described()
                ))
            })
    }
}

/// The top-level functions `source` declares that a plugin may call in place of one another: a
/// generic or suspending one is called differently, so it is none of them.
fn declared_top_level(
    source: &dyn SymbolSource,
    requirement: &RuntimeOverloads,
) -> Vec<RuntimeOverload> {
    source
        .symbols(
            SymbolNamespace::Package(requirement.package),
            &requirement.name,
        )
        .callables
        .functions()
        .iter()
        .filter(|candidate| {
            candidate.kind == FnKind::TopLevel
                && !candidate.flags.deprecated_hidden
                && !candidate.flags.suspend
                && candidate
                    .generic_sig
                    .as_ref()
                    .is_none_or(|signature| signature.formals.is_empty())
        })
        .filter_map(|candidate| {
            let declaration = match candidate.callable.external_identity {
                Some(identity) => OverloadDeclaration::Dependency(identity),
                None => OverloadDeclaration::Module {
                    declaration: candidate.stable_declaration?,
                    private_to: (candidate.visibility == Visibility::Private)
                        .then_some(candidate.source_key?.0)
                        .map(SourceFileId::from_raw),
                },
            };
            Some(RuntimeOverload {
                declaration,
                params: candidate.callable.params.to_vec(),
                ret: declared_result(candidate),
                inline: candidate.flags.inline != InlineKind::None,
            })
        })
        .collect()
}

/// One overload the provider declares for a required runtime function.
struct Declared {
    deprecated_hidden: bool,
    /// The declaration's type parameters, in declared order.
    formals: Vec<crate::types::TyParamName>,
    params: Vec<Ty>,
    ret: Ty,
    identity: Option<ExternalCallableId>,
    /// Where the declaration takes its extension receiver among `params`, for a function.
    extension_receiver_position: Option<u32>,
}

fn declared_overloads(
    source: &dyn SymbolSource,
    requirement: &RuntimeRequirement,
) -> Vec<Declared> {
    if let RuntimeDeclaration::MemberGetter(owner) = requirement.declaration {
        return declared_getters(source, owner, requirement.name);
    }
    if let RuntimeDeclaration::PackageExtensionGetter(package) = requirement.declaration {
        return declared_extension_getters(source, package, requirement.name);
    }
    let (declared, kind) = match requirement.declaration {
        // A package declares its top-level functions in its own namespace.
        RuntimeDeclaration::Package(package) => (
            source
                .symbols(SymbolNamespace::Package(package), requirement.name)
                .callables
                .clone(),
            FnKind::TopLevel,
        ),
        // A package's top-level extension functions are its callables of the extension kind.
        RuntimeDeclaration::PackageExtension(package) => (
            source
                .symbols(SymbolNamespace::Package(package), requirement.name)
                .callables
                .clone(),
            FnKind::Extension,
        ),
        // A classifier's members are its normalized declared callables.
        RuntimeDeclaration::Member(owner) => (
            source
                .classifier(owner)
                .and_then(|classifier| classifier.declared_callables.get(requirement.name).cloned())
                .unwrap_or(Callables::None),
            FnKind::Member,
        ),
        RuntimeDeclaration::MemberGetter(_) | RuntimeDeclaration::PackageExtensionGetter(_) => {
            unreachable!("a property getter is answered before the function kinds")
        }
        // A classifier's static functions take no receiver: they live in its namespace.
        RuntimeDeclaration::Static(owner) => (
            source
                .symbols(SymbolNamespace::Classifier(owner), requirement.name)
                .callables
                .clone(),
            FnKind::TopLevel,
        ),
        RuntimeDeclaration::Constructor(owner) => return constructor_overloads(source, owner),
    };
    declared
        .functions()
        .iter()
        .filter(|candidate| candidate.kind == kind)
        .map(|candidate| Declared {
            deprecated_hidden: candidate.flags.deprecated_hidden,
            formals: candidate
                .generic_sig
                .as_ref()
                .map(|signature| signature.formals.clone())
                .unwrap_or_default(),
            params: candidate.callable.params.to_vec(),
            ret: declared_result(candidate),
            identity: candidate.callable.external_identity,
            extension_receiver_position: (kind == FnKind::Extension)
                .then(|| u32::try_from(candidate.callable.context_count).ok())
                .flatten(),
        })
        .collect()
}

/// The result a function declares: the one its generic signature records, which every provider
/// normalizes over the declaration's own type parameters (`fun <T> remember(...): T` is `T`). A
/// provider's call-site `ret` may be its target's erasure of it, which a requirement never spells.
fn declared_result(candidate: &FunctionInfo) -> Ty {
    candidate
        .generic_sig
        .as_ref()
        .map_or(candidate.callable.ret, |signature| signature.ret)
}

/// A declaration signature up to consistent renaming of its type variables. Comparing the complete
/// parameter and result sequence preserves links between occurrences of the same formal, even when
/// several different formals have equal bounds. Type-use annotations do not distinguish types.
fn alpha_signature(params: &[Ty], result: Ty) -> Vec<Ty> {
    let components = params.iter().copied().chain([result]);
    let formals = RefCell::new(Vec::new());
    for ty in components.clone() {
        ty_map_symbols(ty, &|symbol, bound| {
            if let TyKind::TyParam(name, _) = symbol.kind() {
                let mut formals = formals.borrow_mut();
                if !formals.contains(&name) {
                    formals.push(name);
                }
            }
            symbol.with_symbol_bound(bound)
        });
    }
    let formals = formals.into_inner();
    components
        .map(|ty| ty_without_type_use_annotations(ty_canonicalize_params(ty, &formals)))
        .collect()
}

/// The getters of the member properties `owner` declares under `name`.
fn declared_getters(source: &dyn SymbolSource, owner: TypeName, name: &str) -> Vec<Declared> {
    let (_, properties) = source
        .classifier(owner)
        .and_then(|classifier| classifier.declared_callables.get(name).cloned())
        .unwrap_or(Callables::None)
        .into_parts();
    properties
        .overloads
        .iter()
        .filter(|property| property.kind == PropKind::Member)
        .map(|property| Declared {
            deprecated_hidden: property.deprecated_hidden,
            formals: property.formals.clone(),
            params: property.getter.params.to_vec(),
            ret: property.ty,
            identity: property.getter.external_identity,
            extension_receiver_position: None,
        })
        .collect()
}

/// The getters of the top-level extension properties `package` declares under `name`; each one's
/// declared parameter is its receiver.
fn declared_extension_getters(
    source: &dyn SymbolSource,
    package: TypeName,
    name: &str,
) -> Vec<Declared> {
    let (_, properties) = source
        .symbols(SymbolNamespace::Package(package), name)
        .callables
        .clone()
        .into_parts();
    properties
        .overloads
        .iter()
        .filter(|property| property.kind == PropKind::Extension)
        .map(|property| Declared {
            deprecated_hidden: property.deprecated_hidden,
            formals: property.formals.clone(),
            params: property.getter.params.to_vec(),
            ret: property.ty,
            identity: property.getter.external_identity,
            extension_receiver_position: None,
        })
        .collect()
}

/// A classifier's constructors, normalized by its provider.
fn constructor_overloads(source: &dyn SymbolSource, owner: TypeName) -> Vec<Declared> {
    source
        .classifier(owner)
        .map(|classifier| {
            classifier
                .constructors
                .iter()
                .map(|constructor| Declared {
                    deprecated_hidden: constructor.deprecated_hidden(),
                    formals: Vec::new(),
                    params: constructor.params.clone(),
                    ret: Ty::obj_name(owner),
                    identity: constructor.external_identity,
                    extension_receiver_position: None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The one overload with the requirement's exact signature.
fn select(
    overloads: &[Declared],
    requirement: &RuntimeRequirement,
) -> Result<BoundRuntimeFunction, String> {
    let described = || {
        RuntimeFunction {
            declaration: requirement.declaration,
            name: requirement.name,
            params: requirement.params.clone(),
            ret: requirement.ret,
            appended: Vec::new(),
        }
        .described()
    };
    let required = alpha_signature(&requirement.params, requirement.ret);
    let mut candidates = overloads.iter().filter(|overload| {
        !overload.deprecated_hidden
            && overload.params.len() == requirement.params.len()
            && alpha_signature(&overload.params, overload.ret)
                .into_iter()
                .zip(&required)
                .all(|(declared, &required)| declares(declared, required))
    });
    let (Some(candidate), None) = (candidates.next(), candidates.next()) else {
        return Err(format!(
            "the runtime on the classpath declares no single `{}`",
            described()
        ));
    };
    let target = candidate
        .identity
        .ok_or_else(|| format!("`{}` has no dependency identity", described()))?;
    // A generic declaration is bound at its own signature, so a call's type arguments name its
    // type parameters, not the spelling the requirement used for them.
    if candidate.formals.is_empty() {
        return Ok(BoundRuntimeFunction {
            target,
            type_parameters: Vec::new(),
            params: requirement.params.clone(),
            ret: requirement.ret,
            extension_receiver_position: candidate.extension_receiver_position,
        });
    }
    let flexible_as_required = |declared: Ty, required: Ty| {
        if required.is_platform_nullable() {
            Ty::platform_nullable(declared)
        } else {
            declared
        }
    };
    Ok(BoundRuntimeFunction {
        target,
        type_parameters: candidate.formals.clone(),
        params: candidate
            .params
            .iter()
            .zip(&requirement.params)
            .map(|(&declared, &required)| flexible_as_required(declared, required))
            .collect(),
        ret: flexible_as_required(candidate.ret, requirement.ret),
        extension_receiver_position: candidate.extension_receiver_position,
    })
}

/// Whether a declared type is the one a requirement names. A Java declaration is required at its
/// platform type `T!`, and a nullability annotation on it, which states `T` or `T?`, does not make
/// it another function.
fn declares(declared: Ty, required: Ty) -> bool {
    declared == required
        || required.is_platform_nullable() && declared.non_null() == required.non_null()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::{FunctionInfo, FunctionSet, LibraryCallable, ResolvedSymbols};
    use crate::types::{type_name, TypeName};
    use std::cell::Cell;

    /// Declarations that count every query the provider answers.
    struct Declarations {
        symbols: ResolvedSymbols,
        queries: Cell<usize>,
    }

    impl SymbolSource for Declarations {
        fn symbols(
            &self,
            _namespace: SymbolNamespace,
            _name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            self.queries.set(self.queries.get() + 1);
            std::sync::Arc::new(self.symbols.clone())
        }
    }

    #[test]
    fn a_platform_requirement_accepts_what_an_annotation_states_and_no_other_type() {
        let string = Ty::obj("kotlin/String");
        let required = Ty::platform_nullable(string);
        for declared in [required, string, Ty::nullable(string)] {
            assert!(declares(declared, required), "{declared:?}");
        }
        assert!(!declares(Ty::nullable(Ty::Int), required));
        // A Kotlin type in a requirement is exact.
        assert!(!declares(Ty::nullable(string), string));
        assert!(!declares(required, string));
    }

    fn runtime(owner: TypeName) -> (Declarations, RuntimeFunction) {
        let mut callable =
            LibraryCallable::library(owner, "run", vec![Ty::Int], Ty::Unit, Ty::Unit, "(I)V");
        callable.external_identity = Some(ExternalCallableId::from_raw(7));
        let candidate = FunctionInfo::plain(FnKind::TopLevel, None, callable);
        (
            Declarations {
                symbols: ResolvedSymbols {
                    callables: Callables::Functions(FunctionSet {
                        overloads: vec![candidate],
                    }),
                    ..ResolvedSymbols::default()
                },
                queries: Cell::new(0),
            },
            RuntimeFunction {
                declaration: RuntimeDeclaration::Package(owner),
                name: "run",
                params: vec![Ty::Int],
                ret: Ty::Unit,
                appended: Vec::new(),
            },
        )
    }

    #[test]
    fn runtime_binding_uses_one_exact_declared_candidate() {
        let owner = type_name("example/Runtime");
        let (declared, runtime) = runtime(owner);
        let inventory = PluginRuntimeInventory::freeze(&declared, &[runtime.requirement()]);
        assert_eq!(
            inventory.select(&runtime).unwrap().target,
            ExternalCallableId::from_raw(7)
        );
    }

    /// `fun Composer.cache(invalid: Boolean)`: the declaration lists its receiver first, and the
    /// selection records where, so a call can pass the receiver as its own operand.
    #[test]
    fn selecting_a_top_level_extension_records_its_receiver_position() {
        let package = type_name("example");
        let receiver = Ty::obj("example/Receiver");
        let mut callable = LibraryCallable::library(
            package,
            "cache",
            vec![receiver, Ty::Boolean],
            Ty::Int,
            Ty::Int,
            "(Lexample/Receiver;Z)I",
        );
        callable.external_identity = Some(ExternalCallableId::from_raw(9));
        let declared = Declarations {
            symbols: ResolvedSymbols {
                callables: Callables::Functions(FunctionSet {
                    overloads: vec![FunctionInfo::plain(FnKind::Extension, None, callable)],
                }),
                ..ResolvedSymbols::default()
            },
            queries: Cell::new(0),
        };
        let requested = RuntimeFunction {
            declaration: RuntimeDeclaration::PackageExtension(package),
            name: "cache",
            params: vec![receiver, Ty::Boolean],
            ret: Ty::Int,
            appended: Vec::new(),
        };
        let inventory = PluginRuntimeInventory::freeze(&declared, &[requested.requirement()]);
        let bound = inventory.select(&requested).unwrap();
        assert_eq!(
            (bound.target, bound.extension_receiver_position),
            (ExternalCallableId::from_raw(9), Some(0))
        );
    }

    #[test]
    fn selection_reads_the_frozen_declarations_and_asks_the_provider_nothing() {
        let owner = type_name("example/Runtime");
        let (declared, runtime) = runtime(owner);
        let required = [runtime.requirement(), runtime.requirement()];
        let inventory = PluginRuntimeInventory::freeze(&declared, &required);
        assert_eq!(
            declared.queries.get(),
            1,
            "one query per distinct requirement"
        );
        for _ in 0..3 {
            inventory.select(&runtime).unwrap();
        }
        assert_eq!(
            declared.queries.get(),
            1,
            "selecting never queries the provider"
        );
    }

    /// A top-level extension property `example.value` of `receiver` and type `ty` over `formals`.
    fn extension_getter_property(
        receiver: Ty,
        ty: Ty,
        formals: Vec<crate::types::TyParamName>,
    ) -> crate::libraries::PropertyInfo {
        use crate::libraries::{
            LibraryCallable, PropertyInfo, PropertyProducer, PropertyReadStability,
        };
        use crate::types::Visibility;
        let mut getter = LibraryCallable::library(
            type_name("example/ValueKt"),
            "getValue",
            vec![receiver],
            ty,
            ty,
            "",
        );
        getter.external_identity = Some(ExternalCallableId::from_raw(9));
        PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: "value".to_owned(),
            kind: PropKind::Extension,
            receiver: Some(receiver),
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals,
            ty,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: Visibility::Private,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: true,
            visibility: Visibility::Public,
            owner: type_name("example/ValueKt"),
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: PropertyProducer::KotlinAccessor,
            read_stability: PropertyReadStability::Unstable,
        }
    }

    #[test]
    fn an_extension_property_getter_is_selected_by_its_receiver() {
        use crate::libraries::PropertySet;
        let package = type_name("example");
        let property = extension_getter_property(Ty::String, Ty::Int, Vec::new());
        let declared = Declarations {
            symbols: ResolvedSymbols {
                callables: Callables::Properties(PropertySet {
                    overloads: vec![property],
                }),
                ..ResolvedSymbols::default()
            },
            queries: Cell::new(0),
        };
        let getter = |receiver: Ty| RuntimeFunction {
            declaration: RuntimeDeclaration::PackageExtensionGetter(package),
            name: "value",
            params: vec![receiver],
            ret: Ty::Int,
            appended: Vec::new(),
        };
        let inventory = PluginRuntimeInventory::freeze(
            &declared,
            &[
                getter(Ty::String).requirement(),
                getter(Ty::Int).requirement(),
            ],
        );
        assert_eq!(
            inventory.select(&getter(Ty::String)).unwrap().target,
            ExternalCallableId::from_raw(9)
        );
        assert_eq!(
            inventory.select(&getter(Ty::Int)).unwrap_err(),
            "the runtime on the classpath declares no single `example.value(Int): Int`"
        );
    }

    #[test]
    fn a_generic_declaration_is_bound_at_its_own_type_parameters() {
        use crate::libraries::PropertySet;
        use crate::types::TyParamName;
        let bound = Ty::obj("kotlin/Any");
        let declared = Ty::ty_param("V", bound);
        let required = Ty::ty_param("T", bound);
        let property = extension_getter_property(declared, declared, TyParamName::all(&["V"]));
        let declared_callables = Declarations {
            symbols: ResolvedSymbols {
                callables: Callables::Properties(PropertySet {
                    overloads: vec![property],
                }),
                ..ResolvedSymbols::default()
            },
            queries: Cell::new(0),
        };
        let function = RuntimeFunction {
            declaration: RuntimeDeclaration::PackageExtensionGetter(type_name("example")),
            name: "value",
            params: vec![required],
            ret: required,
            appended: Vec::new(),
        };
        let inventory =
            PluginRuntimeInventory::freeze(&declared_callables, &[function.requirement()]);
        let selected = inventory.select(&function).unwrap();
        assert_eq!(selected.type_parameters, TyParamName::all(&["V"]));
        assert_eq!(selected.params, vec![declared]);
        assert_eq!(selected.ret, declared);
    }

    #[test]
    fn a_type_variable_inside_a_declared_argument_is_named_by_its_bound() {
        let same_declared = |declared: Ty, required: Ty| {
            alpha_signature(&[], declared) == alpha_signature(&[], required)
        };
        let required = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let declared = Ty::ty_param("Other", Ty::nullable(Ty::obj("kotlin/Any")));
        assert!(same_declared(
            Ty::obj_args("example/Strategy", &[declared]),
            Ty::obj_args("example/Strategy", &[required]),
        ));
        assert!(!same_declared(
            Ty::obj_args("example/Strategy", &[Ty::String]),
            Ty::obj_args("example/Strategy", &[required]),
        ));
        assert!(same_declared(
            Ty::nullable(declared),
            Ty::nullable(required),
        ));
        assert!(!same_declared(declared, Ty::nullable(required)));
        assert!(same_declared(
            Ty::fun(Vec::new(), declared),
            Ty::fun(Vec::new(), required),
        ));
        assert!(!same_declared(
            Ty::fun(Vec::new(), Ty::String),
            Ty::fun(Vec::new(), required),
        ));
        assert!(!same_declared(
            Ty::obj_args("example/Other", &[declared]),
            Ty::obj_args("example/Strategy", &[required]),
        ));
    }

    #[test]
    fn a_generic_result_is_selected_by_the_declared_signature_not_a_targets_erasure() {
        use crate::libraries::GenericSig;
        let owner = type_name("example/Runtime");
        let variable = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let (mut declared, mut runtime) = runtime(owner);
        runtime.name = "run";
        runtime.params = vec![variable];
        runtime.ret = variable;
        let Callables::Functions(functions) = &mut declared.symbols.callables else {
            unreachable!()
        };
        let candidate = &mut functions.overloads[0];
        // A JVM provider reports the call-site result erased; a KLIB reports the variable.
        candidate.callable.params = vec![variable].into();
        candidate.callable.ret = Ty::obj("kotlin/Any");
        candidate.generic_sig = Some(GenericSig {
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            receiver: None,
            params: vec![variable],
            ret: variable,
            return_policy: Default::default(),
        });
        let inventory = PluginRuntimeInventory::freeze(&declared, &[runtime.requirement()]);
        assert_eq!(
            inventory.select(&runtime).unwrap().target,
            ExternalCallableId::from_raw(7)
        );
    }

    #[test]
    fn a_type_variable_inside_a_function_type_is_selected_by_its_bound() {
        let owner = type_name("example/Runtime");
        let required = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        // A KLIB spells the variable it declares by an identity of its own.
        let declared_variable =
            Ty::ty_param("\0metadata-tp:4", Ty::nullable(Ty::obj("kotlin/Any")));
        let function = |variable| Ty::fun_with_shape(Vec::new(), variable, 0, false, false);
        let (mut declared, mut runtime) = runtime(owner);
        runtime.params = vec![function(required)];
        runtime.ret = required;
        let Callables::Functions(functions) = &mut declared.symbols.callables else {
            unreachable!()
        };
        functions.overloads[0].callable.params = vec![function(declared_variable)].into();
        functions.overloads[0].callable.ret = declared_variable;
        let inventory = PluginRuntimeInventory::freeze(&declared, &[runtime.requirement()]);
        assert_eq!(
            inventory.select(&runtime).unwrap().target,
            ExternalCallableId::from_raw(7)
        );
    }

    #[test]
    fn one_runtime_formal_cannot_match_two_declaration_formals_with_the_same_bound() {
        let owner = type_name("example/Runtime");
        let (mut declared, mut runtime) = runtime(owner);
        let bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let required = Ty::ty_param("T", bound);
        let first = Ty::ty_param("library/first", bound);
        let second = Ty::ty_param("library/second", bound);
        let Callables::Functions(functions) = &mut declared.symbols.callables else {
            unreachable!()
        };
        let matching = &mut functions.overloads[0].callable;
        matching.params = vec![Ty::fun(vec![first], first)].into();
        matching.ret = first;
        let mut split = functions.overloads[0].clone();
        split.callable.ret = second;
        split.callable.external_identity = Some(ExternalCallableId::from_raw(8));
        functions.overloads.push(split);

        runtime.params = vec![Ty::fun(vec![required], required)];
        runtime.ret = required;
        let inventory = PluginRuntimeInventory::freeze(&declared, &[runtime.requirement()]);
        assert_eq!(
            inventory.select(&runtime).unwrap().target,
            ExternalCallableId::from_raw(7)
        );
    }

    #[test]
    fn a_function_no_plugin_declared_is_refused() {
        let owner = type_name("example/Runtime");
        let (declared, runtime) = runtime(owner);
        let inventory = PluginRuntimeInventory::freeze(&declared, &[]);
        assert_eq!(
            inventory.select(&runtime).unwrap_err(),
            "`example.Runtime.run(Int): Unit` was not declared by an enabled plugin as a runtime function it calls"
        );
    }

    #[test]
    fn runtime_binding_rejects_ambiguous_exact_declarations() {
        let owner = type_name("example/Runtime");
        let (mut declared, runtime) = runtime(owner);
        let Callables::Functions(functions) = &mut declared.symbols.callables else {
            unreachable!()
        };
        let mut duplicate = functions.overloads[0].clone();
        duplicate.callable.external_identity = Some(ExternalCallableId::from_raw(8));
        functions.overloads.push(duplicate);
        let inventory = PluginRuntimeInventory::freeze(&declared, &[runtime.requirement()]);
        assert_eq!(
            inventory.select(&runtime).unwrap_err(),
            "the runtime on the classpath declares no single `example.Runtime.run(Int): Unit`"
        );
    }

    #[test]
    fn a_constructor_is_selected_by_its_exact_parameter_types() {
        let owner = type_name("example/Descriptor");
        let mut classifier = crate::libraries::LibraryType::declaration_header();
        for (params, id) in [(vec![Ty::String], 3), (vec![Ty::String, Ty::Int], 4)] {
            let mut constructor = crate::libraries::LibraryMember::new(
                "<init>".to_string(),
                params,
                Ty::Unit,
                String::new(),
            );
            constructor.external_identity = Some(ExternalCallableId::from_raw(id));
            classifier.constructors.push(constructor);
        }
        let declared = Declarations {
            symbols: ResolvedSymbols {
                classifier_name: Some(owner),
                classifier: Some(std::sync::Arc::new(classifier)),
                ..ResolvedSymbols::default()
            },
            queries: Cell::new(0),
        };
        let runtime = RuntimeFunction {
            declaration: RuntimeDeclaration::Constructor(owner),
            name: crate::plugins::runtime_declarations::CONSTRUCTOR_NAME,
            params: vec![Ty::String, Ty::Int],
            ret: Ty::obj_name(owner),
            appended: Vec::new(),
        };
        let inventory = PluginRuntimeInventory::freeze(&declared, &[runtime.requirement()]);
        assert_eq!(
            inventory.select(&runtime).unwrap().target,
            ExternalCallableId::from_raw(4)
        );
    }

    #[test]
    fn a_hidden_constructor_is_never_selected() {
        let owner = type_name("example/Descriptor");
        let mut classifier = crate::libraries::LibraryType::declaration_header();
        let mut constructor = crate::libraries::LibraryMember::new(
            "<init>".to_string(),
            vec![Ty::String],
            Ty::Unit,
            String::new(),
        );
        constructor.external_identity = Some(ExternalCallableId::from_raw(3));
        constructor.set_deprecated_hidden(true);
        classifier.constructors.push(constructor);
        let declared = Declarations {
            symbols: ResolvedSymbols {
                classifier_name: Some(owner),
                classifier: Some(std::sync::Arc::new(classifier)),
                ..ResolvedSymbols::default()
            },
            queries: Cell::new(0),
        };
        let runtime = RuntimeFunction {
            declaration: RuntimeDeclaration::Constructor(owner),
            name: crate::plugins::runtime_declarations::CONSTRUCTOR_NAME,
            params: vec![Ty::String],
            ret: Ty::obj_name(owner),
            appended: Vec::new(),
        };
        let inventory = PluginRuntimeInventory::freeze(&declared, &[runtime.requirement()]);
        assert!(inventory.select(&runtime).is_err());
    }
}
