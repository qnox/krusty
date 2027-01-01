//! The calls a target realizes itself in an emitted file's IR, and the facts it is handed to do so.
//!
//! The target never reaches back into the semantic provider: the common preparation resolves,
//! before the handoff, which external callees are the declarations the target realizes, and the
//! target's rewrite works from those identities and the checked classifier facts alone.

use super::CommonIrPreparationError;
use super::{BackendClassifierSource, DependencyCallableSignature};
use crate::fir::ExternalCallableId;
use crate::fx_hash::HashSet;
use crate::ir::{Callee, IrExpr, IrFile, IrRuntimeConstruction, IrRuntimeFunction};
use crate::libraries::SemanticPlatform;
use crate::types::TypeName;

/// What a target's call rewrite is given.
pub struct TargetCallFacts<'a> {
    /// The external callees of the file that are exactly `kotlinx.cinterop.typeOf`.
    pub type_of_targets: &'a [ExternalCallableId],
    /// The external callees of the file that are `kotlin.reflect.typeOf`.
    pub reflect_type_of_targets: &'a [ExternalCallableId],
    /// The stdlib declarations a `typeOf` is built with, when the platform declares them all.
    pub ktype_construction: Option<&'a crate::ir::KTypeConstruction>,
    /// The dependency properties of the file that are exactly `kotlin.reflect.KType.arguments`.
    pub ktype_arguments_targets: &'a [crate::fir::ExternalPropertyId],
    /// The stdlib constructor that builds a `KType`'s `arguments` from variance codes and types,
    /// selected once by exact signature; absent where the platform's stdlib declares no such class.
    pub projection_list: Option<&'a crate::ir::IrRuntimeConstruction>,
    /// The external callees of the file that are direct C functions passing or returning a
    /// `CValue`, which the target realizes as a call of the C ABI's struct convention.
    pub foreign_struct_targets: &'a [ExternalCallableId],
    /// The external callees of the file that are exactly `kotlinx.cinterop.invoke` of a
    /// `CPointer<CFunction<…>>`, an indirect C call.
    pub c_function_invoke_targets: &'a [ExternalCallableId],
    /// The stdlib functions that move a `CValue` to and from memory, selected by their exact
    /// declarations; absent when the stdlib declares neither.
    pub struct_bridge: Option<&'a StructBridge>,
    /// The external callees of the file that are exactly `kotlinx.cinterop.staticCFunction`.
    pub static_c_function_targets: &'a [ExternalCallableId],
    /// The external callees of the file that are direct C functions with a `CValuesRef`
    /// parameter, whose argument the target realizes through a memory scope.
    pub values_ref_targets: &'a [ExternalCallableId],
    /// The stdlib declarations that open, use and clear a memory scope; absent when the stdlib
    /// declares none of them.
    pub memory_scope: Option<&'a MemoryScopeBridge>,
    pub classifiers: &'a dyn BackendClassifierSource,
}

/// The stdlib functions that convert a `CValue` to and from the bytes a C call passes.
pub struct StructBridge {
    /// `CPointed.readValue(size: Long, align: Int): CValue<T>`, receiver first.
    pub read_value: IrRuntimeFunction,
    /// `CValue<T>.write(location: NativePtr)`, receiver first.
    pub write: IrRuntimeFunction,
}

/// The stdlib declarations a C call passing a `CValuesRef` goes through: Kotlin/Native lowers the
/// argument as `ref?.getPointer(scope)` with `scope = MemScope()`, cleared after the call.
pub struct MemoryScopeBridge {
    /// `MemScope()`.
    pub scope: IrRuntimeConstruction,
    /// The member `CValuesRef<T>.getPointer(scope: AutofreeScope): CPointer<T>`.
    pub pointer_of: ExternalCallableId,
    /// Its `AutofreeScope` parameter's type.
    pub pointer_scope: crate::types::Ty,
    /// `ArenaBase.clearImpl()`; the scope is its receiver.
    pub clear: ExternalCallableId,
}

