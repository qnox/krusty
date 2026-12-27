//! Checked common IR to WebAssembly instructions, one file at a time.
//!
//! The IR is a tree with structured control flow, and so is wasm: a `when` is an `if`/`else`
//! chain, a loop is a `block` around a `loop`, and `break`/`continue` are branches to them by
//! depth. Nothing here builds a control-flow graph.
//!
//! **Values.** A Kotlin value is carried as the wasm value its type maps to ([`carrier`]): the
//! integral types up to `Int` (and `Boolean`, `Char`) as `i32`, `Long` as `i64`, `Float`/`Double`
//! as `f32`/`f64`, and a `String` as a NULLABLE reference to the runtime's string struct, whether
//! or not the Kotlin type admits null. A non-null reference type is not defaultable, so a local of
//! one would have to be proved assigned before every read; carrying every reference as nullable
//! makes every local defaultable, and a non-null Kotlin type is still checked by the frontend.
//! A class, interface, `Any` or type-parameter value is carried as `(ref null eq)`, which both an
//! object and a `String` are; reading one as a narrower reference casts it (`objects`).
//!
//! **Declines.** A construct this generator has not been taught declines the whole file with a
//! diagnostic naming it, as the native generator does. Nothing is emitted on a guess.

use krusty::fx_hash::{HashMap, HashSet};

mod absent_arguments;
mod accessor_property_entries;
pub(super) mod any_members;
pub(super) mod array_storage;
mod arrays;
mod binary_operations;
use binary_operations::{opcode, Opcode};
mod boxing;
mod callable_reference_identity;
mod char_array_text;
mod class_literals;
mod class_statics;
pub(in crate::codegen) use class_statics::FileInitialization;
mod dependency_exports;
mod enums;
mod exceptions;
pub(super) mod function_values;
mod generated_members;
use generated_members::Operand;
mod host_imports;
mod intrinsic_operations;
mod js_code_functions;
mod js_externals;
pub(super) mod js_references;
pub(super) mod library_members;
mod linear_memory;
mod local_delegates;
mod objects;
mod scalar_instructions;
mod scalar_value_classes;
mod shared_cells;
mod string_builders;
mod string_slices;
pub(super) use shared_cells::cell_reference;
pub(super) use string_builders::{declared_by_string_builder, is_string_builder};
mod string_conversion;
mod type_operations;

#[cfg(test)]
use tests::lower_alone;

pub(super) use array_storage::realizes_storage_getter;
pub(super) use exceptions::runtime_lays_out;
pub(super) use scalar_instructions::is_scalar_operation;
pub(super) use scalar_value_classes::{
    realizes_scalar_value_storage_getter, runtime_value_declaration,
};
pub(super) use shared_cells::parameter_carrier;

pub(super) fn is_direct_operation(operation: krusty::backend::BackendCompilerIntrinsic) -> bool {
    is_scalar_operation(operation)
        || intrinsic_operations::member_operation(operation).is_some()
        || IrBinOp::of_primitive_operator(operation).is_some()
        || operation == krusty::backend::BackendCompilerIntrinsic::ThrowableMessage
        || operation == krusty::backend::BackendCompilerIntrinsic::ThrowableCause
        || operation == krusty::backend::BackendCompilerIntrinsic::ArrayGet
        || operation == krusty::backend::BackendCompilerIntrinsic::ArraySet
        || operation == krusty::backend::BackendCompilerIntrinsic::ArraySize
        || operation == krusty::backend::BackendCompilerIntrinsic::ArrayStorageCopy
        || operation == krusty::backend::BackendCompilerIntrinsic::PrimitiveHashCode
        || operation == krusty::backend::BackendCompilerIntrinsic::StringCompare
        || operation == krusty::backend::BackendCompilerIntrinsic::StringPlus
        || operation == krusty::backend::BackendCompilerIntrinsic::StringSubSequence
        || matches!(
            operation,
            krusty::backend::BackendCompilerIntrinsic::CharArrayToString(_)
        )
        || operation
            == krusty::backend::BackendCompilerIntrinsic::StartCoroutineUninterceptedOrReturn
        || matches!(
            operation,
            krusty::backend::BackendCompilerIntrinsic::ClassName(_)
                | krusty::backend::BackendCompilerIntrinsic::ClassIsInstance
        )
}

use krusty::backend::class_tables::module_interfaces::ModuleInterfaces;
use krusty::backend::class_tables::module_slots::ModuleSlotPlan;
use krusty::backend::class_tables::AnyMember;
use krusty::backend::{CheckedBackendCallables, DependencyExportSignatures};
use krusty::ir::{Callee, ClassId, FunId, IrBinOp, IrConst, IrExpr, IrFile, IrIntrinsic, IrTypeOp};
use krusty::types::{EqualityMode, Ty, TyKind, TypeName};

use super::super::encode::{BlockType, Code, Function, HeapType, Module, ValType};
use super::super::numeric_conversions;
use super::super::objects::REFERENCE;
use super::super::runtime::*;
use super::any_member_reach::FileReach;
use super::callable_registry::{CallableRegistry, FileCallTargets};
use super::classes::{FileClasses, RealizedProperties};
use super::laid_out_classes::LaidOutClasses;
use super::property_registry::PropertyRegistry;

pub(super) type Unsupported = String;

/// The wasm functions one file defines, by the file's own function ids.
pub(super) struct LoweredFile {
    /// The Wasm function index of each emitted function, by its `FunId`; an inline-only template
    /// has no physical function.
    pub(super) functions: Vec<Option<u32>>,
    /// The function running this file's top-level property initializers in declaration order,
    /// when it has any.
    pub(super) initializer: Option<u32>,
    /// The function that initializes the file on its first touch, when it initializes lazily.
    pub(super) file_initialization: Option<u32>,
    /// The file's calls through `kotlin.Any`'s slots that can reach other files' objects, and its
    /// own slots with no body.
    pub(super) reach: FileReach,
}

/// One file's checked IR and the facts frozen beside it.
pub(super) struct FileInput<'a> {
    /// The module's Pass-1 facts, which certify a declaration another file of it realizes.
    pub(super) module_facts: &'a krusty::backend::BackendModuleFacts,
    pub(super) array_range_checks: bool,
    pub(super) classifiers: &'a dyn krusty::backend::BackendClassifierSource,
    pub(super) ir: &'a IrFile,
    pub(super) properties: &'a RealizedProperties,
    pub(super) callables: &'a CheckedBackendCallables,
    pub(super) dependency_exports: &'a DependencyExportSignatures,
    /// The source module the file belongs to, which numbers its interfaces' members.
    pub(super) module_name: &'a str,
    /// The module whose declarations the file's module records name: its own, or the program's
    /// for a support unit lowered into it.
    pub(super) program_module_name: &'a str,
    pub(super) plan: &'a ModuleSlotPlan,
    /// When the file's top-level initializers run.
    pub(super) initialization: FileInitialization,
}

/// The program a file is lowered into.
pub(super) struct ModuleState<'a> {
    pub(super) module: &'a mut Module,
    pub(super) runtime: &'a mut Runtime,
    pub(super) callables: &'a mut CallableRegistry,
    pub(super) properties: &'a mut PropertyRegistry,
    /// The classes earlier files of the source module laid out; this file's join them.
    pub(super) classes: &'a mut LaidOutClasses,
    /// The table types of the classes the module plan covers.
    pub(super) tables: &'a mut super::module_tables::ModuleTables,
}

