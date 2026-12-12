//! Function values: what a lambda or a callable reference is, and how one is called.
//!
//! A function value is an object. Common lowering has already moved its body into a function of
//! the file whose LEADING parameters are the captured values and whose trailing ones are the
//! lambda's own, so the object only holds the captures. Its dispatch table extends
//! `$FunctionTable` with one typed function-reference field, the entry a call enters.
//!
//! **That function takes and returns references**, as `FunctionN.invoke` does on the JVM: a call
//! site knows the value's arity and its Kotlin type, not which lambda it holds, so every function
//! value of one arity is called one way. The entry unboxes each argument to the type the body
//! declares and boxes the result (`super::boxes`); the body itself keeps its own types.

use krusty::fx_hash::HashMap;

use super::encode::{Code, CompositeType, Function, Module, SubType, ValType};
use super::interface_dispatch::MemberRef;
use super::objects::{immutable, REFERENCE};
use super::runtime::Runtime;

/// The table type of every function value of one arity, and the type of its entry.
#[derive(Clone, Copy)]
pub(super) struct FunctionShape {
    pub(super) table: u32,
    pub(super) invoke: u32,
    pub(super) protocol: MemberRef,
}

/// The function shapes this module has declared, by arity.
#[derive(Default)]
pub(super) struct FunctionShapes {
    by_arity: HashMap<usize, FunctionShape>,
    unit_callback_exported: bool,
}

pub(super) const INVOKE_UNIT_CALLBACK: &str = "krusty_invoke_unit_callback";

impl Runtime {
    /// The shape of a function value taking `arity` arguments, declared on first use.
    pub(super) fn function_shape(&mut self, module: &mut Module, arity: usize) -> FunctionShape {
        if let Some(shape) = self.functions.by_arity.get(&arity) {
            return *shape;
        }
        let protocol = self.objects.interfaces.function_invoke(module, arity);
        let objects = &self.objects;
        // The receiver, which is the function value itself, then the arguments.
        let invoke = module.func_type(vec![REFERENCE; arity + 1], vec![REFERENCE]);
        let fields = objects
            .any_slot_types
            .iter()
            .map(|ty| immutable(ValType::reference(*ty)))
            .chain([
                immutable(ValType::nullable(objects.itable)),
                immutable(ValType::nullable(objects.type_infos.ty)),
                immutable(ValType::reference(invoke)),
            ])
            .collect();
        let table = module.subtype(SubType {
            composite: CompositeType::Struct(fields),
            supertype: Some(objects.function_table),
            open: false,
        });
        let shape = FunctionShape {
            table,
            invoke,
            protocol,
        };
        self.functions.by_arity.insert(arity, shape);
        shape
    }

    /// Call a Kotlin `() -> Unit` retained by JavaScript through the ordinary function protocol.
    pub(super) fn export_unit_callback(&mut self, module: &mut Module) {
        if self.functions.unit_callback_exported {
            return;
        }
        let protocol = self.function_shape(module, 0).protocol;
        let invoke = self.objects.interfaces.stub(module, protocol);
        let ty = module.func_type(vec![REFERENCE], Vec::new());
        let callback = module.declare();
        let mut code = Code::default();
        code.local_get(0).call(invoke).drop_();
        module.define(
            callback,
            Function {
                ty,
                locals: Vec::new(),
                code,
            },
        );
        module.export_function(INVOKE_UNIT_CALLBACK, callback);
        self.functions.unit_callback_exported = true;
    }
}
