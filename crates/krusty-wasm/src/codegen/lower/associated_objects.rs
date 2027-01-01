//! `kotlin.reflect.findAssociatedObject`: the object a class associates with itself under an
//! `@AssociatedObjectKey` annotation.
//!
//! The Wasm stdlib answers the lookup from a type id its own `KClass` implementation carries and
//! a getter function a module descriptor registers. This target's class tokens wrap the type
//! information records of `crate::class_tokens` instead, so it answers the stdlib's internal
//! `findAssociatedObject(klass, key)` itself, from the associations the classes of the module
//! declare: a class annotated with an annotation whose own class is `@AssociatedObjectKey`, with
//! a class literal naming an `object` as its argument. The stdlib body is not emitted.

use krusty::backend::DependencyCallableSignature;
use krusty::types::{wk, Ty};

use super::*;
use crate::class_tokens::AssociatedObject;
use crate::encode::Module;
use crate::runtime::Runtime;

/// Whether `signature` is the stdlib's internal `findAssociatedObject(klass, key)`.
pub(in crate::codegen) fn recognize(signature: DependencyCallableSignature<'_>) -> bool {
    signature.is_wasm_associated_object_lookup()
}

/// Register what every class the file of `context` declares associates with itself.
pub(super) fn register(
    context: &FileContext<'_>,
    module: &mut Module,
    runtime: &mut Runtime,
) -> Result<(), Unsupported> {
    Body::new(
        context,
        module,
        runtime,
        &[],
        krusty::fx_hash::HashMap::default(),
        Ty::Unit,
    )
    .register_associated_objects()
}

impl Body<'_> {
    /// `node` when it is a call of the stdlib's lookup, lowered as this target's own.
    pub(super) fn associated_object_expression(
        &mut self,
        node: &IrExpr,
    ) -> Option<Result<(), Unsupported>> {
        let IrExpr::Call {
            callee,
            dispatch_receiver: None,
            args,
        } = node
        else {
            return None;
        };
        let Callee::External {
            target,
            ret,
            defaults,
            ..
        } = &**callee
        else {
            return None;
        };
        (defaults.is_empty()
            && self
                .callables
                .callable(*target)
                .and_then(|fact| fact.declared_signature())
                .is_some_and(recognize))
        .then(|| self.associated_object_lookup(args, *ret))
    }

    /// `findAssociatedObject(klass, key)`: the object the module associates with the first class
    /// under the second, or null.
    fn associated_object_lookup(&mut self, args: &[u32], ret: Ty) -> Result<(), Unsupported> {
        let [klass, key] = args else {
            return Err("an associated-object lookup with malformed operands".into());
        };
        let any = Ty::nullable(Ty::obj_name(wk::any()));
        self.value(*klass, any)?;
        self.value(*key, any)?;
        let lookup = self.runtime.class_tokens.associated_lookup(self.module);
        self.code.call(lookup);
        self.coerce_emitted_value(any, ret)
    }

    /// Register what every class this file declares associates with itself. The object is read
    /// the way any other use of it is, so a library object answers through its instance entry.
    fn register_associated_objects(&mut self) -> Result<(), Unsupported> {
        for class in 0..self.ir.classes.len() as ClassId {
            if self.ir.classes[class as usize].ownership == krusty::ir::ClassOwnership::EarlierUnit
            {
                continue;
            }
            let declared = krusty::backend::associated_objects::associated_objects_of(
                self.ir,
                self.classifiers,
                class,
            );
            for (key, object) in declared {
                let object = object.obj_internal().ok_or_else(|| {
                    format!("an associated object that is not a class (`{object:?}`)")
                })?;
                let owner = self.type_info(self.ir.classes[class as usize].fq_name)?;
                let key = self.type_info(key)?;
                let getter = self.singleton_getter(object)?;
                self.runtime
                    .class_tokens
                    .register_associated_object(AssociatedObject { owner, key, getter });
            }
        }
        Ok(())
    }
}