/// Lower every function and class of `file` into the program.
pub(super) fn lower_file(
    file: FileInput<'_>,
    state: ModuleState<'_>,
) -> Result<LoweredFile, Unsupported> {
    let FileInput {
        module_facts,
        array_range_checks,
        classifiers,
        ir,
        properties,
        callables,
        dependency_exports,
        module_name,
        program_module_name,
        plan,
        initialization,
    } = file;
    let ModuleState {
        module,
        runtime,
        callables: callable_registry,
        properties: property_registry,
        classes: laid_out_classes,
        tables: module_tables,
    } = state;
    let globals = property_registry.prepare_file(ir, module, carrier)?;
    let file_initialization =
        krusty::backend::file_initialization::FileInitializationPlan::for_wasm(ir);
    let class_initializers =
        class_statics::ClassInitializers::declare(ir, initialization, module, property_registry)?;
    let member_property_definitions = property_registry.prepare_member_properties(ir, module)?;
    let accessor_property_definitions =
        property_registry.prepare_accessor_properties(ir, module)?;
    let mut signatures = Vec::with_capacity(ir.functions.len());
    for (id, function) in ir.functions.iter().enumerate() {
        if ir.inline_only_fns.contains(&(id as FunId)) {
            signatures.push(None);
            continue;
        }
        if function.is_static && function.dispatch_receiver.is_some() {
            return Err(format!("the static member function `{}`", function.name));
        }
        if function.dispatch_receiver.is_some() {
            signatures.push(Some(super::classes::method_type(module, ir, id as FunId)?));
            continue;
        }
        if function.body.is_none()
            && !ir.host_imports.contains_key(&(id as FunId))
            && !ir.js_externals.contains_key(&(id as FunId))
        {
            return Err(format!("the bodiless function `{}`", function.name));
        }
        let params = function
            .params
            .iter()
            .enumerate()
            .map(|(parameter, _)| parameter_carrier(module, ir, id as FunId, parameter as u32))
            .collect::<Result<Vec<_>, _>>()?;
        let results = carrier(function.ret)?.into_iter().collect::<Vec<_>>();
        signatures.push(Some(module.func_type(params, results)));
    }
    let instance_entries = callable_registry.link_instances(dependency_exports, module)?;
    let indices = callable_registry.declare_file(ir, module, &instance_entries)?;
    // The file's exports are published before its calls resolve: a call common lowering adds to
    // a declaration the file itself emits (a suspend body's resume check calling the stdlib's
    // `throwOnFailure` in the unit that emits it) resolves to that function.
    callable_registry.publish(ir, dependency_exports, &indices)?;
    let reference_file =
        runtime
            .callable_references
            .begin_file(module_name, ir, dependency_exports)?;
    let mut call_targets = callable_registry.file_calls(
        ir,
        callables,
        module_facts,
        classifiers,
        laid_out_classes,
        module,
    )?;
    callable_registry.reserve_lambda_accessors(ir, plan.interfaces(), module, &mut call_targets);
    let inert_singleton_bindings = krusty::backend::inert_staged_singleton_bindings(
        ir,
        |expression| {
            callables
                .singleton_dispatch(expression)
                .map(|dispatch| dispatch.classifier)
        },
        |target, classifier| {
            call_targets
                .singleton_member_receiver(target)
                .is_some_and(|effect| {
                    effect.classifier() == classifier && !effect.evaluate_source()
                })
                || call_targets
                    .singleton_extension_unread_receiver(target)
                    .is_some_and(|effect| {
                        effect.semantic_type() == Ty::obj_name(classifier)
                            && !effect.evaluate_source()
                    })
        },
    );
    let classes = if ir.classes.is_empty() {
        None
    } else {
        let mut classes = super::classes::declare(
            ir,
            module,
            runtime,
            &indices,
            properties,
            super::classes::BeyondFile {
                module_tables: &mut *module_tables,
                classifiers,
                plan,
                laid_out: laid_out_classes,
                callables,
            },
        )?;
        super::interface_members::record(
            &super::interface_members::Recording {
                ir,
                module_name,
                numbers: plan.interfaces(),
                functions: &indices,
                callables,
                exports: dependency_exports,
                classifiers,
            },
            &mut classes,
            &mut super::interface_members::Destination {
                module: &mut *module,
                runtime: &mut *runtime,
                callables: &mut *callable_registry,
            },
        )?;
        Some(classes)
    };
    let planned_tables = planned_tables(ir, plan, module_tables, module, &runtime.objects);
    let reach = std::cell::RefCell::new(FileReach::default());
    let unprinted_values = objects::UnprintedValues::new(ir, callables);
    let delegates = local_delegates::prepare(ir, module, runtime);
    let context = FileContext {
        array_range_checks,
        classifiers,
        module_name,
        program_module_name,
        reference_file,
        numbers: plan.interfaces(),
        plan,
        planned_tables: &planned_tables,
        ir,
        functions: &indices,
        globals: &globals,
        classes: classes.as_ref(),
        laid_out_classes,
        calls: &call_targets,
        callables,
        inert_singleton_bindings: &inert_singleton_bindings,
        properties: property_registry,
        reach: &reach,
        unprinted_values: &unprinted_values,
        delegates: &delegates,
        class_initializers: &class_initializers,
    };
    local_delegates::define(&context, module, runtime)?;
    for (id, function) in ir.functions.iter().enumerate() {
        let (Some(index), Some(signature)) = (indices[id], signatures[id]) else {
            if !ir.inline_only_fns.contains(&(id as FunId)) {
                return Err("an emitted function without a Wasm declaration".to_string());
            }
            continue;
        };
        if let Some(external) = ir.js_externals.get(&(id as FunId)) {
            if ir.host_imports.contains_key(&(id as FunId)) {
                return Err("a JavaScript external with a second host declaration".into());
            }
            js_externals::define(module, runtime, index, signature, function, external)?;
            continue;
        }
        if let Some(import) = ir.host_imports.get(&(id as FunId)) {
            host_imports::host_import(module, ir, id as FunId, index, signature, import)?;
            continue;
        }
        if let Some(js) = js_code_functions::js_code_function(ir, callables, id as FunId)? {
            let import = if let Some(initializer) = js.dependency_initializer {
                let initializer = match initializer {
                    js_code_functions::JsDependencyInitializer::Local(initializer) => indices
                        [initializer as usize]
                        .ok_or("a JavaScript function with an un-emitted file initializer")?,
                    js_code_functions::JsDependencyInitializer::External(entry) => call_targets
                        .instance(
                            &krusty::backend::instance_links::InstanceEntry::DependencySupport(
                                entry,
                            ),
                        )
                        .ok_or(
                            "a JavaScript function whose external file initializer is not linked",
                        )?,
                };
                let import = module.declare();
                let mut code = Code::default();
                code.call(initializer);
                for parameter in 0..function.params.len() as u32 {
                    code.local_get(parameter);
                }
                code.call(import);
                module.define(
                    index,
                    Function {
                        ty: signature,
                        locals: Vec::new(),
                        code,
                    },
                );
                import
            } else {
                index
            };
            runtime.js_functions.import(
                module,
                (runtime.chars, runtime.string),
                import,
                signature,
                js.code,
                js.crossings,
            );
            continue;
        }
        let Some(root) = function.body else {
            // An abstract member: its slot holds the trap, and nothing calls it directly.
            module.define(
                index,
                Function {
                    ty: signature,
                    locals: Vec::new(),
                    code: {
                        let mut code = Code::default();
                        code.unreachable();
                        code
                    },
                },
            );
            continue;
        };
        let mut parameters = Vec::new();
        if let Some(owner) = function.dispatch_receiver {
            parameters.push(super::classes::receiver_type(owner));
        }
        parameters.extend(function.params.iter().copied());
        let mut body = Body::new(
            &context,
            module,
            runtime,
            &parameters,
            ir.declared_value_slot_types(root),
            function.ret,
        );
        body.scope = krusty::ir::IrEnclosure::Function(id as FunId);
        if let Some(class) = class_initializers
            .plan()
            .function_activation(ir, id as FunId)
        {
            body.activate_class(class, |triggers| &triggers.on_static_use)?;
        }
        if file_initialization.function_initializes(id as FunId) {
            body.initialize_own_file();
        }
        body.initializers = ir.single_assignment_initializers(root);
        body.shared_cell_parameters(id as FunId)?;
        match body.function_body(root, function.ret) {
            Ok(()) => {
                let Body { code, locals, .. } = body;
                module.define(
                    index,
                    Function {
                        ty: signature,
                        locals,
                        code,
                    },
                );
            }
            Err(_reason)
                if ir.signatures.get(&(id as FunId)).is_some_and(|signature| {
                    signature
                        .declared_type_parameters()
                        .any(|parameter| parameter.reified)
                }) =>
            {
                // Match Native's boundary: keep a reified declaration that lowers normally, but
                // replace only an unlowerable standalone template body by a loud trap. Checked
                // call sites must have specialized the body before either backend sees it.
                module.define(
                    index,
                    Function {
                        ty: signature,
                        locals: Vec::new(),
                        code: {
                            let mut code = Code::default();
                            code.unreachable();
                            code
                        },
                    },
                );
            }
            Err(reason) => {
                krusty::trace_compiler!(
                    "lower",
                    "Wasm function {id} {:?} declined: {reason}",
                    function.name
                );
                return Err(reason);
            }
        }
    }
    if let Some(classes) = &classes {
        objects::define_class_functions(&context, classes, module, runtime)?;
        objects::define_module_property_functions(
            &context,
            classes,
            &member_property_definitions,
            module,
            runtime,
        )?;
    } else if !member_property_definitions.is_empty() {
        return Err("a member property definition without its class layout".to_string());
    }
    accessor_property_entries::define(&context, &accessor_property_definitions, module)?;
    class_initializers.define(&context, module, runtime)?;
    let initializer = class_initializers.define_file_initializer(&context, module, runtime)?;
    if let Some(classes) = &classes {
        for (name, record) in classes.records(
            module,
            ir,
            super::classes::RecordedFunctions {
                functions: &indices,
                signatures: &signatures,
                activation_of: &|class| class_initializers.activation_function(class),
            },
            dependency_exports,
            callables,
        )? {
            laid_out_classes.insert(name, record);
        }
    }
    let mut reach = reach.into_inner();
    if let Some(classes) = &classes {
        for class in 0..ir.classes.len() {
            for member in AnyMember::ALL {
                if classes.has_bodiless_instances(class as ClassId, member) {
                    reach.bodiless_class(member);
                }
            }
        }
    }
    if unprinted_values.first().is_some() {
        reach.bodiless_value(AnyMember::ToString);
    }
    class_literals::name_type_infos(module, runtime, classifiers);
    Ok(LoweredFile {
        functions: indices,
        initializer,
        file_initialization: class_initializers.file_initialization(),
        reach,
    })
}

/// The module table of every class another file declares whose member a body of `ir` calls
/// virtually, built before any body is emitted.
fn planned_tables(
    ir: &IrFile,
    plan: &ModuleSlotPlan,
    tables: &mut super::module_tables::ModuleTables,
    module: &mut Module,
    objects: &super::super::objects::ObjectRoot,
) -> HashMap<TypeName, Result<super::module_tables::ModuleTable, Unsupported>> {
    let mut planned = HashMap::default();
    for expression in krusty::ir::emitted_body_roots(ir)
        .into_iter()
        .flat_map(|root| krusty::ir::value_namespace_expressions(ir, root))
    {
        let IrExpr::Call { callee, .. } = ir.expr(expression) else {
            continue;
        };
        let Callee::Virtual { owner, .. } = &**callee else {
            continue;
        };
        if ir.class_id_by_name(*owner).is_some() || planned.contains_key(owner) {
            continue;
        }
        if let Some(table) = tables.table(plan, *owner, module, objects) {
            planned.insert(*owner, table);
        }
    }
    planned
}

/// What every body of one file reads: the file, and where its functions, properties and classes
/// went in the module.
struct FileContext<'a> {
    array_range_checks: bool,
    classifiers: &'a dyn krusty::backend::BackendClassifierSource,
    module_name: &'a str,
    program_module_name: &'a str,
    /// Backend namespace of this file's local callable declarations.
    reference_file: u32,
    /// The module-wide numbers of the module's interface members.
    numbers: &'a ModuleInterfaces,
    /// The module-wide numbering of the module's class tables.
    plan: &'a ModuleSlotPlan,
    /// The table of each class another file declares that a body of this file calls a member
    /// of, or why it has none.
    planned_tables: &'a HashMap<TypeName, Result<super::module_tables::ModuleTable, Unsupported>>,
    ir: &'a IrFile,
    /// The Wasm function of each emitted function, by `FunId`.
    functions: &'a [Option<u32>],
    /// The global holding each of the file's top-level properties.
    globals: &'a [u32],
    classes: Option<&'a FileClasses>,
    laid_out_classes: &'a LaidOutClasses,
    calls: &'a FileCallTargets,
    /// Provider facts frozen for exactly the dependency identities this file calls.
    callables: &'a CheckedBackendCallables,
    /// Staged bound singleton accesses proven inert by the exact checked call and export effect.
    inert_singleton_bindings: &'a HashSet<krusty::ir::ExprId>,
    /// Top-level property storage reserved or published by files of this source module.
    properties: &'a PropertyRegistry,
    /// What the file's bodies record for the module about calls through `kotlin.Any`'s slots.
    reach: &'a std::cell::RefCell<FileReach>,
    unprinted_values: &'a objects::UnprintedValues<'a>,
    /// Local delegated-property accessors and the one object each property's convention receives.
    delegates: &'a local_delegates::Prepared,
    /// The class static plan and the initializer of each class it gives statics.
    class_initializers: &'a class_statics::ClassInitializers,
}

/// The wasm value a parameter of type `ty` is passed as. A `Nothing` parameter holds no value any
/// caller supplies, yet keeps its slot, so an implementation such as `contains(element: Nothing)`
/// takes the operands its interface member passes: a reference, as an erased type parameter's is.
/// A `Unit` parameter is passed the `Unit` instance in a reference slot, as kotlinc-wasm passes
/// it, so an override of a member whose parameter is an erased `T` takes the same operands.
pub(super) fn parameter_carrier_of(ty: Ty) -> Result<ValType, Unsupported> {
    // `carrier` has none only for `Unit` and `Nothing`.
    Ok(carrier(ty)?.unwrap_or(REFERENCE))
}

/// The wasm value a Kotlin type is carried as; `None` for a type with no value (`Unit`,
/// `Nothing`).
pub(super) fn carrier(ty: Ty) -> Result<Option<ValType>, Unsupported> {
    Ok(Some(match ty.kind() {
        TyKind::Unit | TyKind::Nothing => return Ok(None),
        TyKind::BOOLEAN
        | TyKind::BYTE
        | TyKind::SHORT
        | TyKind::CHAR
        | TyKind::INT
        | TyKind::UBYTE
        | TyKind::USHORT
        | TyKind::UINT => ValType::I32,
        TyKind::LONG | TyKind::ULONG => ValType::I64,
        TyKind::FLOAT => ValType::F32,
        TyKind::DOUBLE => ValType::F64,
        TyKind::STRING | TyKind::Null => STRING,
        TyKind::Nullable(Ty::String) => STRING,
        // Nullable scalars keep their semantic type until this representation boundary. They
        // use the same boxes as erased values; nullable Unit can hold its singleton or null.
        TyKind::Nullable(Ty::Unit | Ty::Nothing) => REFERENCE,
        TyKind::Nullable(inner)
            if matches!(
                carrier(inner),
                Ok(Some(
                    ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64
                ))
            ) =>
        {
            REFERENCE
        }
        // Every object, interface and `Any` value, and a type parameter's: a reference the
        // frontend checked, cast to its class where one is read (see `super::super::objects`).
        TyKind::Obj(..) | TyKind::TyParam(..) => REFERENCE,
        TyKind::Intersection(..) if is_reference_intersection(ty) => REFERENCE,
        TyKind::DefinitelyNotNull(inner) if inner.is_ty_param() => REFERENCE,
        // A function value is an object (see `super::super::function_values`); a suspend one is
        // invoked with its caller's continuation as one more argument.
        TyKind::Fun(_) => REFERENCE,
        TyKind::Nullable(inner) if matches!(inner.kind(), TyKind::Fun(_)) => REFERENCE,
        TyKind::Nullable(inner)
            if matches!(inner.kind(), TyKind::Obj(..) | TyKind::TyParam(..))
                || is_reference_intersection(inner) =>
        {
            REFERENCE
        }
        // A star projection stands for some value of its bound, which it is carried as.
        TyKind::StarProjection(bound) => return carrier(bound),
        _ => return Err(format!("the type `{}`", describe(ty))),
    }))
}

/// Whether `ty` is an intersection whose every component has a carrier: its value is each of those
/// types at once, so it is carried as a reference, boxed where a component is a scalar, as an
/// erased type variable's value is.
fn is_reference_intersection(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::Intersection(parts) => parts
            .iter()
            .all(|&part| matches!(carrier(part), Ok(Some(_)))),
        _ => false,
    }
}

/// Carrier admitted to the ordinary signed numeric instruction table. Unsigned values are carried
/// only so a checked [`IrIntrinsic::UnsignedCompare`] can consume them explicitly.
pub(super) fn ordinary_numeric_carrier(ty: Ty) -> Result<Option<ValType>, Unsupported> {
    if ty.is_unsigned() {
        return Err(format!("an ordinary operator on `{}`", describe(ty)));
    }
    carrier(ty)
}

/// The string reference type. The runtime declares `$String` as type 1, after `$chars`; see
/// [`Runtime::start`].
pub(super) const STRING: ValType = ValType::Ref {
    nullable: true,
    heap: super::super::encode::HeapType::Concrete(1),
};

