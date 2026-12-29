//! The JVM lowering of a class's atomics: each one becomes a volatile field updated through a
//! static `java.util.concurrent.atomic` field updater, as kotlinc's `AtomicfuJvmIrTransformer`
//! lowers it.
//!
//! For `private val n = atomic(0)` in class `C` that is
//!
//! ```text
//! private volatile synthetic int n$volatile;                       // at the property's place
//! private static final synthetic AtomicIntegerFieldUpdater n$volatile$FU
//!     = AtomicIntegerFieldUpdater.newUpdater(C.class, "n$volatile");
//! ```
//!
//! with the private accessors kotlinc gives the generated `n$volatile` property, and a private
//! static getter of `n$volatile$FU` that every operation calls: `n.incrementAndGet()` becomes
//! `getN$volatile$FU().incrementAndGet(this)`. A class's atomic arrays lower beside them, in
//! [`super::atomic_arrays`].

use super::source_facts::{
    AtomicValue, AtomicfuFileFacts, ExtensionHandler, JvmAtomic, JvmHandler, UpdaterOperation,
};
use crate::ir::{
    Callee, ClassId, ExprId, IrConst, IrExpr, IrFile, IrFunction, IrGeneratedDeclarationDebug,
    IrGeneratedFunctionMetadataScope, IrGeneratedFunctionPublication, IrGeneratedMemberPublication,
    IrParameterIdentity,
};
use crate::plugins::runtime_declarations::BoundRuntimeFunction;
use crate::types::{type_name, Ty, Visibility};

/// What [`lower_declaration`] made of one atomic, or [`super::atomic_arrays`] of one atomic array,
/// for its operations.
pub(super) struct LoweredUpdater {
    pub(super) class: ClassId,
    /// The static getter of the updater, or the getter of the array.
    pub(super) getter: u32,
    /// Whether a class nested in the atomic's class needs an accessor to call that getter.
    pub(super) private_getter: bool,
    pub(super) value: AtomicValue,
    pub(super) handler: ExtensionHandler,
}

impl LoweredUpdater {
    /// Make `read`, an operation's read of the atomic or of the array's element, read the handler
    /// instead, and answer what the handler selects the atomic by: the instance a field updater
    /// updates, or the index of the array's element.
    pub(super) fn read_handler(
        &self,
        ir: &mut IrFile,
        read: ExprId,
        instance: ExprId,
        index: Option<ExprId>,
    ) -> ExprId {
        let owner = ir.classes[self.class as usize].fq_name;
        ir.exprs[read as usize] = match self.handler {
            ExtensionHandler::Array => IrExpr::MethodCall {
                class: self.class,
                index: ir.classes[self.class as usize]
                    .methods
                    .iter()
                    .position(|&method| method == self.getter)
                    .expect("an atomic array's getter is a method of its class")
                    as u32,
                receiver: instance,
                args: vec![],
                type_arguments: Box::default(),
            },
            ExtensionHandler::FieldUpdater | ExtensionHandler::Boxed => IrExpr::Call {
                callee: Box::new(Callee::ClassStatic {
                    owner,
                    function: self.getter,
                }),
                dispatch_receiver: None,
                args: vec![],
            },
        };
        match self.handler {
            ExtensionHandler::Array => index.expect("an array element's operation has its index"),
            ExtensionHandler::FieldUpdater | ExtensionHandler::Boxed => instance,
        }
    }
}

pub(super) fn transform(ir: &mut IrFile) {
    let Some(AtomicfuFileFacts {
        updaters,
        operations,
        extensions,
        extension_calls,
        update_calls,
    }) = ir.plugin_facts.take::<AtomicfuFileFacts>()
    else {
        return;
    };
    let lowered = updaters
        .iter()
        .map(|atomic| match &atomic.handler {
            JvmHandler::FieldUpdater { new_updater } => lower_declaration(ir, atomic, new_updater),
            JvmHandler::Array => super::atomic_arrays::lower_declaration(ir, atomic),
        })
        .collect::<Vec<_>>();
    // A class nested in an atomic's class reaches its updater through a public static accessor
    // the atomic's class declares, one per updater, as kotlinc's accessor lowering makes it.
    let mut accessors = crate::fx_hash::HashMap::default();
    for operation in &operations {
        let updater = &lowered[operation.updater];
        if updater.private_getter
            && operation.caller != updater.class
            && !accessors.contains_key(&operation.updater)
        {
            accessors.insert(operation.updater, updater_accessor(ir, updater));
        }
    }
    for operation in &operations {
        let accessor = accessors
            .get(&operation.updater)
            .copied()
            .filter(|_| operation.caller != lowered[operation.updater].class);
        lower_operation(ir, &lowered[operation.updater], operation, accessor);
    }
    super::updater_extensions::lower(ir, &extensions, &extension_calls, &lowered);
    super::update_functions::lower(ir, &update_calls, &lowered);
}

