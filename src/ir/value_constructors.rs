//! Which value-class constructors do nothing but keep the value they are given.
//!
//! A value class instance is its single underlying value, and a constructor that runs no `init`
//! block and no property initializer has nothing to execute: constructing the class is the argument
//! itself. A backend that carries the class as its value (every target but the JVM's boxes) needs no
//! object, no field store and no read back. This is the rule; the target decides what it spares.

use super::*;

impl IrFile {
    /// Whether constructing `class` through its primary constructor only stores the one parameter
    /// into the one field: a value class with a single stored parameter, whose constructor body is
    /// that store and nothing else.
    pub fn value_constructor_only_stores(&self, class: ClassId) -> bool {
        let class = &self.classes[class as usize];
        if !class.is_value
            || class.fields.len() != 1
            || class.ctor_args.len() != 1
            || !class.ctor_args[0].is_field
            || !class.pre_super_param_fields.is_empty()
            || !class.super_args.is_empty()
            || !class.super_arg_prelude.is_empty()
            // Entering the constructor initializes the class's companion, which has effects of its own.
            || class.companion_class.is_some()
        {
            return false;
        }
        let Some(body) = class.init_body else {
            return !class.explicit_param_stores;
        };
        let IrExpr::Block { stmts, value } = self.expr(body) else {
            return false;
        };
        if value.is_some_and(|value| !matches!(self.expr(value), IrExpr::NoResult)) {
            return false;
        }
        let [store] = stmts[..] else {
            return false;
        };
        let IrExpr::SetField {
            receiver,
            index: 0,
            value,
            ..
        } = self.expr(store)
        else {
            return false;
        };
        matches!(self.expr(*receiver), IrExpr::GetValue(0))
            && matches!(self.expr(*value), IrExpr::GetValue(1))
    }
}

impl IrFile {
    /// Whether `class`'s constructor can run on the class's value rather than on an object holding
    /// it. A value class with one stored parameter, a primary constructor and nothing else that
    /// constructs it has no identity to build: its `init` blocks and property initializers read the
    /// stored value through `this`, which is that value, and the construction is the value they
    /// leave unchanged. A class with a secondary constructor delegates to the primary one with an
    /// object, so it keeps the object.
    pub fn value_constructor_runs_on_its_value(&self, class: ClassId) -> bool {
        let class = &self.classes[class as usize];
        class.is_value
            && class.has_primary_ctor
            && class.secondary_ctors.is_empty()
            && class.fields.len() == 1
            && class.ctor_args.len() == 1
            && class.ctor_args[0].is_field
            && class.pre_super_param_fields.is_empty()
            && class.super_args.is_empty()
            && class.super_arg_prelude.is_empty()
    }
}