fn describe(ty: Ty) -> String {
    match ty.kind() {
        // Boundary conversion for a diagnostic.
        TyKind::Obj(name, _) => name.render().replace('/', "."),
        TyKind::Nullable(inner) => format!("{}?", describe(inner)),
        _ => {
            let other = ty;
            format!("{other:?}")
        }
    }
}

/// The checked type carried into Wasm emission. A generated value block is a transparent
/// sequencing node: when it has no checked type of its own, its final child retains the exact
/// frontend type. This is the same common-IR contract used for physical block representation; it
/// does not derive a type from a callable name or operation shape.
fn expression_type(
    ir: &IrFile,
    declared: &HashMap<u32, Ty>,
    id: u32,
) -> Result<Option<Ty>, Unsupported> {
    let ty = match ir.expr(id) {
        IrExpr::Return(_)
        | IrExpr::Break { .. }
        | IrExpr::Continue { .. }
        | IrExpr::Throw { .. } => return Ok(None),
        IrExpr::Checked(checked_op)
            if matches!(
                &**checked_op,
                krusty::ir::IrCheckedOperation::PropertyWrite { .. }
            ) =>
        {
            Ty::Unit
        }
        IrExpr::Variable { .. }
        | IrExpr::SetValue { .. }
        | IrExpr::SetStatic { .. }
        | IrExpr::RunClassActivation(_)
        | IrExpr::SetField { .. }
        | IrExpr::PropertyWrite { .. }
        | IrExpr::While { .. }
        | IrExpr::InlineFrameMarker
        | IrExpr::Block { value: None, .. } => Ty::Unit,
        IrExpr::Block {
            value: Some(value), ..
        } if ir.checked_type(id).is_none() => return expression_type(ir, declared, *value),
        IrExpr::GetValue(slot) => match ir.logical_type(id) {
            Some(ty) => ty,
            None => *declared
                .get(slot)
                .ok_or_else(|| format!("a read of value {slot} before its declaration"))?,
        },
        // A cast or coercion to a type parameter the call site does not reify checks no class and
        // leaves the reference as it was, at that parameter's erasure, whatever type an inlined
        // copy of it is checked at (`v as T` with `T` an `Int`): a use at that type unboxes it.
        IrExpr::TypeOp {
            op: IrTypeOp::Cast | IrTypeOp::CastNonNull | IrTypeOp::ImplicitCoercion,
            type_operand,
            erased,
            ..
        } if type_operand.non_null().is_ty_param() => erased.unwrap_or(*type_operand),
        // A member access common lowering produced after checking has its declaration's type,
        // which is what the instruction leaves on the stack; a use at a narrower type casts.
        IrExpr::EnclosingInstance { inner, outer, .. } if ir.checked_type(id).is_none() => {
            let (class, field) = super::classes::enclosing_field(ir, *inner, *outer)
                .ok_or_else(|| "an enclosing instance without authenticated storage".to_string())?;
            ir.classes[class as usize].fields[field as usize].ty
        }
        IrExpr::GetField { class, index, .. }
        | IrExpr::LateinitInitialized { class, index, .. }
            if ir.checked_type(id).is_none() =>
        {
            ir.classes[*class as usize].fields[*index as usize].ty
        }
        IrExpr::MethodCall { class, index, .. } if ir.checked_type(id).is_none() => {
            let function = ir.classes[*class as usize].methods[*index as usize];
            ir.functions[function as usize].ret
        }
        // The accessor template is the value of a read and `Unit` for a write. A synthesized
        // property argument has no checked type of its own; it is the reference the convention
        // receives, so it is carried as one.
        IrExpr::LocalDelegateAccess(access) if ir.checked_type(id).is_none() => {
            let plan = ir
                .local_delegate_plans
                .get(access.plan as usize)
                .ok_or_else(|| {
                    "a local delegated-property access without its checked plan".to_string()
                })?;
            if access.value.is_some() {
                Ty::Unit
            } else {
                plan.getter.result
            }
        }
        IrExpr::LocalPropertyReference(_) if ir.checked_type(id).is_none() => Ty::obj("kotlin/Any"),
        IrExpr::PropertyRead { ty, .. } if ir.checked_type(id).is_none() => *ty,
        // Common lowering leaves a module property read at its declaration's type and records the
        // use's type on a separate coercion, as it does for a call; the read, through the getter
        // entry of another file or this file's storage, produces the declared type.
        IrExpr::Checked(checked_op)
            if ir.checked_type(id).is_none()
                && let krusty::ir::IrCheckedOperation::PropertyRead { target, .. } =
                    &**checked_op
                && let Some(property) = ir.referenced_module_properties.get(target) =>
        {
            property.ty
        }
        // A `when` without an `else` branch, such as a guard a counted loop's lowering adds, is a
        // statement: no branch's value can be its own.
        IrExpr::When { branches, .. }
            if ir.checked_type(id).is_none()
                && branches.iter().all(|(condition, _)| condition.is_some()) =>
        {
            Ty::Unit
        }
        // A `when` built after checking, as the suspend lowering builds the decision tree of a
        // suspending condition, names its result on the `when` itself rather than as a checked type.
        IrExpr::When { .. }
            if ir.checked_type(id).is_none() && ir.when_result_type(id).is_some() =>
        {
            ir.when_result_type(id).expect("guarded by the arm")
        }
        // A top-level property read has its storage's declared type.
        IrExpr::GetStatic(index) if ir.checked_type(id).is_none() => ir.statics[*index as usize].ty,
        // A shared cell's element is read, and a write evaluates to what it stored, at the
        // element's declared type.
        IrExpr::RefGet { elem, .. } | IrExpr::RefSet { elem, .. }
            if ir.checked_type(id).is_none() =>
        {
            *elem
        }
        // Common lowering leaves the inner call at its declaration's result, and records the
        // selected result on a separate coercion. Consume that exact provenance, not a type
        // reconstructed from the callee, operands or an enclosing use.
        IrExpr::Call { .. }
            if ir.checked_type(id).is_none()
                && let Some(&result) = ir.call_declared_ret.get(&id) =>
        {
            result
        }
        // A function-value invocation common lowering synthesized (such as the body of a
        // SAM-converted callable reference) yields its recorded semantic result.
        IrExpr::InvokeFunction { ret, .. } if ir.checked_type(id).is_none() => *ret,
        // A SAM-converted lambda may have no checked type to ask about; it is an instance of its
        // interface.
        IrExpr::Lambda {
            sam: Some(target), ..
        } if ir.checked_type(id).is_none() => Ty::obj_name(target.classifier),
        node => ir
            .checked_type(id)
            .ok_or_else(|| format!("{} without a checked type", describe_node(node)))?,
    };
    Ok((ty != Ty::Nothing).then_some(ty))
}

/// The numeric carriers, ordered so that Kotlin's mixed arithmetic widens to the greater one:
/// `Int + Long` is a `Long`, `Long + Float` a `Float`, `Float + Double` a `Double`.
fn rank(value: ValType) -> Option<u8> {
    match value {
        ValType::I32 => Some(0),
        ValType::I64 => Some(1),
        ValType::F32 => Some(2),
        ValType::F64 => Some(3),
        ValType::Ref { .. } => None,
    }
}

/// The Kotlin type a numeric carrier stands for when arithmetic widens to it.
fn widened(value: ValType) -> Ty {
    match value {
        ValType::I32 => Ty::Int,
        ValType::I64 => Ty::Long,
        ValType::F32 => Ty::Float,
        _ => Ty::Double,
    }
}

/// A loop the body is inside: the absolute depths `break` and `continue` branch to.
struct Loop {
    label: Option<String>,
    exit: u32,
    next: u32,
    /// Whether the loop's post-test condition is being lowered. kotlinc-wasm cannot compile a
    /// `continue` written there, so none is realized.
    in_condition: bool,
}

struct Body<'a> {
    array_range_checks: bool,
    classifiers: &'a dyn krusty::backend::BackendClassifierSource,
    module_name: &'a str,
    /// The module the module records of the body's file name, which a construction through
    /// another file's constructor entry is keyed by.
    program_module_name: &'a str,
    reference_file: u32,
    numbers: &'a ModuleInterfaces,
    plan: &'a ModuleSlotPlan,
    planned_tables: &'a HashMap<TypeName, Result<super::module_tables::ModuleTable, Unsupported>>,
    ir: &'a IrFile,
    module: &'a mut Module,
    runtime: &'a mut Runtime,
    functions: &'a [Option<u32>],
    /// The global holding each of the file's top-level properties.
    globals: &'a [u32],
    classes: Option<&'a FileClasses>,
    laid_out_classes: &'a LaidOutClasses,
    /// Exact source/dependency call targets registered before this body is emitted.
    calls: &'a FileCallTargets,
    /// Provider facts frozen for exactly the dependency identities this file calls.
    callables: &'a CheckedBackendCallables,
    inert_singleton_bindings: &'a HashSet<krusty::ir::ExprId>,
    properties: &'a PropertyRegistry,
    /// What this file's bodies record for the module about calls through `kotlin.Any`'s slots.
    reach: &'a std::cell::RefCell<FileReach>,
    unprinted_values: &'a objects::UnprintedValues<'a>,
    delegates: &'a local_delegates::Prepared,
    class_initializers: &'a class_statics::ClassInitializers,
    code: Code,
    /// Locals beyond the parameters, in index order.
    locals: Vec<ValType>,
    next_local: u32,
    /// IR value slot → (wasm local, Kotlin type).
    values: HashMap<u32, (u32, Ty)>,
    /// Slots of `Unit`-typed variables, which have no local.
    unit_values: HashSet<u32>,
    /// Slots whose local holds a shared cell rather than the value: slot → the cell's struct type.
    cells: HashMap<u32, u32>,
    /// The declared type of every variable in the body, read before the code that declares it
    /// is emitted: a block's type is its value's, and that value can be a variable the block
    /// itself declares (`n++` is `{ val old = n; n = old + 1; old }`).
    declared: HashMap<u32, Ty>,
    /// Calls a declaration-result coercion checks at their declared result: the call is
    /// emitted at that result, and the coercion tests the reference it leaves.
    declared_reads: HashSet<u32>,
    /// The operand already on the stack, whose read takes it as it is.
    emitted_operand: Option<u32>,
    /// Whether the read being emitted narrows its erased operand without a check, as kotlinc-wasm
    /// does where the operand is not declared with a type parameter.
    narrows_unchecked: bool,
    /// The initializer of each variable of the body that nothing assigns again; empty where the
    /// body's variables are not inventoried.
    initializers: HashMap<u32, krusty::ir::ExprId>,
    result: Ty,
    /// How many structured instructions enclose the current position.
    depth: u32,
    loops: Vec<Loop>,
    /// The `finally` regions whose protected code encloses the current position, innermost last.
    cleanups: Vec<exceptions::CleanupFrame>,
    /// The executable scope whose code this body emits: the function, the class's constructor or
    /// singleton, or the file's static initializer. Only the template ownership of a reified
    /// type operation reads it.
    scope: krusty::ir::IrEnclosure,
    /// `kotlin.Enum`'s `name` and `ordinal` for the enum constant whose construction is being
    /// lowered, taken by that construction's allocation.
    enum_base: Option<(Box<str>, u32)>,
    /// The callable reference a fun-interface conversion is wrapping in place while its operand is
    /// emitted, whose context arguments kotlinc-wasm leaves out of the reference's identity.
    fused_reference: Option<krusty::ir::ExprId>,
}