/// Replace one atomic property by its volatile field, the field's updater, and their accessors.
fn lower_declaration(
    ir: &mut IrFile,
    updater: &JvmAtomic,
    new_updater: &BoundRuntimeFunction,
) -> LoweredUpdater {
    let class = updater.class;
    let owner = ir.classes[class as usize].fq_name;
    let atomic = ir.classes[class as usize].properties[updater.property].clone();
    let field = atomic
        .backing_field
        .expect("a recorded atomic property has a backing field");
    let value = updater.value.storage();
    let volatile_name = format!("{}$volatile", atomic.name);

    // The atomic property stays the class's declaration, which its metadata describes; the
    // storage it had becomes the generated `n$volatile` property's volatile field.
    ir.classes[class as usize].properties[updater.property].backing_field = None;
    let storage = &mut ir.classes[class as usize].fields[field as usize];
    storage.name.clone_from(&volatile_name);
    storage.ty = value;
    storage.flags = storage
        .flags
        .with_is_final(false)
        .with_compiler_generated(true);
    let (store, initial) = updater.initializer;
    let stored_initial = updater.value.stored(ir, initial);
    let receiver = match &mut ir.exprs[store as usize] {
        IrExpr::SetField {
            receiver,
            value: stored,
            ..
        } => {
            *stored = stored_initial;
            Some(*receiver)
        }
        _ => None,
    };
    // kotlinc's transform stores the value in a new statement with no source position, so the
    // initializer's line is the value's own, entered where the value is computed rather than at
    // the store's receiver.
    let store_line = ir.take_statement_line(store);
    ir.clear_position(store);
    if let Some(receiver) = receiver {
        ir.clear_position(receiver);
    }
    if let (Some(line), None) = (store_line, ir.statement_line(initial)) {
        ir.set_statement_line(initial, line);
    }

    let getter_name = accessor_name("get", &volatile_name);
    let setter_name = accessor_name("set", &volatile_name);
    let getter = {
        let this = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(IrExpr::GetField {
            receiver: this,
            class,
            index: field,
        });
        let body = returned(ir, Some(read));
        member(ir, owner, getter_name, vec![], value, body)
    };
    let setter = {
        let this = ir.add_expr(IrExpr::GetValue(0));
        let assigned = ir.add_expr(IrExpr::GetValue(1));
        let write = ir.add_expr(IrExpr::SetField {
            receiver: this,
            class,
            index: field,
            value: assigned,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![write],
            value: None,
        });
        member(ir, owner, setter_name, vec![value], Ty::Unit, body)
    };
    for function in [getter, setter] {
        ir.facts_mut(function).source_order = Some(atomic.source_order);
        ir.set_method_visibility(function, atomic.visibility);
        ir.classes[class as usize].methods.push(function);
    }
    publish(ir, owner, getter, vec![]);
    publish(
        ir,
        owner,
        setter,
        vec![IrParameterIdentity::producer_value("value")],
    );
    let mut volatile = atomic.clone();
    volatile.name = volatile_name.clone();
    volatile.ty = value;
    volatile.annotations = Box::new([type_name("kotlin/jvm/Volatile")]);
    volatile.initializer = None;
    volatile.is_var = true;
    volatile.backing_field = Some(field);
    volatile.getter = Some(getter);
    volatile.setter = Some(setter);
    volatile.setter_visibility = atomic.visibility;
    volatile.modifiers.declared_getter = true;
    volatile.modifiers.declared_setter = true;
    ir.classes[class as usize].properties.push(volatile);

    // `private static final n$volatile$FU = Updater.newUpdater(C.class, "n$volatile")`.
    let updater_ty = Ty::obj_name(updater.value.updater());
    let class_literal = ir.add_expr(IrExpr::ClassConst {
        internal: Some(owner),
    });
    let field_name = ir.add_expr(IrExpr::Const(IrConst::String(
        volatile_name.as_str().into(),
    )));
    // A reference updater also names the field's class, `Object` for the `Any?` it stores.
    let field_class = updater.value.is_reference().then(|| {
        ir.add_expr(IrExpr::ClassConst {
            internal: Some(type_name("kotlin/Any")),
        })
    });
    let arguments = std::iter::once(class_literal)
        .chain(field_class)
        .chain([field_name])
        .collect();
    let created = call(ir, new_updater, None, arguments);
    let static_index = u32::try_from(ir.statics.len()).expect("too many statics");
    ir.statics.push(crate::ir::IrStatic {
        name: format!("{volatile_name}$FU"),
        ty: updater_ty,
        init: Some(created),
        is_var: false,
        is_const: false,
        is_lateinit: false,
        owner: Some(owner),
        visibility: Visibility::Private,
        erased_declared_ty: None,
        accessors: crate::ir::IrStaticAccessors::ABSENT,
        line: 0,
        accessor_lines: crate::ir::IrAccessorLines::default(),
        source_order: u32::MAX,
        property_delegate: false,
        deferred: false,
        phase: crate::ir::IrStaticPhases::default(),
    });
    ir.mark_compiler_generated_static(static_index);
    let read = ir.add_expr(IrExpr::GetStatic(static_index));
    let body = returned(ir, Some(read));
    let getter = ir.add_fun(IrFunction {
        name: accessor_name("get", &format!("{volatile_name}$FU")),
        params: vec![],
        ret: updater_ty,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.synthetic_methods.insert(getter);
    // The updater's getter is as visible as the atomic property the updater replaces.
    ir.set_method_visibility(getter, atomic.visibility);
    ir.classes[class as usize].methods.push(getter);
    publish(ir, owner, getter, vec![]);
    LoweredUpdater {
        class,
        getter,
        private_getter: atomic.visibility == Visibility::Private,
        value: updater.value,
        handler: ExtensionHandler::FieldUpdater,
    }
}

/// `public static final synthetic access$getN$volatile$FU()`, which returns the updater a nested
/// class's operation reads through the private getter.
fn updater_accessor(ir: &mut IrFile, updater: &LoweredUpdater) -> u32 {
    let owner = ir.classes[updater.class as usize].fq_name;
    let ret = ir.functions[updater.getter as usize].ret;
    let name = format!("access${}", ir.functions[updater.getter as usize].name);
    let read = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::ClassStatic {
            owner,
            function: updater.getter,
        }),
        dispatch_receiver: None,
        args: vec![],
    });
    let body = returned(ir, Some(read));
    let accessor = ir.add_fun(IrFunction {
        name,
        params: vec![],
        ret,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.synthetic_methods.insert(accessor);
    ir.set_method_visibility(accessor, Visibility::Public);
    ir.classes[updater.class as usize].methods.push(accessor);
    // kotlinc maps a generated accessor to where its class's declaration begins.
    let class = &ir.classes[updater.class as usize];
    let line = if class.decl_start_line != 0 {
        class.decl_start_line
    } else {
        class.decl_line
    };
    publish_with(
        ir,
        owner,
        accessor,
        vec![],
        IrGeneratedDeclarationDebug::declaration_line(line),
    );
    accessor
}

/// `n.op(args)` → `getN$volatile$FU().op(instance, args)`: the read of the atomic becomes the read
/// of its updater, and the instance moves to the arguments. `a[i].op(args)` →
/// `getA().op(i, args)`: the read of the element becomes the read of the array, and the index moves
/// to the arguments. A class nested in the atomic's class reads the updater through `accessor`.
fn lower_operation(
    ir: &mut IrFile,
    updater: &LoweredUpdater,
    operation: &UpdaterOperation,
    accessor: Option<u32>,
) {
    let selector = match accessor {
        Some(getter) => LoweredUpdater { getter, ..*updater }.read_handler(
            ir,
            operation.read,
            operation.instance,
            operation.index,
        ),
        None => updater.read_handler(ir, operation.read, operation.instance, operation.index),
    };
    let args = std::iter::once(selector)
        .chain(
            operation
                .arguments
                .iter()
                .map(|&argument| updater.value.stored(ir, argument)),
        )
        .collect();
    // The backend realizes a plugin's runtime calls among the expressions the plugin adds, so the
    // operation becomes a block whose value is a new call.
    let updated = call(ir, &operation.function, Some(operation.read), args);
    let mut updated = operation_result(ir, updated, &operation.function, updater.value);
    let line = ir.statement_line(operation.expression);
    // kotlinc reads a Boolean atomic's `value` as `(get() == 1) as Boolean`, crossing a box-unbox
    // boundary that prevents 2.5's constant-condition pass from threading `goto` to `ifeq` before
    // `RedundantBoxing` removes the pair. Any other operation's Boolean is the comparison itself,
    // which a condition jumps on.
    let boolean_storage_result =
        updater.value == AtomicValue::Boolean && operation.function.ret == updater.value.storage();
    if boolean_storage_result && !operation.value_read {
        ir.exprs[operation.expression as usize] = ir.exprs[updated as usize].clone();
        if let Some(line) = line {
            ir.set_statement_line(operation.expression, line);
        }
        return;
    }
    if boolean_storage_result && operation.value_read {
        let boxed = ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            updated,
            Ty::nullable(Ty::Boolean),
        ));
        updated = ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            boxed,
            Ty::Boolean,
        ));
    }
    if let Some(line) = line {
        ir.set_statement_line(updated, line);
    }
    ir.exprs[operation.expression as usize] = IrExpr::Block {
        stmts: vec![],
        value: Some(updated),
    };
}

