//! Relative classfile order of constructor and static accessors.
//!
//! A companion's synthetic marker constructor splits its ordinary property/static accessors from
//! companion-instance accessors and initializer-only private call bridges. Other classes emit all static
//! accessors together, while a hidden value-class primary can place its marker constructor after
//! them. kotlinc's accessor
//! lowering adds a serializable class's `access$get$childSerializers$cp` (a sealed class's
//! `access$get$cachedSerializer$delegate$cp`) after that primary marker and before a secondary
//! constructor's.

use super::{
    class_ctor_jvm_tys, constructor_accessors, constructor_defaults, emit_method,
    marker_accessor_emitted_last, static_accessors, ClassWriter, EmitEnv, MethodSlot, StaticOwner,
};
use krusty::ir::{FunId, IrClass, IrFile};
use krusty::types::Visibility;

use super::storage_kind::companion_of_interface;

/// A serializable cache's public `…$cp` accessor when it follows a primary's marker accessor
/// instead of the cache's factories: a hidden value-class primary's, or a sealed class's private
/// primary's.
pub(super) fn deferred_cache_accessor(ir: &IrFile, class: &IrClass) -> Option<FunId> {
    let sealed_primary_marker = class.is_sealed && class.has_primary_ctor;
    if class.is_companion || !(hidden_primary_marker(ir, class) || sealed_primary_marker) {
        return None;
    }
    class.methods.iter().copied().find(|&function| {
        ir.serialization_cache_methods.contains(&function)
            && ir.method_visibility(function) != Visibility::Private
    })
}

pub(super) fn has_ctor_marker_accessor(ir: &IrFile, class: &IrClass) -> bool {
    // An INTERFACE's companion self-constructs in its own `<clinit>` (no cross-class construction),
    // so kotlinc emits no marker ctor for it.
    class.has_primary_ctor
        && (class.is_sealed
            || (class.is_companion && !companion_of_interface(ir, class))
            || ir.has_value_param_ctor(&class.fq_name()))
}

fn hidden_primary_marker(ir: &IrFile, class: &IrClass) -> bool {
    class.has_primary_ctor
        && marker_accessor_emitted_last(ir, class)
        && has_ctor_marker_accessor(ir, class)
}

pub(super) fn emit(
    ir: &IrFile,
    class: &IrClass,
    fq_name: &str,
    facade: &str,
    env: &EmitEnv<'_>,
    writer: &mut ClassWriter,
) {
    constructor_accessors::emit_sealed_accessors(ir, class, fq_name, writer);
    if class.is_sealed {
        super::jvm_overloads::emit_marker_accessors(ir, class, fq_name, writer, env);
    }
    super::access_bridges::emit_function_reference_bridges(ir, class, facade, writer, env);
    let marker_accessor = hidden_primary_marker(ir, class);
    let companion_marker = class.is_companion && marker_accessor;
    if companion_marker {
        static_accessors::emit_before_companion_marker(
            ir,
            env.run,
            &env.run.static_accessor_plan.borrow(),
            StaticOwner::Class(class.fq_name),
            facade,
            static_accessors::class_declaration_line(class),
            writer,
        );
    } else {
        static_accessors::emit(
            ir,
            env.run,
            &env.run.static_accessor_plan.borrow(),
            StaticOwner::Class(class.fq_name),
            facade,
            static_accessors::class_declaration_line(class),
            writer,
        );
    }
    // A companion's marker constructor follows property/static accessors and precedes
    // companion-instance accessors and initializer-only private call bridges. A class hiding a value-class
    // primary places the marker after all of its static accessors.
    if marker_accessor {
        let physical_parameters = class_ctor_jvm_tys(ir, class);
        let parameter_identities = crate::method_parameters::primary_constructor_identities(
            ir,
            class,
            &physical_parameters,
        );
        let parameters = super::primary_ctor_source_parameters(ir, class)
            .iter()
            .map(|parameter| parameter.annotations.cloned().unwrap_or_default())
            .collect::<Vec<_>>();
        let attributes = constructor_accessors::primary_annotations_ride_accessor(ir, class)
            .then_some(constructor_defaults::MarkerAccessorAttributes {
                annotations: &class.primary_ctor_annotations,
                parameters: &parameters,
            });
        constructor_defaults::emit_ctor_marker_accessor(
            fq_name,
            &physical_parameters,
            &parameter_identities,
            attributes,
            writer,
        );
    }
    if let Some(accessor) = deferred_cache_accessor(ir, class)
        .filter(|&accessor| ir.functions[accessor as usize].body.is_some())
    {
        let owner = StaticOwner::Class(class.fq_name);
        emit_method(
            ir,
            accessor,
            MethodSlot {
                static_owner: owner,
                instance: false,
            },
            fq_name,
            facade,
            writer,
            env,
        );
    }
    // kotlinc adds a value-class constructor's marker accessor after every declared member: the
    // primary's, then each secondary's in declaration order.
    if !class.is_sealed && !class.is_enum {
        for (ordinal, constructor) in class.secondary_ctors.iter().enumerate() {
            if constructor.vc_params {
                constructor_accessors::emit_secondary_marker_accessor(
                    ir, class, ordinal, fq_name, writer,
                );
            }
        }
        super::jvm_overloads::emit_marker_accessors(ir, class, fq_name, writer, env);
    }
    if companion_marker {
        static_accessors::emit_after_companion_marker(
            ir,
            env.run,
            &env.run.static_accessor_plan.borrow(),
            StaticOwner::Class(class.fq_name),
            facade,
            static_accessors::class_declaration_line(class),
            writer,
        );
    }
    if class.is_companion {
        super::jvm_static_members::emit_private_bridge_accessors(
            ir,
            class,
            fq_name,
            static_accessors::class_declaration_line(class),
            writer,
        );
    }
}

/// The child-serializer cache's methods, except the accessor a primary's marker constructor defers.
pub(super) fn emit_serialization_cache_methods(
    ir: &IrFile,
    class: &IrClass,
    fq_name: &str,
    facade: &str,
    env: &EmitEnv,
    cw: &mut ClassWriter,
) {
    let deferred = deferred_cache_accessor(ir, class);
    for &fid in class
        .methods
        .iter()
        .filter(|fid| ir.serialization_cache_methods.contains(fid) && Some(**fid) != deferred)
    {
        let f = &ir.functions[fid as usize];
        if f.body.is_some() {
            emit_method(
                ir,
                fid,
                MethodSlot {
                    static_owner: StaticOwner::Class(class.fq_name),
                    instance: !f.is_static,
                },
                fq_name,
                facade,
                cw,
                env,
            );
        }
    }
}