impl<'a> Body<'a> {
    /// A body whose values `0..parameters.len()` are its parameters, in its first locals.
    fn new(
        context: &FileContext<'a>,
        module: &'a mut Module,
        runtime: &'a mut Runtime,
        parameters: &[Ty],
        mut declared: HashMap<u32, Ty>,
        result: Ty,
    ) -> Self {
        // A dispatch receiver is the first entry in `parameters`, hence slot zero; ordinary
        // parameters follow it. They have no `Variable` node, so add their semantic declarations
        // to the same inventory explicitly.
        declared.extend(
            parameters
                .iter()
                .enumerate()
                .map(|(slot, ty)| (slot as u32, *ty)),
        );
        Self {
            module_name: context.module_name,
            program_module_name: context.program_module_name,
            reference_file: context.reference_file,
            array_range_checks: context.array_range_checks,
            classifiers: context.classifiers,
            numbers: context.numbers,
            plan: context.plan,
            planned_tables: context.planned_tables,
            ir: context.ir,
            module,
            runtime,
            functions: context.functions,
            globals: context.globals,
            classes: context.classes,
            laid_out_classes: context.laid_out_classes,
            calls: context.calls,
            callables: context.callables,
            inert_singleton_bindings: context.inert_singleton_bindings,
            properties: context.properties,
            reach: context.reach,
            unprinted_values: context.unprinted_values,
            delegates: context.delegates,
            class_initializers: context.class_initializers,
            code: Code::default(),
            locals: Vec::new(),
            next_local: parameters.len() as u32,
            // A `Unit` parameter's slot holds the `Unit` instance; a read of it is that value, as
            // a `Unit` local's is, so it needs no load.
            values: parameters
                .iter()
                .enumerate()
                .filter(|(_, ty)| **ty != Ty::Unit)
                .map(|(slot, ty)| (slot as u32, (slot as u32, *ty)))
                .collect(),
            unit_values: parameters
                .iter()
                .enumerate()
                .filter(|(_, ty)| **ty == Ty::Unit)
                .map(|(slot, _)| slot as u32)
                .collect(),
            cells: HashMap::default(),
            declared,
            declared_reads: HashSet::default(),
            emitted_operand: None,
            narrows_unchecked: false,
            initializers: HashMap::default(),
            result,
            depth: 0,
            loops: Vec::new(),
            cleanups: Vec::new(),
            scope: krusty::ir::IrEnclosure::File,
            enum_base: None,
            fused_reference: None,
        }
    }

    /// Emit a function's body, `root`, returning `ret`.
    fn function_body(&mut self, root: u32, ret: Ty) -> Result<(), Unsupported> {
        // A body whose value completes returns it by leaving it on the stack; one whose every
        // path returns leaves the end unreachable, which `unreachable` states for the validator.
        let falls_through = match self.type_of(root)? {
            Some(ty) => carrier(ty)?.is_some(),
            None => false,
        };
        match carrier(ret)? {
            Some(_) if falls_through => self.value(root, ret),
            Some(_) => {
                self.statement(root)?;
                self.code.unreachable();
                Ok(())
            }
            None => self.statement(root),
        }
    }

    fn open(&mut self) -> u32 {
        self.depth += 1;
        self.depth - 1
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.code.end();
    }

    /// The relative depth of the structured instruction opened at absolute depth `target`.
    fn relative(&self, target: u32) -> u32 {
        self.depth - 1 - target
    }

    fn local(&mut self, ty: ValType) -> u32 {
        self.locals.push(ty);
        self.next_local += 1;
        self.next_local - 1
    }

    /// Emit a synthetic function with a separate instruction stream and local indices.
    fn synthetic_code<T>(
        &mut self,
        parameters: u32,
        emit: impl FnOnce(&mut Self) -> T,
    ) -> (T, Code, Vec<ValType>) {
        let saved_code = std::mem::take(&mut self.code);
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_next = std::mem::replace(&mut self.next_local, parameters);
        let saved_depth = std::mem::replace(&mut self.depth, 0);
        let result = emit(self);
        let code = std::mem::replace(&mut self.code, saved_code);
        let locals = std::mem::replace(&mut self.locals, saved_locals);
        self.next_local = saved_next;
        self.depth = saved_depth;
        (result, code, locals)
    }

    /// The checked Kotlin type of an expression, or `None` when it does not complete (`return`,
    /// `break`, a call answering `Nothing`).
    ///
    /// Every value comes with the type the frontend checked it at (`IrFile::logical_types`); the
    /// generator only picks the wasm carrier for it. A node that is a statement by its shape
    /// (a declaration, an assignment, a loop, a block with no value) yields `Unit`, and a jump
    /// yields nothing. A read of a value slot has its declaration's type. Anything else without
    /// a checked type declines rather than have this generator infer one.
    fn type_of(&self, id: u32) -> Result<Option<Ty>, Unsupported> {
        if let Some(&declared) = self
            .declared_reads
            .contains(&id)
            .then(|| self.ir.call_declared_ret.get(&id))
            .flatten()
        {
            return Ok(Some(declared));
        }
        expression_type(self.ir, &self.declared, id)
    }

    /// Kotlin's narrowing numeric conversion of `arg` to `target_ty` (`Long.toInt()`,
    /// `Double.toLong()`, `Double.toFloat()`, `Long.toByte()`): an integral value keeps its low
    /// bits, a floating value rounds towards zero saturating at the result's bounds with NaN as
    /// zero, and a `Double` becomes the nearest `Float`. Widening is the operand coercion above.
    fn numeric_narrowing(&mut self, arg: u32, target_ty: Ty) -> Result<(), Unsupported> {
        let signed = |ty| {
            matches!(
                ty,
                Ty::Byte | Ty::Short | Ty::Char | Ty::Int | Ty::Long | Ty::Float | Ty::Double
            )
        };
        let unsupported = || format!("a coercion to `{}`", describe(target_ty));
        let source_ty = self
            .type_of(arg)?
            .filter(|ty| signed(*ty))
            .ok_or_else(unsupported)?;
        if !signed(target_ty) {
            return Err(unsupported());
        }
        self.expression(arg)?;
        numeric_conversions::convert(&mut self.code, source_ty, target_ty)
    }

    /// Whether a cast of `arg` to `target` checks a reference against a scalar's box: the operand
    /// is carried as a reference and the target is a scalar-carried type or its nullable form.
    /// Every such scalar's box is keyed by its own classifier, so `UInt?` checks against the
    /// `UInt` box, never the `Int` one.
    fn is_primitive_cast(&self, arg: u32, target: Ty) -> bool {
        let scalar =
            |ty: Ty| matches!(carrier(ty), Ok(Some(ty)) if !matches!(ty, ValType::Ref { .. }));
        matches!(self.carrier_of(arg), Ok(Some(ValType::Ref { .. })))
            && match target.kind() {
                TyKind::Nullable(inner) => scalar(inner),
                _ => scalar(target),
            }
    }

    fn carrier_of(&self, id: u32) -> Result<Option<ValType>, Unsupported> {
        match self.type_of(id)? {
            Some(ty) => carrier(ty),
            None => Ok(None),
        }
    }

    /// Evaluate `id` for its effect only.
    fn statement(&mut self, id: u32) -> Result<(), Unsupported> {
        if self.is_elided_initializer_store(id)? {
            return Ok(());
        }
        let carried = self.carrier_of(id)?;
        self.expression(id)?;
        if carried.is_some() {
            self.code.drop_();
        }
        Ok(())
    }

    /// Evaluate the argument `id` of a parameter declared `param` and leave it in the parameter's
    /// carrier ([`parameter_carrier_of`]): a `Unit` argument is evaluated for its effects and the
    /// callee receives the `Unit` instance.
    pub(super) fn argument(&mut self, id: u32, param: Ty) -> Result<(), Unsupported> {
        self.value(id, param)?;
        self.unit_argument(param);
        Ok(())
    }

    /// Push the `Unit` instance a `Unit` parameter receives, after its argument was evaluated at
    /// its own type.
    pub(super) fn unit_argument(&mut self, param: Ty) {
        if param == Ty::Unit {
            let unit = self.runtime.unit_object(self.module);
            self.code.global_get(unit);
        } else if param == Ty::Nothing {
            // A `Nothing` parameter keeps its reference slot (see `parameter_carrier_of`), and its
            // argument produced no value. The call that reads it is unreachable, but it must
            // still be well typed.
            self.code.ref_null(NULL);
        }
    }

    /// Evaluate `id` and convert its value to the carrier of `target`.
    fn value(&mut self, id: u32, target: Ty) -> Result<(), Unsupported> {
        if self
            .emitted_operand
            .take_if(|emitted| *emitted == id)
            .is_some()
        {
            let source = self
                .type_of(id)?
                .ok_or("an operand emitted without a type")?;
            return self.coerce_emitted_value(source, target);
        }
        let reference = |ty: Ty| matches!(carrier(ty), Ok(Some(ValType::Ref { .. })));
        let id = if target.non_null().is_ty_param() {
            self.smart_cast_ref_operand(id)?
                .map_or(id, |(operand, _)| operand)
        } else {
            id
        };
        if !self.runtime.library().safe_call_also_reboxes_primitive
            && reference(target)
            && self.emit_preserved_reference_value(id, target)?
        {
            return Ok(());
        }
        let stored = match *self.ir.expr(id) {
            IrExpr::GetValue(slot) if !self.cells.contains_key(&slot) => {
                self.values.get(&slot).copied()
            }
            _ => None,
        };
        if let Some((local, declared)) =
            stored.filter(|&(_, declared)| reference(declared) && reference(target))
        {
            // A reference slot read where a reference is wanted hands over the reference it
            // holds. Reading it at its checked type first would unbox a boxed value an erased
            // local holds and box it again: a new reference where kotlinc keeps the same one.
            self.code.local_get(local);
            return self.coerce_emitted_read(id, declared, target);
        }
        let source_ty = self.completing_type(id)?;
        self.expression(id)?;
        // An operand may return, throw or enter a loop it never leaves before its enclosing value
        // use resumes, whatever type it is annotated with: an inlined `Nothing` body keeps its
        // caller's `Int`, and a statement-shaped one stays `Unit`. Only the common completion
        // proof removes the impossible conversion; `unreachable` discards whatever the operand
        // left and restores stack polymorphism. An inlined generic result may retain `Nothing`
        // yet complete normally, so a live operand still converts or fails below.
        if self.diverges(id) {
            self.code.unreachable();
            return Ok(());
        }
        let Some(source) = source_ty else {
            // An operand of type `Nothing` completes with no value, so what consumes it at a
            // carrier is unreachable. `unreachable` types the consumer: a store or a call is
            // well formed over the polymorphic stack it leaves.
            if carrier(target)?.is_some() {
                self.code.unreachable();
            }
            return Ok(());
        };
        if source == Ty::Unit && carrier(target)?.is_some() {
            krusty::trace_compiler!(
                "lower",
                "Wasm value {id} {:?} is Unit but is requested at {target:?}",
                self.ir.expr(id)
            );
        }
        self.coerce_emitted_read(id, source, target)
    }