/// A target's rewrite of the calls it realizes itself in an emitted file's IR. An `Err` is a
/// diagnostic of the program ([`CommonIrPreparationError::Decline`]) or a failed invariant.
pub type TargetCallRealization =
    fn(&mut IrFile, &TargetCallFacts<'_>) -> Result<(), CommonIrPreparationError>;

/// The objects a target's rewritten calls read once their type arguments are the classes given:
/// what the dependency closure roots for them.
pub type TargetBoundObjects = fn(&dyn BackendClassifierSource, &[TypeName]) -> Vec<TypeName>;

/// The constructors a target's rewrites build for the calls it realizes itself, by exact
/// declaration: what the dependency closure roots, with the hierarchy of each, for a library body
/// that makes one of those calls. A body's serialized inventory cannot name them because only the
/// rewrite introduces them.
#[derive(Clone, Copy)]
pub struct TargetAddedConstructors {
    /// Whether `callee` is a call the target rewrites into a construction of these constructors.
    pub rewrites: fn(&crate::libraries::ExternalCallableRealization) -> bool,
    /// The constructors those rewrites build.
    pub constructors: fn(Option<&crate::ir::IrRuntimeConstruction>) -> Vec<ExternalCallableId>,
}

/// What a target does with the calls it realizes itself: the rewrite of an emitted file's IR, the
/// objects its rewritten calls read, and the constructors its rewrites build.
#[derive(Clone, Copy)]
pub struct TargetCalls {
    pub realize: TargetCallRealization,
    /// Absent where the target's rewritten calls read no object.
    pub bound_objects: Option<TargetBoundObjects>,
    /// Absent where the target's rewrites build no constructor a library body's inventory
    /// cannot name.
    pub added_constructors: Option<TargetAddedConstructors>,
}

/// Whether `realization` is exactly the getter of `kotlin.reflect.KType.arguments`.
pub fn is_ktype_arguments_getter(
    realization: &crate::libraries::ExternalCallableRealization,
) -> bool {
    realization.declaration_owner
        == Some(crate::types::SemanticCallableOwner::Classifier(
            crate::types::type_name("kotlin/reflect/KType"),
        ))
        && realization.callable.params.is_empty()
        && matches!(&*realization.callable.name, "arguments" | "<get-arguments>")
}

/// Whether `realization` is exactly `kotlinx.cinterop.invoke` of a `CPointer<CFunction<…>>`.
pub fn is_c_function_invoke(realization: &crate::libraries::ExternalCallableRealization) -> bool {
    realization.declaration_owner.is_some_and(|owner| {
        DependencyCallableSignature {
            owner,
            name: &realization.callable.name,
            kind: realization.kind,
            parameters: &realization.callable.params,
            result: realization.callable.ret,
            declaration: realization.declaration_signature.as_ref(),
        }
        .is_c_function_invoke()
    })
}

/// The external callees `ir` calls that are exactly `kotlinx.cinterop.invoke` of a C function
/// pointer.
pub fn c_function_invoke_targets(
    ir: &IrFile,
    provider: &dyn SemanticPlatform,
) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if seen.insert(*target)
            && provider
                .external_callable(*target)
                .is_some_and(|realization| is_c_function_invoke(&realization))
        {
            targets.push(*target);
        }
    }
    targets
}

/// Whether `realization` is exactly `kotlinx.cinterop.typeOf`.
pub fn is_type_of(realization: &crate::libraries::ExternalCallableRealization) -> bool {
    realization.declaration_owner.is_some_and(|owner| {
        DependencyCallableSignature {
            owner,
            name: &realization.callable.name,
            kind: realization.kind,
            parameters: &realization.callable.params,
            result: realization.callable.ret,
            declaration: realization.declaration_signature.as_ref(),
        }
        .is_cvariable_type_of()
    })
}

/// The external callees `ir` calls that are exactly `kotlinx.cinterop.typeOf`.
pub fn type_of_targets(ir: &IrFile, provider: &dyn SemanticPlatform) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        if provider
            .external_callable(*target)
            .is_some_and(|realization| is_type_of(&realization))
        {
            targets.push(*target);
        }
    }
    targets
}

/// The dependency properties `ir` reads that are exactly `kotlin.reflect.KType.arguments`.
pub fn ktype_arguments_targets(
    ir: &IrFile,
    provider: &dyn SemanticPlatform,
) -> Vec<crate::fir::ExternalPropertyId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Checked(operation) = expression else {
            continue;
        };
        let crate::ir::IrCheckedOperation::ExternalPropertyRead { target, .. } = &**operation
        else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        let Some(property) = provider.external_property(*target) else {
            continue;
        };
        let reads_arguments = &*property.name == "arguments"
            && provider
                .external_callable(property.getter)
                .and_then(|getter| getter.declaration_owner)
                == Some(crate::types::SemanticCallableOwner::Classifier(
                    crate::types::type_name("kotlin/reflect/KType"),
                ));
        if reads_arguments {
            targets.push(*target);
        }
    }
    targets
}

/// The external callees `ir` calls that are `kotlin.reflect.typeOf`, which the compiler realizes
/// as an operation of its own.
pub fn reflect_type_of_targets(
    ir: &IrFile,
    callables: &super::CheckedBackendCallables,
) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if seen.insert(*target)
            && callables.callable(*target).is_some_and(|fact| {
                fact.compiler_operation() == Some(super::BackendCompilerIntrinsic::TypeOf)
            })
        {
            targets.push(*target);
        }
    }
    targets
}

fn is_c_value(ty: crate::types::Ty) -> bool {
    ty.nominal_classifier()
        .is_some_and(|class| class.matches("kotlinx/cinterop/CValue"))
}

/// The external callees `ir` calls that are direct C functions passing or returning a `CValue`.
pub fn foreign_struct_targets(
    ir: &IrFile,
    provider: &dyn SemanticPlatform,
) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        if provider
            .external_callable(*target)
            .is_some_and(|realization| {
                realization.direct_c_function.is_some()
                    && realization
                        .callable
                        .params
                        .iter()
                        .chain([&realization.callable.ret])
                        .any(|ty| is_c_value(*ty))
            })
        {
            targets.push(*target);
        }
    }
    targets
}