/// The result of `updated`, a call of an updater function for an atomic of `value`. A reference
/// updater's generic function returns the `Any?` it stores, which each use reads at its own type,
/// as kotlinc reads it. A primitive type argument's value is unboxed where it is read, whatever
/// its use. A Boolean atomic's stored `Int` is read as the Boolean it stands for.
pub(super) fn operation_result(
    ir: &mut IrFile,
    mut updated: ExprId,
    function: &BoundRuntimeFunction,
    value: AtomicValue,
) -> ExprId {
    if value.is_reference() && function.ret != Ty::Boolean {
        ir.call_declared_ret.insert(updated, function.ret);
        let value = value.ty();
        if value.is_jvm_scalar() {
            updated = ir.add_expr(IrExpr::type_op(
                crate::ir::IrTypeOp::ImplicitCoercion,
                updated,
                value,
            ));
            ir.declaration_result_coercions.insert(updated);
        }
    }
    if function.ret == value.storage() {
        updated = value.boolean_read(ir, updated);
    }
    updated
}

/// The JVM accessor name of a generated property: `get` + its capitalized name.
pub(super) fn accessor_name(prefix: &str, property: &str) -> String {
    let mut characters = property.chars();
    let first = characters.next().map(|first| first.to_ascii_uppercase());
    format!(
        "{prefix}{}{}",
        first.into_iter().collect::<String>(),
        characters.as_str()
    )
}

