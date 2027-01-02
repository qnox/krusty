//! The getter of an `object` declaration or companion object: it builds the instance on the first
//! read and answers the published one afterwards.
//!
//! The instance is published before its constructor runs, so a read during the construction sees
//! it. When the construction throws, that half-built instance must not stay published.

use super::class_statics::FailedInitialization;
use super::*;
use crate::codegen::classes::Singleton;
use krusty::kotlin_version::{KotlincPlatform, Quirk};

/// Define the getter of `class`, whose instance `constructor` initializes.
pub(super) fn define(
    context: &FileContext<'_>,
    module: &mut Module,
    runtime: &mut Runtime,
    class: ClassId,
    singleton: Singleton,
    constructor: u32,
) -> Result<(), Unsupported> {
    let ir = context.ir;
    let declaration = &ir.classes[class as usize];
    let has = |quirk| ir.reference.has_on(quirk, KotlincPlatform::WasmJs);
    let started =
        (!has(Quirk::WasmReentersSingletonConstruction)).then(|| module.global(ValType::I32));
    let mut body = Body::new(context, module, runtime, &[], HashMap::default(), Ty::Unit);
    // A companion's getter is its owner's initialization: the owner's superclasses initialize
    // first, then the companion's own superclasses, then the companion. The owner itself is in
    // progress here, so the companion's chain does not re-enter it.
    let owner = declaration
        .is_companion
        .then(|| {
            ir.classes
                .iter()
                .position(|owner| owner.companion_class == Some(declaration.fq_name_id()))
        })
        .flatten()
        .map(|owner| owner as ClassId);
    let remembers = krusty::backend::class_statics::remembers_initialization_failure(ir);
    let owner_flag = owner.and_then(|owner| body.class_initialization_failure_flag(owner));
    // Kotlin 2.5 makes a companion object's failure its class's; an `object` declaration's stays
    // unnoticed there too.
    let unpublishes =
        !has(Quirk::WasmPublishesObjectWhoseInitializerFailed) || (owner.is_some() && remembers);
    let failure = FailedInitialization {
        remembered_in: owner_flag
            .or_else(|| (unpublishes && remembers).then(|| body.module.global(ValType::I32))),
        unpublished: (unpublishes || owner_flag.is_some()).then_some(singleton.global),
        // A remembered failure answers every later read; a forgotten one builds the object again.
        restarted: started.filter(|_| unpublishes && !remembers),
    };
    if let Some(flag) = failure.remembered_in {
        body.check_failed_class_initialization_in(flag, owner.unwrap_or(class))?;
    }
    if let Some(owner) = owner {
        body.return_current_companion_during_statics(owner, singleton.global);
    }
    // A direct use of an enum's companion first runs the enum's guarded initializer. That
    // initializer reaches this getter again after constructing the constants.
    let activation_owner = match owner {
        Some(owner) if body.run_enum_initializer(owner)? => None,
        owner => owner,
    };
    // A recursive getter returns the same slot. Mark activation before it can call a superclass
    // or superinterface, while that slot is still unpublished.
    if let Some(started) = started {
        body.code
            .global_get(started)
            .op(EQZ32)
            .if_(BlockType::Empty);
        body.code.i32_const(1).global_set(started);
    } else {
        body.code
            .global_get(singleton.global)
            .ref_is_null()
            .if_(BlockType::Empty);
    }
    body.guard_initialization(failure, |body| {
        for activated in activation_owner.into_iter().chain([class]) {
            body.activate_class_fully(activated, activation_owner)?;
        }
        body.allocate(class)?;
        body.code
            .global_set(singleton.global)
            .global_get(singleton.global)
            .call(constructor);
        if let Some(owner) = activation_owner {
            body.initialize_statics_after_companion_of(owner)?;
        }
        Ok(())
    })?;
    body.code.end().global_get(singleton.global);
    let (code, locals) = body.finish();
    let ty = module.func_type(Vec::new(), vec![REFERENCE]);
    module.define(singleton.getter, Function { ty, locals, code });
    Ok(())
}