/// `kotlinx.cinterop.readValue(size, align)` and `CValue.write(location)`, selected by their
/// exact declared receivers and parameters.
pub fn struct_bridge(provider: &dyn SemanticPlatform) -> Option<StructBridge> {
    let package =
        crate::symbol_source::SymbolNamespace::Package(crate::types::type_name("kotlinx/cinterop"));
    let select =
        |name: &str, receiver: &str, parameter_ok: &dyn Fn(&[crate::types::Ty]) -> bool| {
            let symbols = provider.symbols(package, name);
            let mut found = symbols.callables.functions().iter().filter(|function| {
                function.callable.name == name
                    && function
                        .receiver
                        .and_then(|receiver| receiver.nominal_classifier())
                        .is_some_and(|class| class.matches(receiver))
                    && function
                        .callable
                        .params
                        .split_first()
                        .is_some_and(|(_, rest)| parameter_ok(rest))
            });
            let function = found.next()?;
            found.next().is_none().then_some(function)?;
            Some(IrRuntimeFunction {
                function: function.callable.external_identity?,
                parameters: function.callable.params.to_vec(),
                result: function.callable.ret,
            })
        };
    Some(StructBridge {
        read_value: select("readValue", "kotlinx/cinterop/CPointed", &|params| {
            params == [crate::types::Ty::Long, crate::types::Ty::Int]
        })?,
        write: select("write", "kotlinx/cinterop/CValue", &|params| {
            matches!(params, [pointer] if !pointer.is_nullable()
            && pointer.nominal_classifier().is_some_and(|class| {
                class.matches("kotlin/native/internal/NativePtr")
            }))
        })?,
    })
}

/// The external callees `ir` calls that are exactly `kotlinx.cinterop.staticCFunction`.
pub fn static_c_function_targets(
    ir: &IrFile,
    provider: &dyn SemanticPlatform,
) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        if provider
            .external_callable(*target)
            .is_some_and(|realization| {
                realization.declaration_owner.is_some_and(|owner| {
                    DependencyCallableSignature {
                        owner,
                        name: &realization.callable.name,
                        kind: realization.kind,
                        parameters: &realization.callable.params,
                        result: realization.callable.ret,
                        declaration: realization.declaration_signature.as_ref(),
                    }
                    .is_static_c_function()
                })
            })
        {
            targets.push(*target);
        }
    }
    targets
}

fn is_values_ref(ty: crate::types::Ty) -> bool {
    ty.nominal_classifier()
        .is_some_and(|class| class.matches("kotlinx/cinterop/CValuesRef"))
}

/// The external callees `ir` calls that are direct C functions with a `CValuesRef` parameter.
pub fn values_ref_targets(ir: &IrFile, provider: &dyn SemanticPlatform) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut targets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::Call { callee, .. } = expression else {
            continue;
        };
        let Callee::External { target, .. } = &**callee else {
            continue;
        };
        if !seen.insert(*target) {
            continue;
        }
        if provider
            .external_callable(*target)
            .is_some_and(|realization| {
                realization.direct_c_function.is_some()
                    && realization
                        .callable
                        .params
                        .iter()
                        .any(|ty| is_values_ref(ty.non_null()))
            })
        {
            targets.push(*target);
        }
    }
    targets
}

/// `MemScope()`, `CValuesRef<T>?.getPointer(AutofreeScope)` and `ArenaBase.clearImpl()`, selected
/// by their exact declarations.
pub fn memory_scope_bridge(provider: &dyn SemanticPlatform) -> Option<MemoryScopeBridge> {
    use crate::types::type_name;
    let scope_name = type_name("kotlinx/cinterop/MemScope");
    let scope_class = provider.classifier(scope_name)?;
    let mut constructors = scope_class
        .constructors
        .iter()
        .filter(|constructor| constructor.params.is_empty());
    let constructor = constructors.next()?;
    constructors.next().is_none().then_some(())?;
    let scope = IrRuntimeConstruction {
        classifier: scope_name,
        constructor: constructor.external_identity?,
        parameters: Vec::new(),
    };

    let arena = provider.classifier(type_name("kotlinx/cinterop/ArenaBase"))?;
    let clears = arena.declared_callables.get("clearImpl")?;
    let mut clears = clears
        .functions()
        .iter()
        .filter(|function| function.callable.params.is_empty());
    let clear = clears.next()?;
    clears.next().is_none().then_some(())?;

    let values_ref = provider.classifier(type_name("kotlinx/cinterop/CValuesRef"))?;
    let pointers = values_ref.declared_callables.get("getPointer")?;
    let mut pointers = pointers.functions().iter().filter(|function| {
        function.kind == crate::libraries::FnKind::Member
            && matches!(function.callable.params.as_slice(), [scope]
                if !scope.is_nullable() && scope.nominal_classifier()
                    .is_some_and(|class| class.matches("kotlinx/cinterop/AutofreeScope")))
    });
    let pointer = pointers.next()?;
    pointers.next().is_none().then_some(())?;
    Some(MemoryScopeBridge {
        scope,
        pointer_of: pointer.callable.external_identity?,
        pointer_scope: pointer.callable.params[0],
        clear: clear.callable.external_identity?,
    })
}