    /// Convert the value of `operand`, already on the stack, as the read that consumes it.
    /// While [`krusty::kotlin_version::Quirk::ErasedLibraryReadIsUnchecked`] is reproduced, an operand that is not declared
    /// with a type parameter narrows without a check, as kotlinc-wasm reads it.
    fn coerce_emitted_read(
        &mut self,
        operand: u32,
        source: Ty,
        target: Ty,
    ) -> Result<(), Unsupported> {
        let unchecked = self
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::ErasedLibraryReadIsUnchecked)
            && !self.ir.operand_is_declared_type_parameter(operand);
        let outer = std::mem::replace(&mut self.narrows_unchecked, unchecked);
        let converted = self.coerce_emitted_value(source, target);
        self.narrows_unchecked = outer;
        converted
    }

    fn is_scalar_carrier(ty: Ty) -> bool {
        matches!(
            carrier(ty),
            Ok(Some(
                ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64
            ))
        )
    }

    fn smart_cast_ref_matches_primitive(
        &self,
        leaf: u32,
        inner_ty: Ty,
        primitive: Ty,
    ) -> Result<bool, Unsupported> {
        let narrowed = self.ir.checked_type(leaf).unwrap_or(inner_ty);
        let same_primitive = narrowed.non_null() == primitive;
        let plain_reference = narrowed.non_null().boxed_ref().is_none()
            && matches!(carrier(narrowed)?, Some(ValType::Ref { .. }));
        Ok(same_primitive || plain_reference)
    }

    /// Unwrap scalar smart-cast coercions over a reference operand so identity checks and erased
    /// reference reads see the original object reference instead of unboxing and re-boxing.
    pub(super) fn smart_cast_ref_operand(
        &self,
        mut operand: u32,
    ) -> Result<Option<(u32, Ty)>, Unsupported> {
        let mut primitive = None;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: inner,
            type_operand,
            ..
        } = self.ir.expr(operand)
        {
            if self.ir.declaration_result_coercions.contains(&operand)
                || type_operand.is_nullable()
                || !Self::is_scalar_carrier(*type_operand)
                || primitive.is_some_and(|primitive| primitive != *type_operand)
            {
                return Ok(None);
            }
            primitive = Some(*type_operand);
            operand = *inner;
        }
        let Some(primitive) = primitive else {
            return Ok(None);
        };
        let Some(inner_ty) = self.type_of(operand)? else {
            return Ok(None);
        };
        if !matches!(carrier(inner_ty)?, Some(ValType::Ref { .. })) {
            return Ok(None);
        }
        Ok(self
            .smart_cast_ref_matches_primitive(operand, inner_ty, primitive)?
            .then_some((operand, inner_ty)))
    }

    /// Under `-Xjvm-platform-behavior`, keep the original guarded reference across an inline block
    /// whose tail yields a reference-stored receiver (such as `value?.also {}`) instead of unboxing
    /// and re-boxing it at the block's scalar completion type.
    fn emit_preserved_reference_value(&mut self, id: u32, target: Ty) -> Result<bool, Unsupported> {
        fn has_reference_tail(
            body: &Body<'_>,
            expr: u32,
            primitive: Option<Ty>,
            pending: &mut HashMap<u32, Ty>,
        ) -> Result<bool, Unsupported> {
            match body.ir.expr(expr) {
                IrExpr::Block {
                    stmts,
                    value: Some(tail),
                } if !body.diverges(expr) => {
                    for &stmt in stmts {
                        if let IrExpr::Variable {
                            index, ty, init, ..
                        } = body.ir.expr(stmt)
                        {
                            let is_cell = matches!(
                                init,
                                Some(init) if body.ir.shared_cell_element(*init).is_some()
                                    || body.shared_cell_slot_read(*init).is_some()
                            );
                            if !is_cell && carrier(*ty)?.is_some() {
                                let declared =
                                    body.ir.erased_inline_declaration_type(stmt).unwrap_or(*ty);
                                pending.insert(*index, declared);
                            }
                        }
                    }
                    has_reference_tail(body, *tail, primitive, pending)
                }
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if !body.ir.declaration_result_coercions.contains(&expr) => {
                    if carrier(*type_operand)?.is_none() {
                        return Ok(false);
                    }
                    let next_primitive = if Body::is_scalar_carrier(*type_operand) {
                        if type_operand.is_nullable()
                            || primitive.is_some_and(|existing| existing != *type_operand)
                        {
                            return Ok(false);
                        }
                        Some(*type_operand)
                    } else if primitive.is_some() {
                        // A scalar coercion wrapping a reference coercion cannot be proved an
                        // identity-preserving smart-cast read.
                        return Ok(false);
                    } else {
                        None
                    };
                    has_reference_tail(body, *arg, next_primitive, pending)
                }
                IrExpr::GetValue(slot) if !body.cells.contains_key(slot) => {
                    let Some(declared) = pending
                        .get(slot)
                        .copied()
                        .or_else(|| body.values.get(slot).map(|&(_, declared)| declared))
                    else {
                        return Ok(false);
                    };
                    if !matches!(carrier(declared)?, Some(ValType::Ref { .. })) {
                        return Ok(false);
                    }
                    match primitive {
                        Some(prim) => {
                            let Some(inner_ty) = body.type_of(expr)? else {
                                return Ok(false);
                            };
                            body.smart_cast_ref_matches_primitive(expr, inner_ty, prim)
                        }
                        None => Ok(true),
                    }
                }
                _ => Ok(false),
            }
        }
        let reference = matches!(
            self.completing_type(id)?,
            Some(ty) if matches!(carrier(ty), Ok(Some(ValType::Ref { .. })))
        );
        if reference && matches!(self.ir.expr(id), IrExpr::GetValue(_)) {
            return Ok(false);
        }
        let mut pending = HashMap::default();
        if !has_reference_tail(self, id, None, &mut pending)? {
            return Ok(false);
        }
        match self.ir.expr(id).clone() {
            IrExpr::Block {
                stmts,
                value: Some(tail),
            } => {
                for statement in stmts {
                    self.statement(statement)?;
                }
                if !self.emit_preserved_reference_value(tail, target)? {
                    self.value(tail, target)?;
                }
                Ok(true)
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => {
                if !self.emit_preserved_reference_value(arg, target)? {
                    self.value(arg, target)?;
                }
                Ok(true)
            }
            IrExpr::GetValue(slot) => {
                let Some((local, declared)) = self.values.get(&slot).copied() else {
                    return Ok(false);
                };
                self.code.local_get(local);
                self.coerce_emitted_value(declared, target)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The type `id` completes with. An inline body spliced at its call keeps the `Nothing` (or no
    /// type) its blocks had around the callee's `return`, though they complete with the body's
    /// result; such a block completes with its value's type.
    fn completing_type(&self, id: u32) -> Result<Option<Ty>, Unsupported> {
        let ty = self.type_of(id)?;
        match self.ir.expr(id) {
            IrExpr::Block {
                value: Some(value), ..
            } if ty.is_none_or(|ty| ty == Ty::Nothing) && !self.diverges(id) => {
                self.completing_type(*value)
            }
            _ => Ok(ty),
        }
    }

    /// Whether evaluating `id` as a value never completes: it ends in a jump or a `throw`, or in an
    /// inline-return frame that no reachable exit leaves.
    fn diverges(&self, id: u32) -> bool {
        self.ir
            .expr_diverges_by(id, &|leaf, _| self.ir.loop_never_exits(leaf))
    }

    /// Convert the value already on the Wasm stack from its emitted declaration type to the type
    /// the checked use selected. Dependency bodies in particular retain a declaration type
    /// parameter while an independently analyzed caller sees its concrete substitution.
    fn coerce_emitted_value(&mut self, source_ty: Ty, target_ty: Ty) -> Result<(), Unsupported> {
        let source = source_ty;
        let target = target_ty;
        let Some(target) = carrier(target)? else {
            if carrier(source)?.is_some() {
                self.code.drop_();
            }
            return Ok(());
        };
        let Some(source) = carrier(source)? else {
            if source == Ty::Unit && target == REFERENCE {
                let unit = self.runtime.unit_object(self.module);
                self.code.global_get(unit);
                return Ok(());
            }
            return Err("a `Unit` value where a value is expected".to_string());
        };
        if source == target {
            // A value class travels as the object of its own class: an erased reference read as
            // one is asked first.
            if source == REFERENCE
                && source_ty.non_null() != target_ty.non_null()
                && !self.narrows_unchecked
            {
                if let Some(structure) = self.boxed_value_class_structure(target_ty) {
                    let value = self.local(REFERENCE);
                    self.code
                        .local_tee(value)
                        .ref_test(true, HeapType::Concrete(structure));
                    self.throw_class_cast_unless()?;
                    self.code.local_get(value);
                }
            }
            let erased_class = if source == REFERENCE
                && source_ty.non_null().is_ty_param()
                && !self.narrows_unchecked
                && self.is_classifier_cast(target_ty)
            {
                self.class_structure(target_ty.non_null())?
            } else {
                None
            };
            if let Some(structure) = erased_class {
                // An erased value read as a class of the program is asked for its layout first.
                let value = self.local(REFERENCE);
                self.code
                    .local_tee(value)
                    .ref_test(true, HeapType::Concrete(structure));
                self.throw_class_cast_unless()?;
                self.code.local_get(value);
            }
            // An `Int` stored where a `Byte`, `Short` or `Char` is declared (`b++` on a `Byte`)
            // wraps to that width. `UByte` and `UShort` keep their low bits on the same carrier.
            numeric_conversions::fit(&mut self.code, source_ty, target_ty);
            return Ok(());
        }
        if let (ValType::Ref { .. }, ValType::Ref { heap, .. }) = (source, target) {
            // The frontend checked the value is of the target type: a `String` read as `Any`
            // needs nothing, and one read back from an `Any` (a smart cast, a type parameter's
            // value) is cast to the runtime's string.
            if target != REFERENCE {
                // An erased reference read as `String` is asked first, as kotlinc-wasm asks it: a
                // value of another class is a `ClassCastException`, not an engine trap.
                if self.narrows_unchecked {
                    // kotlinc-wasm narrows an erased operand it did not declare with a type
                    // parameter by its representation only: a wrong class traps in the cast below.
                } else if source == REFERENCE && target_ty.non_null() == Ty::String {
                    let value = self.local(REFERENCE);
                    self.code.local_tee(value);
                    self.reference_type_test(Ty::String, true)?;
                    self.throw_class_cast_unless()?;
                    self.code.local_get(value);
                } else if source == REFERENCE && matches!(heap, HeapType::Concrete(_)) {
                    // A class of its own layout, a value class's box among them.
                    let value = self.local(REFERENCE);
                    self.code.local_tee(value).ref_test(true, heap);
                    self.throw_class_cast_unless()?;
                    self.code.local_get(value);
                }
                self.code.ref_cast(true, heap);
            }
            return Ok(());
        }
        match (source, target) {
            (ValType::Ref { .. }, _) if self.narrows_unchecked => return self.unbox(target_ty),
            (ValType::Ref { .. }, _) => return self.unbox_tested(target_ty),
            (_, ValType::Ref { .. }) if target == REFERENCE => return self.box_value(source_ty),
            _ => {}
        }
        match (rank(source), rank(target)) {
            (Some(from), Some(to)) if from < to => {
                numeric_conversions::widen(&mut self.code, source, target);
                Ok(())
            }
            _ => Err(format!(
                "a value carried as {source:?} where {target:?} is expected"
            )),
        }
    }

    /// Emit `id`, leaving its value on the stack when it has one.
    fn expression(&mut self, id: u32) -> Result<(), Unsupported> {
        // The checker recorded the runtime target of a cast to a type parameter. Use it for both
        // the cast and the instance test that guards a lowered safe cast.
        let node = match self.ir.expr(id).clone() {
            IrExpr::TypeOp {
                op: op @ (IrTypeOp::Cast | IrTypeOp::CastNonNull | IrTypeOp::InstanceOf),
                arg,
                erased: Some(erased),
                ..
            } => IrExpr::type_op(op, arg, erased),
            node => node,
        };
        if let Some(result) = self.class_is_instance_expression(&node) {
            return result;
        }
        if let Some(result) = self.library_member_expression(id, &node) {
            return result;
        }
        if let Some(result) = self.emitted_dependency_expression(id, &node) {
            return result;
        }
        match node {
            IrExpr::Const(constant) => self.constant(&constant)?,
            IrExpr::UnitInstance | IrExpr::InlineFrameMarker => {}
            IrExpr::AbsentArgument { ty } => self.absent_argument(ty)?,
            IrExpr::GetValue(slot) if self.cells.contains_key(&slot) => {
                return Err("a shared cell read as a value".to_string());
            }
            IrExpr::GetValue(slot) => {
                if let Some(&(_, Ty::Nothing)) = self.values.get(&slot) {
                    // A `Nothing` parameter holds no value: no call reaches a read of it.
                    self.code.unreachable();
                } else if let Some(&(local, declared)) = self.values.get(&slot) {
                    self.code.local_get(local);
                    // A smart cast reads the slot at a narrower type: `Int` out of an `Int?`
                    // local holding a box.
                    if let Some(read) = self.type_of(id)? {
                        if carrier(read)? != carrier(declared)? {
                            self.coerce_emitted_value(declared, read)?;
                        }
                    }
                } else if !self.unit_values.contains(&slot) {
                    return Err(format!("a read of value {slot} before its declaration"));
                } else if let Some(read) = self.type_of(id)? {
                    // A `Unit` slot read at a reference type is the `Unit` instance.
                    self.coerce_emitted_value(Ty::Unit, read)?;
                }
            }
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } if self.ir.shared_cell_element(init).is_some() => {
                self.shared_cell_variable(index, init)?
            }
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } if self.shared_cell_slot_read(init).is_some() => {
                self.shared_cell_alias(index, init)?
            }
            IrExpr::Variable {
                index, ty, init, ..
            } => match carrier(ty)? {
                None => {
                    self.unit_values.insert(index);
                    if let Some(init) = init {
                        self.statement(init)?;
                    }
                }
                Some(value) => {
                    let ty = self.ir.erased_inline_declaration_type(id).unwrap_or(ty);
                    let local = self.local(carrier(ty)?.unwrap_or(value));
                    self.values.insert(index, (local, ty));
                    if self.inert_singleton_bindings.contains(&id) {
                        // The nullable reference local's Wasm default is sufficient: every read
                        // is erased at an authenticated dependency call, and the exact singleton
                        // access was proved to have no initialization effect.
                    } else if self.ir.deferred_local_types.contains_key(&id) {
                        // A local declared without an initializer holds a target-neutral zero
                        // that stands for its type's own: a Wasm local starts at it, whatever the
                        // carrier, where the placeholder constant has no value of an unsigned
                        // type's carrier.
                    } else if let Some(init) = init {
                        self.value(init, ty)?;
                        self.code.local_set(local);
                    }
                }
            },
            IrExpr::SetValue { var, .. } if self.cells.contains_key(&var) => {
                return Err("an assignment replacing a shared cell".to_string());
            }
            IrExpr::SetValue { var, value } => match self.values.get(&var).copied() {
                Some((local, ty)) => {
                    self.value(value, ty)?;
                    self.code.local_set(local);
                }
                None if self.unit_values.contains(&var) => self.statement(value)?,
                None => return Err(format!("an assignment to undeclared value {var}")),
            },
            IrExpr::GetStatic(index) => {
                self.initialize_static_owner(index)?;
                self.code.global_get(self.globals[index as usize]);
                // A read of a `lateinit` top-level property is guarded unless it is the raw
                // storage read `::p.isInitialized` compares with null.
                let declaration = &self.ir.statics[index as usize];
                if declaration.is_lateinit && !self.ir.lateinit_initialization_probes.contains(&id)
                {
                    let name = declaration.name.clone();
                    let Some(reference @ ValType::Ref { .. }) = carrier(declaration.ty)? else {
                        return Err("a `lateinit` read without a reference carrier".to_string());
                    };
                    self.guard_lateinit(reference, &name)?;
                }
            }
            IrExpr::RunClassActivation(steps) => self.run_activation_steps(&steps, None)?,
            IrExpr::SetStatic { index, value } => {
                let ty = self.ir.statics[index as usize].ty;
                self.value(value, ty)?;
                self.initialize_static_owner(index)?;
                self.code.global_set(self.globals[index as usize]);
            }
            IrExpr::Block { stmts, value } => {
                for statement in stmts {
                    self.statement(statement)?;
                }
                // The block's value is delivered at the type the block completes with, which an
                // inline body's erased generic result is narrower than at its call.
                if let Some(value) = value {
                    // A block typed apart from its value (`fun f(): Any = g()` over a `Unit` call)
                    // leaves its value converted to the block's own type.
                    match self.completing_type(id)? {
                        Some(ty) => self.value(value, ty)?,
                        None => self.expression(value)?,
                    }
                }
            }
            IrExpr::Return(Some(value)) if matches!(self.ir.expr(value), IrExpr::NoResult) => {
                // The body ends on a `Nothing` read, so no result exists; the return completes
                // with the default of the function's own result carrier.
                match carrier(self.result)? {
                    Some(ValType::I32) => {
                        self.code.i32_const(0);
                    }
                    Some(ValType::I64) => {
                        self.code.i64_const(0);
                    }
                    Some(ValType::F32) => {
                        self.code.f32_const(0.0);
                    }
                    Some(ValType::F64) => {
                        self.code.f64_const(0.0);
                    }
                    Some(ValType::Ref { .. }) => {
                        self.code.ref_null(NULL);
                    }
                    None => {}
                }
                self.control_transfer(exceptions::Transfer::Return, None)?;
            }
            IrExpr::Return(value) => {
                match (value, carrier(self.result)?) {
                    (Some(value), Some(_)) => self.value(value, self.result)?,
                    (Some(value), None) => self.statement(value)?,
                    (None, Some(_)) => {
                        return Err("a `return` of no value from a non-`Unit` function".into());
                    }
                    (None, None) => {}
                }
                self.control_transfer(exceptions::Transfer::Return, None)?;
            }
            IrExpr::When { branches, .. } => self.when(id, &branches)?,
            IrExpr::While {
                cond,
                body,
                update,
                post_test,
                label,
                inline_return_frame: _,
            } => self.while_(cond, body, update, post_test, label)?,
            IrExpr::Break { label, .. } => {
                let target = self.find_loop(label.as_deref())?.exit;
                self.control_transfer(exceptions::Transfer::Branch(target), None)?;
            }
            IrExpr::Continue { label } => {
                let frame = self.find_loop(label.as_deref())?;
                if frame.in_condition {
                    return Err("a `continue` in a do/while condition".to_string());
                }
                let target = frame.next;
                self.control_transfer(exceptions::Transfer::Branch(target), None)?;
            }
            IrExpr::PrimitiveBinOp { op, lhs, rhs, zero_divisor, .. } => {
                self.binary(id, op, lhs, rhs, zero_divisor)?
            },
            IrExpr::Equality { op, mode, lhs, rhs } => self.equality(op, mode, lhs, rhs)?,
            IrExpr::RefGet { holder, elem } => self.shared_cell_read(holder, elem)?,
            IrExpr::RefSet {
                holder,
                elem,
                value,
            } => self.shared_cell_write(id, holder, elem, value)?,
            IrExpr::PrimitiveNeg { operand, ty } => match carrier(ty)? {
                Some(ValType::I32) => {
                    self.code.i32_const(0);
                    self.value(operand, ty)?;
                    self.code.op(SUB32);
                }
                Some(ValType::I64) => {
                    self.code.i64_const(0);
                    self.value(operand, ty)?;
                    self.code.op(SUB64);
                }
                Some(ValType::F32) => {
                    self.value(operand, ty)?;
                    self.code.op(0x8c);
                }
                Some(ValType::F64) => {
                    self.value(operand, ty)?;
                    self.code.op(0x9a);
                }
                _ => return Err(format!("negation of `{}`", describe(ty))),
            },
            IrExpr::StringConcat(parts, ..) => {
                for (position, part) in parts.iter().enumerate() {
                    self.string_of(*part)?;
                    if position > 0 {
                        self.code.call(self.runtime.string_concat);
                    }
                }
                if parts.is_empty() {
                    self.runtime
                        .string_constant(self.module, &mut self.code, &[]);
                }
            }
            // A static function a class owns (a local function lifted out of a member, its
            // receiver captured as a parameter) is called as one the file owns: a wasm function
            // has no container, so the owner says nothing about the call.
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                args,
            } if let Callee::Local { function, .. } | Callee::ClassStatic { function, .. } =
                &**call_callee =>
            {
                let params = self.ir.functions[*function as usize].params.clone();
                if params.len() != args.len() {
                    return Err("a call whose arguments do not match its parameters".into());
                }
                for (parameter, &arg) in args.iter().enumerate() {
                    self.function_argument(*function, parameter as u32, arg)?;
                }
                let function = self.emitted_function(*function)?;
                self.code.call(function);
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                args,
            } if let Callee::Module { target, params, .. }
            | Callee::CrossFile {
                module_target: Some(target),
                params,
                ..
            } = &**call_callee =>
            {
                let function = self
                    .calls
                    .module(*target)
                    .ok_or_else(|| "an unregistered source callable identity".to_string())?;
                self.direct_call(function, params, &args)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                args,
            } if let Callee::ModuleDefaultEntry {
                provider,
                params,
                dispatch_receiver_ty,
                continuation,
                ..
            } = &**call_callee =>
            {
                let function = self
                    .calls
                    .module_default(*provider)
                    .ok_or_else(|| "an unregistered source default entry".to_string())?;
                let mut frame = dispatch_receiver_ty
                    .iter()
                    .copied()
                    .chain(params.iter().copied())
                    .collect::<Vec<_>>();
                frame.extend(std::iter::repeat_n(
                    Ty::Int,
                    krusty::backend::default_arguments::mask_words(params.len()),
                ));
                // A suspend entry's continuation follows the masks.
                frame.extend(*continuation);
                self.direct_call(function, &frame, &args)?;
            }
            // Only the file that declares the class lays its object out, so its entry for the
            // constructor's defaults constructs it.
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                args,
            } if let Callee::ModuleConstructorDefaultEntry {
                constructor,
                outer,
                params,
                ..
            } = &**call_callee =>
            {
                let function = self
                    .calls
                    .instance(
                        &krusty::backend::instance_links::InstanceEntry::ConstructorDefaults {
                            module: self.program_module_name.into(),
                            declaration: *constructor,
                        },
                    )
                    .ok_or_else(|| {
                        "a cross-file construction leaving arguments to a constructor its file \
                         does not expose"
                            .to_string()
                    })?;
                let mut frame = outer.iter().copied().collect::<Vec<_>>();
                frame.extend_from_slice(params);
                frame.extend(std::iter::repeat_n(
                    Ty::Int,
                    krusty::backend::default_arguments::mask_words(params.len()),
                ));
                self.direct_call(function, &frame, &args)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                args,
            } if let Callee::DependencySupportEntry { entry, params, .. } = &**call_callee => {
                let function = self
                    .calls
                    .instance(
                        &krusty::backend::instance_links::InstanceEntry::DependencySupport(
                            entry.clone(),
                        ),
                    )
                    .ok_or_else(|| {
                        "a dependency support call whose entry was not linked".to_string()
                    })?;
                self.direct_call(function, params, &args)?;
            }
            // Only a function whose whole body is the call realizes `js(…)`, by importing it.
            IrExpr::Call {
                callee: ref call_callee,
                ..
            } if let Callee::External { target, .. } = &**call_callee
                && self.callables.callable(*target).is_some_and(|fact| {
                    fact.compiler_operation()
                        == Some(krusty::backend::BackendCompilerIntrinsic::JsCode)
                }) =>
            {
                return Err("a `js(…)` call that is not its function's whole body".into());
            }
            // The target stdlib's own `typeOf` body only says it is a compiler intrinsic.
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                args,
            } if let Callee::External {
                target,
                substitutions,
                defaults,
                extension_receiver_parameter: None,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && self.is_array_storage_copy(*target) =>
            {
                self.array_storage_copy(*target, substitutions, &args)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                defaults,
                extension_receiver_parameter,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && let Some(call) = self.array_storage_call(*target) =>
            {
                self.lower_array_storage_call(
                    call,
                    dispatch_receiver,
                    *extension_receiver_parameter,
                    &args,
                )?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                params,
                defaults,
                extension_receiver_parameter: None,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && params.as_slice() == [Ty::Int]
                && self.callables.callable(*target).is_some_and(|fact| {
                    fact.compiler_operation()
                        == Some(krusty::backend::BackendCompilerIntrinsic::ArrayGet)
                }) =>
            {
                let (Some(receiver), [index]) = (dispatch_receiver, args.as_slice()) else {
                    return Err("an authenticated array read with malformed operands".into());
                };
                let array = self.type_of(receiver)?.ok_or("an array read without its type")?;
                let checked = self.ir.array_read_null_check(array).wasm;
                self.array_get(receiver, *index, checked)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                defaults,
                extension_receiver_parameter: None,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && self.callables.callable(*target).is_some_and(|fact| {
                    fact.compiler_operation()
                        == Some(krusty::backend::BackendCompilerIntrinsic::ArraySet)
                }) =>
            {
                let (Some(receiver), [index, value]) = (dispatch_receiver, args.as_slice()) else {
                    return Err("an authenticated array store with malformed operands".into());
                };
                self.array_set(receiver, *index, *value)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                defaults,
                extension_receiver_parameter: None,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && self.callables.callable(*target).is_some_and(|fact| {
                    fact.compiler_operation()
                        == Some(krusty::backend::BackendCompilerIntrinsic::StringCompare)
                }) =>
            {
                let (Some(receiver), [other]) = (dispatch_receiver, args.as_slice()) else {
                    return Err("an authenticated string comparison with malformed operands".into());
                };
                self.value(receiver, Ty::String)?;
                self.value(*other, Ty::String)?;
                let function = self.runtime.string_compare(self.module);
                self.code.call(function);
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                defaults,
                extension_receiver_parameter,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && self.callables.callable(*target).is_some_and(|fact| {
                    fact.compiler_operation()
                        == Some(krusty::backend::BackendCompilerIntrinsic::StringPlus)
                }) =>
            {
                // The member `String.plus(Any?)` and the extension `String?.plus(Any?)` are the
                // concatenation a template makes of its two operands.
                let (receiver, other) =
                    match (dispatch_receiver, args.as_slice(), *extension_receiver_parameter) {
                        (Some(receiver), [other], None) => (receiver, *other),
                        (None, [receiver, other], Some(0)) => (*receiver, *other),
                        _ => {
                            return Err("an authenticated `String.plus` with malformed operands"
                                .into())
                        }
                    };
                self.string_of(receiver)?;
                self.string_of(other)?;
                self.code.call(self.runtime.string_concat);
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target, defaults, ..
            } = &**call_callee
                && defaults.is_empty()
                && let Some(krusty::backend::BackendCompilerIntrinsic::CharArrayToString(range)) =
                    self.callables
                        .callable(*target)
                        .and_then(|fact| fact.compiler_operation()) =>
            {
                // The extension form carries its receiver as the dispatch receiver or as the
                // first argument; either way it is the char array, first.
                let operands: Vec<u32> = dispatch_receiver.into_iter().chain(args).collect();
                self.char_array_to_string(range, &operands)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target, defaults, ..
            } = &**call_callee
                && defaults.is_empty()
                && self.callables.callable(*target).is_some_and(|fact| {
                    fact.compiler_operation()
                        == Some(krusty::backend::BackendCompilerIntrinsic::StringSubSequence)
                }) =>
            {
                let (Some(receiver), [start, end]) = (dispatch_receiver, args.as_slice()) else {
                    return Err("an authenticated string slice with malformed operands".into());
                };
                self.string_sub_sequence(receiver, *start, *end)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                args,
            } if let Callee::External { target, params, .. } = &**call_callee
                && self.callables.callable(*target).is_some_and(|fact| {
                    fact.compiler_operation()
                        == Some(
                            krusty::backend::BackendCompilerIntrinsic::StartCoroutineUninterceptedOrReturn,
                        )
                }) =>
            {
                self.start_coroutine_unintercepted_or_return(&args, params)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                ret,
                defaults,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && let Some(field) = self.throwable_field(*target) =>
            {
                self.throwable_field_read(field, false, dispatch_receiver, &args, *ret)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External { target, params, ret, defaults, .. } = &**call_callee
                && defaults.is_empty()
                && self.is_throwable_suppressed_setter(*target) =>
            {
                self.throwable_suppressed_write(dispatch_receiver, &args, params, *ret)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                ret,
                defaults,
                extension_receiver_parameter,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && let Some(conversion) = self
                    .callables
                    .callable(*target)
                    .and_then(js_references::call_of) =>
            {
                // Source calls carry the extension in the receiver slot. Linked KLIB calls
                // record the same operand as the declaration header's first argument.
                let receiver = match (
                    dispatch_receiver,
                    args.as_slice(),
                    *extension_receiver_parameter,
                ) {
                    (Some(receiver), [], None) => receiver,
                    (None, [receiver], Some(0)) => *receiver,
                    _ => {
                        return Err(
                            "a JavaScript reference conversion with malformed operands".into()
                        )
                    }
                };
                self.js_reference_conversion(conversion, receiver, *ret)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                params,
                ret,
                defaults,
                extension_receiver_parameter,
                ..
            } = &**call_callee
                && let Some(operation) = self
                    .callables
                    .callable(*target)
                    .and_then(|fact| fact.compiler_operation())
                    .and_then(intrinsic_operations::member_operation) =>
            {
                intrinsic_operations::call_frame(
                    operation,
                    params,
                    *ret,
                    defaults,
                    *extension_receiver_parameter,
                )?;
                self.intrinsic(operation, dispatch_receiver, &args)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: Some(receiver),
                args,
            } if function_values::is_function_value_invocation(self.ir, self.callables, id)
                && let Callee::External { params, ret, .. } = &**call_callee =>
            {
                self.invoke_function(receiver, &args, params, *ret)?;
            }
            IrExpr::Call {
                dispatch_receiver: Some(receiver),
                args,
                ..
            } if let Some(member) = any_members::call_member(self.ir, self.callables, id) => {
                self.dependency_any_member_call(member, receiver, &args)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: Some(receiver),
                args,
            } if let Callee::External {
                target, defaults, ..
            } = &**call_callee
                && defaults.is_empty()
                && self
                    .callables
                    .callable(*target)
                    .is_some_and(string_builders::declared_by_string_builder) =>
            {
                self.string_builder_call(*target, receiver, &args)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::External {
                target,
                params,
                ret,
                defaults,
                extension_receiver_parameter: None,
                ..
            } = &**call_callee
                && defaults.is_empty()
                && self.scalar_operation_of(*target).is_some() =>
            {
                self.scalar_operation_call(id, *target, dispatch_receiver, params, *ret, &args)?;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::Intrinsic { operation, .. } = &**call_callee => {
                if operation.enum_reflection_classifier().is_some_and(|classifier| {
                    self.ir.is_reified_template_operation(self.scope, classifier)
                }) {
                    // Only a reified declaration's own template reads the constants of its
                    // unsubstituted parameter. It keeps the arguments' effects, then traps as a
                    // template's type test does.
                    for argument in args {
                        self.statement(argument)?;
                    }
                    self.code.unreachable();
                } else {
                    self.intrinsic(*operation, dispatch_receiver, &args)?
                }
            }
            IrExpr::TypeOp {
                op,
                arg,
                type_operand,
                klib,
                ..
            } => self.type_operation(id, op, arg, type_operand, klib.wasm)?,
            IrExpr::NotNullAssert { operand, .. }
                if let Some((erased, primitive)) = self.asserted_declaration_number(operand) =>
            {
                self.value(erased, objects::any())?;
                self.require_nonnull_reference(REFERENCE)?;
                self.number_read(primitive)?;
            }
            IrExpr::NotNullAssert { operand, .. } => {
                let operand_carrier = self.carrier_of(operand)?;
                // `!!` on a nullable scalar reads the box back to its carrier. The box is keyed
                // by the scalar's classifier, so a signed or an unsigned value reads through the
                // same `unbox`, which declines a scalar with no box form.
                let scalar_result = matches!(
                    self.carrier_of(id)?,
                    Some(ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64)
                );
                if let (Some(reference @ ValType::Ref { .. }), true) =
                    (operand_carrier, scalar_result)
                {
                    let result_ty = self
                        .type_of(id)?
                        .ok_or("a not-null assertion without a result type")?;
                    self.assert_nonnull_reference(operand, reference)?;
                    self.unbox_tested(result_ty.non_null())?;
                } else if let Some(reference @ ValType::Ref { .. }) = operand_carrier {
                    self.assert_nonnull_reference(operand, reference)?;
                } else {
                    self.expression(operand)?;
                }
            }
            IrExpr::New {
                internal,
                args,
                ctor_params,
                external_target,
                defaults,
                default_prefix_count,
                ..
            } => {
                self.new_object(
                    id,
                    internal,
                    &args,
                    ctor_params.as_deref(),
                    external_target,
                    dependency_exports::OmittedArguments {
                        ordinals: &defaults,
                        prefix: default_prefix_count,
                    },
                )?;
            }
            IrExpr::EnumConstant {
                name,
                ordinal,
                construction,
                published: None,
                ..
            } => self.enum_constant(&name, ordinal, construction)?,
            IrExpr::NoSuchEnumConstant { classifier, name } => {
                self.no_such_enum_constant(classifier, name)?
            }
            IrExpr::Throw { operand } => self.throw_value(operand)?,
            IrExpr::Vararg {
                array_type,
                spreads,
                elements,
                spreads_read_when_filled,
            } => {
                self.array_literal(
                    array_type,
                    &spreads,
                    &elements,
                    spreads_read_when_filled.wasm,
                )?;
            }
            IrExpr::NewArray { array_type, size } => self.new_array(array_type, size)?,
            IrExpr::Try {
                body,
                catches,
                finally,
                result,
            } => {
                self.try_catch(body, &catches, finally, result)?;
            }
            IrExpr::EnclosingInstance {
                receiver,
                inner,
                outer,
            } => {
                self.enclosing_instance(receiver, inner, outer)?;
            }
            IrExpr::GetField {
                receiver,
                class,
                index,
            } => {
                self.guarded_field_read(receiver, class, index)?;
                // A field's storage instruction leaves its declared field type on the stack (with
                // `Unit` fields stored as a singleton reference), whereas an inlined generic read
                // (`WrapperDelegate<T>.value`) or `Unit` consumer may check at a substituted or
                // carrier-free type.
                let declared = self.ir.classes[class as usize].fields[index as usize].ty;
                let stored = if declared == Ty::Unit
                    && !self.ir.shared_class_capture_fields.contains_key(&(class, index))
                {
                    Ty::nullable(Ty::Unit)
                } else {
                    declared
                };
                match self.type_of(id)? {
                    Some(target) => self.coerce_emitted_value(stored, target)?,
                    None if carrier(stored)?.is_some() => {
                        self.code.drop_();
                    }
                    None => {}
                }
            }
            // The raw field a `lateinit` read would guard, for `::p.isInitialized` to compare with
            // null: the same read as an ordinary field's, without the guard.
            IrExpr::LateinitInitialized {
                receiver,
                class,
                index,
            } => self.field_read(receiver, class, index)?,
            IrExpr::LateinitCheck { operand, name } => self.lateinit_check(operand, &name)?,
            IrExpr::SetField {
                receiver,
                class,
                index,
                value,
            } => self.field_write(receiver, class, index, value)?,
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args, ..
            } => self.method_call(class, index, receiver, &args)?,
            // `Unit` has no carrier: its one value is the absence of one.
            IrExpr::SingletonValue { .. } if self.carrier_of(id)?.is_none() => {}
            IrExpr::SingletonValue { classifier } => self.singleton(classifier)?,
            // The shared enum lowering realized every enum this file declares; a constant of
            // another file's enum is read through the entry that file exports.
            IrExpr::EnumEntry {
                self_receiver: Some(receiver),
                ..
            } => self.expression(receiver)?,
            IrExpr::EnumEntry {
                classifier,
                name,
                self_receiver: None,
            } => {
                let entry = self
                    .calls
                    .instance(
                        &krusty::backend::instance_links::InstanceEntry::EnumConstant(
                            krusty::backend::EnumConstant { classifier, name },
                        ),
                    )
                    .ok_or_else(|| {
                        // Boundary conversion for a diagnostic.
                        format!(
                            "an enum another file declares (`{}`)",
                            classifier.render().replace('/', ".")
                        )
                    })?;
                self.code.call(entry);
            }
            // So are `values()` and `valueOf`, which read those constants.
            IrExpr::EnumValues { classifier } => self.dependency_enum_member(
                classifier,
                krusty::backend::enums::StaticMember::Values,
                None,
            )?,
            IrExpr::EnumValueOf {
                classifier, arg, ..
            } => self.dependency_enum_member(
                classifier,
                krusty::backend::enums::StaticMember::ValueOf,
                Some(arg),
            )?,
            IrExpr::EnumEntries { classifier } => self.dependency_enum_member(
                classifier,
                krusty::backend::enums::StaticMember::Entries,
                None,
            )?,
            IrExpr::PropertyRead {
                receiver: Some(receiver),
                ..
            } => {
                self.realized_property_read(id, receiver)?;
            }
            IrExpr::PropertyWrite {
                receiver: Some(receiver),
                value,
                ..
            } => self.realized_property_write(id, receiver, value)?,
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::PropertyRead {
                    target,
                    dispatch_receiver,
                    extension_receiver: None,
                    context_arguments,
                    ..
                } = &**checked_op
                    && context_arguments.is_empty() =>
            {
                self.property_read(Some(id), *target, *dispatch_receiver)?
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch: krusty::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments,
                    parameters,
                    ..
                } = &**checked_op
                    && parameters.is_empty()
                    && arguments.is_empty()
                    && let Some(element) = self.array_storage_property(*target) =>
            {
                self.array_storage_read(element, *receiver)?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch: krusty::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments,
                    parameters,
                    ..
                } = &**checked_op
                    && parameters.is_empty()
                    && arguments.is_empty()
                    && self.is_string_chars_property(*target) =>
            {
                self.string_storage(*receiver)?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead { target, .. } =
                    &**checked_op
                    && self.is_array_size_property(*target) =>
            {
                self.checked_array_size(checked_op)?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch: krusty::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments,
                    parameters,
                    ..
                } = &**checked_op
                    && parameters.is_empty()
                    && arguments.is_empty()
                    && self.is_scalar_value_storage(*target) =>
            {
                self.scalar_value_storage_read(*target, *receiver)?;
            }
            // `name` and `ordinal` are `kotlin.Enum`'s, and an enum constant answers both from
            // the `$Enum` fields its struct leads with.
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && let Some(member) =
                        krusty::backend::enums::base_member(self.callables, *target) =>
            {
                self.enum_member(member, *receiver)?
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch:
                        dispatch @ (krusty::ir::IrPropertyDispatch::Ordinary
                        | krusty::ir::IrPropertyDispatch::Super { .. }),
                    receiver,
                    arguments,
                    parameters,
                    result,
                    source_receiver: Some(_),
                    ..
                } = &**checked_op
                    && parameters.is_empty()
                    && let Some(field) = self.throwable_field_property(*target) =>
            {
                // A `super` read names the base's own accessor, which reads the runtime's storage;
                // every other read dispatches, since a class may override the accessor.
                let own = matches!(dispatch, krusty::ir::IrPropertyDispatch::Super { .. });
                self.throwable_field_read(field, own, *receiver, arguments, *result)?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyWrite {
                    target,
                    dispatch:
                        krusty::ir::IrPropertyDispatch::Ordinary
                        | krusty::ir::IrPropertyDispatch::Super { .. },
                    receiver,
                    arguments,
                    parameters,
                    result,
                    source_receiver: Some(_),
                    ..
                } = &**checked_op
                    && self.callables.property(*target)
                        .and_then(|property| property.setter)
                        .is_some_and(|setter| self.is_throwable_suppressed_setter(setter)) =>
            {
                self.throwable_suppressed_write(*receiver, arguments, parameters, *result)?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch: krusty::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments,
                    parameters,
                    ..
                } = &**checked_op
                    && parameters.is_empty()
                    && arguments.is_empty()
                    && let Some(kind) = self.class_name_property(*target) =>
            {
                self.class_name(kind, *receiver)?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch: krusty::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments,
                    parameters,
                    ..
                } = &**checked_op
                    && parameters.is_empty()
                    && arguments.is_empty()
                    && self.is_string_length_property(*target) =>
            {
                self.intrinsic(IrIntrinsic::StringLength, Some(*receiver), &[])?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch: krusty::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments,
                    parameters,
                    ..
                } = &**checked_op
                    && parameters.is_empty()
                    && arguments.is_empty()
                    && self.is_string_builder_property(*target) =>
            {
                self.string_builder_property(*target, *receiver)?;
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::PropertyWrite {
                    target,
                    dispatch_receiver,
                    extension_receiver: None,
                    context_arguments,
                    value,
                    ..
                } = &**checked_op
                    && context_arguments.is_empty() =>
            {
                self.property_write(Some(id), *target, *dispatch_receiver, *value)?
            }
            // An extension or context property this file does not lay out: another file of the
            // module declares it and exports its accessors' entries. A local one was realized as
            // a call of its accessor before emission.
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::PropertyRead {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    ..
                } = &**checked_op =>
            {
                let declared = context_arguments
                    .iter()
                    .copied()
                    .chain(*extension_receiver)
                    .collect::<Vec<_>>();
                self.module_receiver_property(*target, *dispatch_receiver, &declared, None)?
            }
            IrExpr::Checked(ref checked_op)
                if let krusty::ir::IrCheckedOperation::PropertyWrite {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    value,
                    ..
                } = &**checked_op =>
            {
                let declared = context_arguments
                    .iter()
                    .copied()
                    .chain(*extension_receiver)
                    .collect::<Vec<_>>();
                self.module_receiver_property(*target, *dispatch_receiver, &declared, Some(*value))?
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: Some(receiver),
                args,
            } if let Callee::Local { function, .. } = &**call_callee => {
                self.local_member_call(*function, receiver, &args)?
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: Some(receiver),
                args,
            } if matches!(
                &**call_callee,
                Callee::Virtual { .. } | Callee::Super { .. }
            ) =>
            {
                self.member_call(call_callee, receiver, &args)?
            }
            IrExpr::BottomValue {
                producer,
                completion,
            } => {
                self.expression(producer)?;
                if completion.diverges_when_discarded() {
                    self.code.unreachable();
                }
            }
            IrExpr::Lambda {
                impl_fn,
                captures,
                sam,
                ..
            } => {
                let equality = match sam.as_deref() {
                    Some(target) => self.sam_conversion_equality(target, captures.len())?,
                    None => function_values::FunctionEquality::Identity,
                };
                // kotlinc-wasm drops the contexts a reference converted in place binds from the
                // conversion's equality and hash.
                self.fused_reference = sam
                    .as_deref()
                    .filter(|target| {
                        target.function_adapter
                            && self
                                .runtime
                                .library()
                                .fused_conversion_ignores_reference_contexts
                    })
                    .and_then(|_| captures.first().copied());
                let value = self.function_value(id, impl_fn, &captures, equality, sam.as_deref());
                self.fused_reference = None;
                value?;
            }
            IrExpr::CallableReference(reference) => self.callable_reference(id, &reference)?,
            IrExpr::InvokeFunction {
                func,
                args,
                params,
                ret,
                ..
            } => self.invoke_function(func, &args, &params, ret)?,
            IrExpr::KClassLiteral {
                classifier, value, ..
            } => self.class_literal(classifier, value)?,
            IrExpr::LocalDelegateAccess(access) => self.local_delegate_access(id, access)?,
            IrExpr::LocalPropertyReference(reference) => {
                self.local_property_reference(&reference)?
            }
            IrExpr::Call { callee, .. } => {
                return Err(format!("a call to {}", callee_kind(&callee)));
            }
            IrExpr::Checked(operation) => {
                return Err(format!(
                    "the expression `Checked` ({})",
                    checked_operation_name(&operation)
                ));
            }
            other => return Err(describe_node(&other)),
        }
        Ok(())
    }

    /// Call `function` with `args`. A call to a top-level function of another file initializes
    /// that file once the operands are evaluated, as the call is what first touches the file.
    fn direct_call(
        &mut self,
        function: u32,
        params: &[Ty],
        args: &[u32],
    ) -> Result<(), Unsupported> {
        if params.len() != args.len() {
            return Err("a call whose arguments do not match its parameters".into());
        }
        for (&arg, &param) in args.iter().zip(params) {
            self.argument(arg, param)?;
        }
        self.code.call(function);
        Ok(())
    }

    fn emitted_function(&self, function: FunId) -> Result<u32, Unsupported> {
        let emitted = self
            .functions
            .get(function as usize)
            .copied()
            .ok_or_else(|| "a call with an invalid local function identity".to_string())?;
        emitted.ok_or_else(|| "a call to an inline-only function that was not spliced".to_string())
    }

    fn constant(&mut self, constant: &IrConst) -> Result<(), Unsupported> {
        match constant {
            IrConst::Boolean(value) => self.code.i32_const(i32::from(*value)),
            IrConst::Byte(value) => self.code.i32_const(i32::from(*value)),
            IrConst::Short(value) => self.code.i32_const(i32::from(*value)),
            IrConst::Int(value) => self.code.i32_const(*value),
            IrConst::Char(value) => self.code.i32_const(i32::from(*value)),
            IrConst::Long(value) => self.code.i64_const(*value),
            IrConst::Float(value) => self.code.f32_const(*value),
            IrConst::Double(value) => self.code.f64_const(*value),
            IrConst::String(value) => {
                let units = value.units().collect::<Vec<_>>();
                self.runtime
                    .string_constant(self.module, &mut self.code, &units);
                &mut self.code
            }
            IrConst::Null => self.code.ref_null(NULL),
            IrConst::UByte(value) => self.code.i32_const(i32::from(*value)),
            IrConst::UShort(value) => self.code.i32_const(i32::from(*value)),
            IrConst::UInt(value) => self.code.i32_const(*value as i32),
            IrConst::ULong(value) => self.code.i64_const(*value as i64),
        };
        Ok(())
    }

    fn find_loop(&self, label: Option<&str>) -> Result<&Loop, Unsupported> {
        self.loops
            .iter()
            .rev()
            .find(|candidate| label.is_none() || candidate.label.as_deref() == label)
            .ok_or_else(|| "a `break` or `continue` outside a loop".to_string())
    }

    fn when(&mut self, id: u32, branches: &[(Option<u32>, u32)]) -> Result<(), Unsupported> {
        let result = self.type_of(id)?;
        let carried = match result {
            Some(ty) => carrier(ty)?,
            None => None,
        };
        let block = carried.map_or(BlockType::Empty, BlockType::Value);
        let mut open = 0;
        let mut exhaustive = false;
        for (condition, body) in branches {
            match condition {
                Some(condition) => {
                    self.value(*condition, Ty::Boolean)?;
                    self.code.if_(block);
                    self.open();
                    open += 1;
                    self.branch(*body, result, carried)?;
                    self.code.else_();
                }
                None => {
                    self.branch(*body, result, carried)?;
                    exhaustive = true;
                    break;
                }
            }
        }
        if !exhaustive && (carried.is_some() || self.ir.whens.exhaustive.contains_key(&id)) {
            // A `when` the frontend proved exhaustive has no `else`: the last condition holds
            // whenever the earlier ones do not, unless the hierarchy it was checked against
            // gained a member after it was compiled. Kotlin's answer to that is
            // `NoWhenBranchMatchedException`, which a program may catch.
            self.no_when_branch_matched()?;
        }
        for _ in 0..open {
            self.close();
        }
        Ok(())
    }

    fn branch(
        &mut self,
        body: u32,
        result: Option<Ty>,
        carried: Option<ValType>,
    ) -> Result<(), Unsupported> {
        match (result, carried) {
            (Some(ty), Some(_)) => self.value(body, ty),
            _ => self.statement(body),
        }
    }

    fn while_(
        &mut self,
        cond: u32,
        body: u32,
        update: Option<u32>,
        post_test: bool,
        label: Option<String>,
    ) -> Result<(), Unsupported> {
        self.code.block(BlockType::Empty);
        let exit = self.open();
        self.code.loop_(BlockType::Empty);
        let top = self.open();
        if !post_test {
            self.value(cond, Ty::Boolean)?;
            let depth = self.relative(exit);
            self.code.op(EQZ32).br_if(depth);
        }
        self.code.block(BlockType::Empty);
        let next = self.open();
        self.loops.push(Loop {
            label: label.clone(),
            exit,
            next,
            in_condition: false,
        });
        self.statement(body)?;
        self.loops.pop();
        self.close();
        if let Some(update) = update {
            // The update is still the loop's own code: a counted loop over an inclusive bound
            // leaves from it before stepping past the last value.
            self.loops.push(Loop {
                label: label.clone(),
                exit,
                next: top,
                in_condition: false,
            });
            self.statement(update)?;
            self.loops.pop();
        }
        if post_test {
            // A post-test condition is still inside its loop: kotlinc resolves a `break` written
            // there to this `do`/`while`.
            self.loops.push(Loop {
                label,
                exit,
                next: top,
                in_condition: true,
            });
            self.value(cond, Ty::Boolean)?;
            self.loops.pop();
            let depth = self.relative(top);
            self.code.br_if(depth);
        } else {
            let depth = self.relative(top);
            self.code.br(depth);
        }
        self.close();
        self.close();
        Ok(())
    }
}

fn callee_kind(callee: &Callee) -> String {
    match callee {
        Callee::Local { .. } => "a local function with a receiver".to_string(),
        Callee::External { .. } => "a library function".to_string(),
        Callee::Intrinsic { operation, .. } => format!("the intrinsic {operation:?}"),
        Callee::CrossFile { .. } | Callee::Module { .. } => {
            "a function of another file".to_string()
        }
        Callee::ModuleWithDefaults {
            target,
            default_provider,
            name,
            params,
            ret,
            defaults,
            dispatch_receiver_ty,
            extension_receiver_parameter,
        } => format!(
            "the checked same-module call `{name}` (target {target:?}, default provider {default_provider:?}, dispatch receiver {dispatch_receiver_ty:?}, extension receiver parameter {extension_receiver_parameter:?}, parameters {params:?}, result {ret:?}, omitted ordinals {defaults:?})"
        ),
        _ => "a function through this calling convention".to_string(),
    }
}

fn checked_operation_name(operation: &krusty::ir::IrCheckedOperation) -> &'static str {
    use krusty::ir::IrCheckedOperation;
    match operation {
        IrCheckedOperation::Call { .. } => "Call",
        IrCheckedOperation::ConstructorDelegation { .. } => "ConstructorDelegation",
        IrCheckedOperation::PropertyRead { .. } => "PropertyRead",
        IrCheckedOperation::PropertyWrite { .. } => "PropertyWrite",
        IrCheckedOperation::ExternalPropertyRead { .. } => "ExternalPropertyRead",
        IrCheckedOperation::ExternalPropertyWrite { .. } => "ExternalPropertyWrite",
        IrCheckedOperation::LateinitFieldRead { .. } => "LateinitFieldRead",
        IrCheckedOperation::BackingFieldRead { .. } => "BackingFieldRead",
        IrCheckedOperation::BackingFieldWrite { .. } => "BackingFieldWrite",
        IrCheckedOperation::RangeConstruction { .. } => "RangeConstruction",
        IrCheckedOperation::AtomicField { .. } => "AtomicField",
        IrCheckedOperation::FieldDesignation { .. } => "FieldDesignation",
        IrCheckedOperation::AtomicFieldThrough { .. } => "AtomicFieldThrough",
        IrCheckedOperation::AtomicArrayElement { .. } => "AtomicArrayElement",
        IrCheckedOperation::RangeLoop { .. } => "RangeLoop",
        IrCheckedOperation::PropertyReference { .. } => "PropertyReference",
    }
}

/// Name an IR node for a decline: its variant, without its operands.
fn describe_node(node: &IrExpr) -> String {
    let rendered = format!("{node:?}");
    let variant = rendered
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("expression");
    format!("the expression `{variant}`")
}

#[cfg(test)]
mod tests;