pub(super) fn returned(ir: &mut IrFile, value: Option<ExprId>) -> ExprId {
    let ret = ir.add_expr(IrExpr::Return(value));
    ir.add_expr(IrExpr::Block {
        stmts: vec![ret],
        value: None,
    })
}

pub(super) fn member(
    ir: &mut IrFile,
    owner: crate::types::TypeName,
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    body: ExprId,
) -> u32 {
    let function = ir.add_fun(IrFunction {
        name,
        params,
        ret,
        body: Some(body),
        is_static: false,
        dispatch_receiver: Some(owner),
        param_checks: Vec::new(),
    });
    ir.synthetic_methods.insert(function);
    function
}

/// Publish a generated function as kotlinc does: no Kotlin record, and locals without lines.
pub(super) fn publish(
    ir: &mut IrFile,
    owner: crate::types::TypeName,
    function: u32,
    parameter_identities: Vec<IrParameterIdentity>,
) {
    publish_with(
        ir,
        owner,
        function,
        parameter_identities,
        IrGeneratedDeclarationDebug::LocalsOnly,
    );
}

fn publish_with(
    ir: &mut IrFile,
    owner: crate::types::TypeName,
    function: u32,
    parameter_identities: Vec<IrParameterIdentity>,
    debug: IrGeneratedDeclarationDebug,
) {
    let member = IrGeneratedFunctionPublication {
        function,
        parameter_identities,
        metadata: None,
        debug,
    };
    if ir.generated_member_publication(owner).is_some() {
        ir.publish_generated_debug_function(owner, member);
    } else {
        ir.publish_generated_members(
            owner,
            IrGeneratedMemberPublication {
                metadata_scope: IrGeneratedFunctionMetadataScope::Additive,
                functions: vec![member],
            },
        );
    }
}

fn external(function: &BoundRuntimeFunction) -> Callee {
    Callee::External {
        delegated_forwarder: None,
        target: function.target,
        default_provider: None,
        params: function.params.clone(),
        ret: function.ret,
        substitutions: Vec::new(),
        defaults: Vec::new(),
        extension_receiver_parameter: None,
        operator: None,
    }
}

pub(super) fn call(
    ir: &mut IrFile,
    function: &BoundRuntimeFunction,
    receiver: Option<ExprId>,
    args: Vec<ExprId>,
) -> ExprId {
    ir.add_expr(IrExpr::Call {
        callee: Box::new(external(function)),
        dispatch_receiver: receiver,
        args,
    })
}
