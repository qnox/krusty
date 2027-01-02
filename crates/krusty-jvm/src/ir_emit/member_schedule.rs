//! Source-owned class-member scheduling for JVM emission.

use super::secondary_constructor::defer_serialization_constructor;
use super::EmitEnv;
use krusty::ir::{IrClass, IrFile, IrProperty, IrSecondaryCtor};

/// One entry of a file facade's method table.
#[derive(Clone, Copy)]
pub(super) enum FacadeMember {
    Function(u32),
    /// A compiler-default accessor of the facade-owned static at this index.
    DefaultAccessor(u32, super::static_fields::StaticAccessor),
}

/// Order a file facade's methods as kotlinc's `FileClassLowering` collects them: the file's
/// declarations in source order, with each top-level property's accessors at the property's
/// position. Functions without a source declaration (lifted lambdas and local functions) keep their
/// registration order after the declared members.
pub(super) fn facade_source_ordered_members(
    ir: &IrFile,
    functions: impl Iterator<Item = u32>,
) -> Vec<FacadeMember> {
    use super::static_fields::StaticAccessor;
    // A property's getter precedes its setter, whichever of them source declared.
    let declared_setters: krusty::fx_hash::HashSet<u32> = ir
        .local_property_layouts
        .values()
        .filter_map(|layout| match layout {
            krusty::ir::IrLocalPropertyLayout::TopLevelStorage { setter, .. }
            | krusty::ir::IrLocalPropertyLayout::TopLevelAccessor { setter, .. } => *setter,
            _ => None,
        })
        .collect();
    let annotation_markers: krusty::fx_hash::HashMap<u32, u32> = ir
        .package_properties
        .iter()
        .filter_map(|property| {
            ir.jvm_package_property_annotation_marker(property.property)
                .map(|marker| (marker, property.source_order))
        })
        .collect();
    let slot = |accessor: StaticAccessor| match accessor {
        StaticAccessor::Getter => 0,
        StaticAccessor::Setter => 1,
    };
    let mut ordered: Vec<((u32, u8), FacadeMember)> = functions
        .map(|function| {
            if let Some(&order) = annotation_markers.get(&function) {
                return ((order, 2), FacadeMember::Function(function));
            }
            // kotlinc appends the markers of the file's typealiases after every declared member,
            // in the order it met the aliases.
            if ir.is_jvm_type_alias_annotation_marker(function) {
                return ((u32::MAX - 1, 0), FacadeMember::Function(function));
            }
            let order = ir
                .facts(function)
                .source_order
                .as_ref()
                .copied()
                .unwrap_or(u32::MAX);
            // A property's `get<X>$delegate` follows both of its accessors.
            let position = if ir.is_jvm_delegate_method(function) {
                2
            } else if declared_setters.contains(&function) {
                slot(StaticAccessor::Setter)
            } else {
                slot(StaticAccessor::Getter)
            };
            ((order, position), FacadeMember::Function(function))
        })
        .collect();
    for (index, property) in ir.statics.iter().enumerate() {
        if !property.is_facade_owned() {
            continue;
        }
        let index = index as u32;
        for (accessor, present) in [
            (
                StaticAccessor::Getter,
                ir.has_jvm_default_static_getter(index),
            ),
            (
                StaticAccessor::Setter,
                ir.has_jvm_default_static_setter(index),
            ),
        ] {
            if present {
                ordered.push((
                    (property.source_order, slot(accessor)),
                    FacadeMember::DefaultAccessor(index, accessor),
                ));
            }
        }
    }
    ordered.sort_by_key(|(order, _)| *order);
    let mut members: Vec<FacadeMember> = ordered.into_iter().map(|(_, member)| member).collect();
    let mut functions: Vec<u32> = members
        .iter()
        .filter_map(|member| match member {
            FacadeMember::Function(function) => Some(*function),
            FacadeMember::DefaultAccessor(..) => None,
        })
        .collect();
    order_lifted_functions(ir, &mut functions);
    let mut reordered = functions.into_iter();
    for member in &mut members {
        if let FacadeMember::Function(function) = member {
            *function = reordered.next().expect("one function per function slot");
        }
    }
    members
}

/// Interface methods use the same property unit as classes: getter, setter, then the exact
/// property annotation carrier. Implicit field accessors are not interface method declarations.
pub(super) fn interface_functions(ir: &IrFile, class: &IrClass) -> Vec<u32> {
    source_ordered_members(ir, class, None, None)
        .into_iter()
        .flat_map(|member| match member {
            SourceOrderedMember::Property(property) => {
                property.getter.into_iter().chain(property.setter).collect()
            }
            SourceOrderedMember::Function(function) => vec![function],
            _ => Vec::new(),
        })
        .filter(|function| class.methods.contains(function))
        .collect()
}

pub(super) enum SourceOrderedMember<'a> {
    Property(&'a IrProperty),
    /// The compiler-default public accessor of a `companion { … }` block property stored in one
    /// of this class's static fields, at the property's place among the class's members.
    StaticDefaultAccessor(u32, super::static_fields::StaticAccessor),
    Function(u32),
    SecondaryConstructor(usize, &'a IrSecondaryCtor),
}

/// Reorder the forwarders of a mutable mapped delegation among the slots they occupy, by the
/// plan's rank; every other member keeps its place.
pub(super) fn delegated_members_in_java_order<'a>(
    ir: &'a IrFile,
    class: &'a IrClass,
    deferred_serialization_constructor: Option<u32>,
    env: &EmitEnv,
) -> Vec<SourceOrderedMember<'a>> {
    let members = source_ordered_members(
        ir,
        class,
        deferred_serialization_constructor,
        Some(env.super_accessors),
    );
    let plan = &env.collection_members.delegation_order;
    let rank_of = |member: &SourceOrderedMember<'a>| match member {
        SourceOrderedMember::Function(function) => plan.rank(*function),
        SourceOrderedMember::Property(property) => property
            .getter
            .or(property.setter)
            .and_then(|accessor| plan.rank(accessor)),
        _ => None,
    };
    if plan.is_empty() {
        return members;
    }
    plan.reorder(members, rank_of)
}

/// Interleave source declarations through one stable ordering key. Generated constructors are
/// excluded only when their producer recorded an exact later placement; JVM access flags never
/// participate in this semantic schedule.
pub(super) fn source_ordered_members<'a>(
    ir: &'a IrFile,
    class: &'a IrClass,
    deferred_serialization_constructor: Option<u32>,
    super_accessors: Option<&crate::module_calls::SuperAccessors>,
) -> Vec<SourceOrderedMember<'a>> {
    let function_order = |function: u32| {
        ir.facts(function)
            .source_order
            .as_ref()
            .copied()
            .unwrap_or(u32::MAX)
    };
    // A property's accessors are one source-owned unit. A property with an accessor function (a
    // custom accessor, a generated serializer `descriptor`, a delegation forwarder) takes that
    // function's slot and placement, so an implicit peer accessor cannot overtake it.
    let accessor_owner = |function: u32| {
        class
            .properties
            .iter()
            .find(|property| property.getter == Some(function) || property.setter == Some(function))
    };
    let first_accessor = |property: &IrProperty| property.getter.or(property.setter);
    let function_key = plugin_and_structural_member_keys(ir, class);
    use super::static_fields::StaticAccessor;
    let slot = |accessor: StaticAccessor| match accessor {
        StaticAccessor::Getter => 0,
        StaticAccessor::Setter => 1,
    };
    // A stored block property's accessors are one unit at the property's position, getter before
    // setter, whichever of them source declared.
    let block_accessor_slots: krusty::fx_hash::HashMap<u32, (u32, u8)> = ir
        .companion_blocks
        .properties_of(class.fq_name_id())
        .filter(|property| property.storage.is_some())
        .flat_map(|property| {
            [
                (property.getter, StaticAccessor::Getter),
                (property.setter, StaticAccessor::Setter),
            ]
            .into_iter()
            .filter_map(move |(function, accessor)| {
                function.map(|function| (function, (property.source_order, slot(accessor))))
            })
        })
        .collect();
    let property_marker_slots: krusty::fx_hash::HashMap<u32, (u32, u8)> = ir
        .property_annotation_markers
        .iter()
        .filter(|((owner, _), _)| *owner == class.fq_name_id())
        .map(|((_, source_order), marker)| (*marker, (*source_order, 2)))
        .collect();
    let mut ordered: Vec<((u32, u8), SourceOrderedMember<'a>)> = Vec::with_capacity(
        class.properties.len() + class.methods.len() + class.secondary_ctors.len(),
    );
    ordered.extend(
        class
            .properties
            .iter()
            .filter(|property| first_accessor(property).is_none())
            .map(|property| {
                (
                    (property.source_order, 0),
                    SourceOrderedMember::Property(property),
                )
            }),
    );
    ordered.extend(
        static_default_accessors(ir, class).map(|(key, index, accessor)| {
            (
                key,
                SourceOrderedMember::StaticDefaultAccessor(index, accessor),
            )
        }),
    );
    ordered.extend(
        class
            .methods
            .iter()
            .copied()
            .filter(|function| !ir.serialization_cache_methods.contains(function))
            .filter_map(|function| match accessor_owner(function) {
                Some(property) => (first_accessor(property) == Some(function)).then(|| {
                    (
                        if ir.interface_delegation_forwarders.contains(&function) {
                            DELEGATED_MEMBER_KEY
                        } else {
                            (function_order(function), 0)
                        },
                        SourceOrderedMember::Property(property),
                    )
                }),
                None => Some((
                    if ir.is_jvm_delegate_method(function) {
                        (function_order(function), 3)
                    } else if ir.interface_delegation_forwarders.contains(&function) {
                        DELEGATED_MEMBER_KEY
                    } else if ir.follows_delegated_members(class.fq_name_id(), function) {
                        IR_PLUGIN_MEMBER_KEY
                    } else if super_accessors
                        .is_some_and(|accessors| accessors.contains_function(function))
                    {
                        SUPER_ACCESSOR_KEY
                    } else if lowered_after_generated_members(ir, function) {
                        LIFTED_FUNCTION_KEY
                    } else if ir.follows_declared_constructors(class.fq_name_id(), function) {
                        (function_order(function), 1)
                    } else {
                        block_accessor_slots
                            .get(&function)
                            .or_else(|| property_marker_slots.get(&function))
                            .or_else(|| function_key.get(&function))
                            .copied()
                            .unwrap_or((function_order(function), 0))
                    },
                    SourceOrderedMember::Function(function),
                )),
            }),
    );
    ordered.extend(
        class
            .secondary_ctors
            .iter()
            .enumerate()
            .map(|(ordinal, constructor)| {
                (
                    // The exact serialization-plugin deserialization constructor follows every
                    // declared member (`write$Self$main` included), which is kotlinc's member
                    // order for it; the functions kotlinc lifts out of bodies afterwards follow it.
                    if defer_serialization_constructor(ordinal, deferred_serialization_constructor)
                    {
                        DEFERRED_SERIALIZATION_CONSTRUCTOR_KEY
                    } else {
                        (constructor.source_order, 0)
                    },
                    SourceOrderedMember::SecondaryConstructor(ordinal, constructor),
                )
            }),
    );
    ordered.sort_by_key(|(order, _)| *order);
    let mut ordered: Vec<SourceOrderedMember<'a>> =
        ordered.into_iter().map(|(_, member)| member).collect();
    follow_generated_any_impls(ir, &mut ordered);
    let mut functions: Vec<u32> = ordered
        .iter()
        .filter_map(|member| match member {
            SourceOrderedMember::Function(function) => Some(*function),
            _ => None,
        })
        .collect();
    order_lifted_functions(ir, &mut functions);
    let mut reordered = functions.into_iter();
    for member in &mut ordered {
        if let SourceOrderedMember::Function(function) = member {
            *function = reordered.next().expect("one function per function slot");
        }
    }
    ordered
}

/// kotlinc emits each instance `toString`/`hashCode`/`equals` a value class generates directly
/// after the static `-impl` it delegates to. The instance member is the class's generated
/// declaration, which keeps its place among the class's functions, so move it behind its `-impl`.
fn follow_generated_any_impls(ir: &IrFile, ordered: &mut Vec<SourceOrderedMember<'_>>) {
    let function_at = |ordered: &[SourceOrderedMember<'_>], wanted: &dyn Fn(u32) -> bool| {
        ordered.iter().position(
            |member| matches!(member, SourceOrderedMember::Function(function) if wanted(*function)),
        )
    };
    for member in [
        krusty::ir::IrValueClassAnyMember::ToString,
        krusty::ir::IrValueClassAnyMember::HashCode,
        krusty::ir::IrValueClassAnyMember::Equals,
    ] {
        let Some(delegator) = function_at(ordered, &|function| {
            ir.jvm_value_class_any_delegators.get(&function) == Some(&member)
        }) else {
            continue;
        };
        if function_at(ordered, &|function| {
            ir.jvm_value_class_generated_any.get(&function) == Some(&member)
        })
        .is_none()
        {
            continue;
        }
        let moved = ordered.remove(delegator);
        let implementation = function_at(ordered, &|function| {
            ir.jvm_value_class_generated_any.get(&function) == Some(&member)
        })
        .expect("the generated `-impl` is still scheduled");
        ordered.insert(implementation + 1, moved);
    }
}

/// The compiler-default accessors of the `companion { … }` block properties `class` stores, each
/// keyed at its property's place among the class's members, the getter before the setter.
pub(super) fn static_default_accessors<'a>(
    ir: &'a IrFile,
    class: &'a IrClass,
) -> impl Iterator<Item = ((u32, u8), u32, super::static_fields::StaticAccessor)> + 'a {
    use super::static_fields::StaticAccessor;
    (0..ir.statics.len() as u32)
        .filter(move |&index| {
            ir.companion_blocks.is_storage(index)
                && ir.statics[index as usize].owner == Some(class.fq_name_id())
        })
        .flat_map(move |index| {
            let order = ir.statics[index as usize].source_order;
            [
                (
                    StaticAccessor::Getter,
                    0,
                    ir.has_jvm_default_static_getter(index),
                ),
                (
                    StaticAccessor::Setter,
                    1,
                    ir.has_jvm_default_static_setter(index),
                ),
            ]
            .into_iter()
            .filter_map(move |(accessor, slot, present)| {
                present.then_some(((order, slot), index, accessor))
            })
        })
}

/// The schedule key of an `interface by` forwarder. kotlinc generates delegated members after the
/// class's source declarations and after the structural members it synthesizes itself (a data or
/// value class's `toString`, `hashCode` and `equals`), so they follow every member without a source
/// position except the bodies lowered out of members later.
const DELEGATED_MEMBER_KEY: (u32, u8) = (u32::MAX, 2);

/// The schedule key of a member kotlinc's IR plugin adds to the class, such as a serializable
/// class's `write$Self`. The plugin runs after the frontend has declared the delegation members, so
/// its members follow them.
const IR_PLUGIN_MEMBER_KEY: (u32, u8) = (u32::MAX, 3);

/// The schedule key of the serialization plugin's deserialization constructor, which kotlinc emits
/// after every member, `write$Self` included.
const DEFERRED_SERIALIZATION_CONSTRUCTOR_KEY: (u32, u8) = (u32::MAX, 4);

/// The schedule key of a function [`lowered_after_generated_members`].
const LIFTED_FUNCTION_KEY: (u32, u8) = (u32::MAX, 5);

/// The schedule key of an enclosing-instance `access$...$s...` bridge, which kotlinc's
/// `SyntheticAccessorLowering` adds after lifted functions, default constructors, and bridges.
const SUPER_ACCESSOR_KEY: (u32, u8) = (u32::MAX, 6);

/// Whether `function` is a lambda's or local function's implementation that has no declaration
/// order of its own. kotlinc lifts those in `LocalDeclarationsLowering`, after a compiler plugin
/// has generated its members (a serializable class's `write$Self` and deserialization constructor),
/// so they follow every member without a source position, constructors included.
fn lowered_after_generated_members(ir: &IrFile, function: u32) -> bool {
    ir.lifted_functions.contains_key(&function) && !ir.facts(function).source_order.is_some()
}

/// The schedule keys of a data class's members a compiler plugin declares and of its generated
/// `toString`, `hashCode` and `equals`. kotlinc adds a plugin's member, such as a serializable data
/// object's `serializer()`, after the class's source declarations and generates the structural
/// members after it. A class without structural members keeps its plugin members' own keys.
fn plugin_and_structural_member_keys(
    ir: &IrFile,
    class: &IrClass,
) -> std::collections::HashMap<u32, (u32, u8)> {
    use krusty::ir::IrDataClassMemberRole;
    let owner = class.fq_name_id();
    // kotlinc declares a plugin's member before every member a data class generates (`componentN`,
    // `copy`, `toString`, `hashCode`, `equals`), so it precedes the first of them.
    let structural: Vec<(u32, u32)> = [IrDataClassMemberRole::Copy]
        .into_iter()
        .chain((0..class.ctor_param_count).map(IrDataClassMemberRole::Component))
        .chain([
            IrDataClassMemberRole::ToString,
            IrDataClassMemberRole::HashCode,
            IrDataClassMemberRole::Equals,
        ])
        .filter_map(|role| ir.data_class_member(owner, role))
        .filter_map(|function| Some((function, *ir.facts(function).source_order.as_ref()?)))
        .collect();
    let Some(first) = structural.iter().map(|&(_, order)| order).min() else {
        return std::collections::HashMap::new();
    };
    let plugin_members = ir
        .plugin_declaration_functions
        .values()
        .flatten()
        .copied()
        .filter(|function| ir.functions[*function as usize].dispatch_receiver == Some(owner))
        .map(|function| (function, (first, 0)));
    structural
        .iter()
        .map(|&(function, order)| (function, (order, 1)))
        .chain(plugin_members)
        .collect()
}

/// Split the schedule around the primary `<init>`. kotlinc emits a value class's declared members
/// and its `Any` overrides (`toString-impl` … `equals`) first, then the private primary `<init>`,
/// then the generated representation members in a fixed order: `constructor-impl`, `box-impl`,
/// `unbox-impl`, `equals-impl0`. The functions lifted out of member bodies (local functions and
/// lambdas) are added by later lowerings, so they follow all of those in their lifted order. Every
/// other class emits `<init>` first.
pub(super) fn split_around_primary_constructor<'a>(
    ir: &IrFile,
    class: &IrClass,
    ordered: Vec<SourceOrderedMember<'a>>,
    super_accessors: &crate::module_calls::SuperAccessors,
) -> (Vec<SourceOrderedMember<'a>>, Vec<SourceOrderedMember<'a>>) {
    if !class.is_value || !class.has_primary_ctor {
        return (Vec::new(), ordered);
    }
    let representation_rank = |member: &SourceOrderedMember<'_>| match member {
        SourceOrderedMember::Function(function) => ir
            .jvm_value_class_representation_order
            .get(function)
            .copied(),
        _ => None,
    };
    let is_lifted_or_super_accessor = |member: &SourceOrderedMember<'_>| match member {
        SourceOrderedMember::Function(function) => {
            ir.lifted_functions.contains_key(function)
                || super_accessors.contains_function(*function)
        }
        _ => false,
    };
    let (mut after, before): (Vec<_>, Vec<_>) = ordered
        .into_iter()
        .partition(|member| representation_rank(member).is_some());
    after.sort_by_key(|member| representation_rank(member));
    let (lifted, before): (Vec<_>, Vec<_>) =
        before.into_iter().partition(is_lifted_or_super_accessor);
    after.extend(lifted);
    (before, after)
}

/// An enum class's methods in the groups kotlinc's lowerings add them in.
///
/// The frontend declares the source members and the `values`/`valueOf`/`entries` members together,
/// so every declared member precedes those. `LocalDeclarationsLowering` then appends the lifted
/// local functions, `EnumClassLowering` appends `$values`, and the indy lambdas' methods come last of
/// the lowered members. Plugin-generated members (`_init_$_anonymous_`, `access$…`) follow them.
/// A member a frontend plugin declares is generated after the enum's own `values`/`valueOf`/
/// `entries`, so it follows those and precedes the lifted local functions.
pub(super) struct EnumMemberSchedule {
    pub(super) declared: Vec<u32>,
    pub(super) frontend_generated: Vec<u32>,
    pub(super) local_functions: Vec<u32>,
    pub(super) lambdas: Vec<u32>,
    pub(super) plugin_generated: Vec<u32>,
}

impl EnumMemberSchedule {
    /// The lowered lambdas and then the plugin-generated members, which end an enum's methods.
    pub(super) fn trailing_members(&self) -> Vec<u32> {
        self.lambdas
            .iter()
            .chain(&self.plugin_generated)
            .copied()
            .collect()
    }
}

pub(super) fn enum_member_schedule(ir: &IrFile, class: &IrClass) -> EnumMemberSchedule {
    let (plugin_generated, members): (Vec<u32>, Vec<u32>) = class
        .methods
        .iter()
        .partition(|function| ir.synthetic_methods.contains(function));
    let (frontend_generated, members): (Vec<u32>, Vec<u32>) =
        members.into_iter().partition(|function| {
            ir.plugin_declaration_functions
                .values()
                .any(|generated| generated.contains(function))
        });
    let (mut lifted, declared): (Vec<u32>, Vec<u32>) = members
        .into_iter()
        .partition(|function| ir.lifted_functions.contains_key(function));
    order_lifted_functions(ir, &mut lifted);
    let (lambdas, local_functions) = lifted
        .into_iter()
        .partition(|function| is_lifted_lambda(ir, *function));
    EnumMemberSchedule {
        declared,
        frontend_generated,
        local_functions,
        lambdas,
        plugin_generated,
    }
}

/// An enum's source-ordered members: the declared ones, and the `by` delegation forwarders, which
/// kotlinc adds after the enum's `values`/`valueOf`/`entries`.
pub(super) fn enum_source_members<'a>(
    ir: &'a IrFile,
    class: &'a IrClass,
    schedule: &EnumMemberSchedule,
    env: &EmitEnv,
) -> (Vec<SourceOrderedMember<'a>>, Vec<SourceOrderedMember<'a>>) {
    let forwards = |function: &u32| ir.interface_delegation_forwarders.contains(function);
    delegated_members_in_java_order(ir, class, None, env)
        .into_iter()
        .filter(|member| {
            !matches!(member, SourceOrderedMember::Function(function) if !schedule.declared.contains(function))
        })
        .partition(|member| match member {
            SourceOrderedMember::Function(function) => !forwards(function),
            SourceOrderedMember::Property(property) => !property
                .getter
                .or(property.setter)
                .is_some_and(|accessor| forwards(&accessor)),
            _ => true,
        })
}

/// Where kotlinc writes the no-argument constructor an all-default primary constructor gets: before
/// the lambdas it lifts for the class, after the local functions. `None` when no lambda follows, so
/// the constructor ends the class's members.
pub(super) fn default_constructor_slot(
    ir: &IrFile,
    lifted: &[SourceOrderedMember],
) -> Option<usize> {
    lifted.iter().position(|member| {
        matches!(member, SourceOrderedMember::Function(function) if is_lifted_lambda(ir, *function))
    })
}

/// Whether a lifted function implements a lambda, rather than a local function or a local delegated
/// property's accessor (which, like a lambda, has no source name of its own). A lambda a compiler
/// plugin generates is one too, though no source lambda gives it an origin.
pub(super) fn is_lifted_lambda(ir: &IrFile, function: u32) -> bool {
    ir.lambda_origins.contains_key(&function)
        || ir.lifted_functions.get(&function).is_some_and(|(_, site)| {
            site.path.last().is_some_and(|step| {
                matches!(
                    step.kind,
                    krusty::lifting_provenance::LiftingCallableKind::Lambda
                        | krusty::lifting_provenance::LiftingCallableKind::SamReference
                )
            })
        })
}

/// Reorder the functions lowered from lambdas and local functions inside `members` into kotlinc's
/// placement, leaving every other member where it is.
///
/// kotlinc's LocalDeclarationPopupLowering lowers bodies in postfix order and, as it finishes a
/// body, appends that body's local functions to the class in source order; a lambda's body is a
/// body of its own. So `fun box() { fun foo() { fun bar() {} } }` places `box$foo$bar` before
/// `box$foo`. The methods of indy lambdas are added by a later lowering that walks the class's
/// members in their order by then: first every lambda of the declared members' bodies, then those
/// of each lifted local function's body, each nested lambda before the lambda enclosing it.
pub(super) fn order_lifted_functions(ir: &IrFile, members: &mut [u32]) {
    let slots: Vec<usize> = (0..members.len())
        .filter(|&slot| {
            let function = members[slot];
            ir.lifted_functions.contains_key(&function)
                // A specialized implementation is generated at an inline call site. It retains
                // the source lambda's lifting site for class realization, but its placement is
                // already the call-site creation order recorded by `specialized_functions`; do
                // not move it back beside the callee declaration's source lambda.
                && !ir.specialized_functions.contains_key(&function)
        })
        .collect();
    if slots.len() < 2 {
        return;
    }
    // Lowering normally registers each declaration's lifted functions together, in declaration
    // order. A target-realized helper can arrive later, after another member's lambda has already
    // registered its sequence, so restore the recorded member order when all sequences are from
    // this source. Keep registration order across sources: their source-order domains are local.
    let mut sequences = Vec::new();
    for &slot in &slots {
        let (sequence, _) = &ir.lifted_functions[&members[slot]];
        if !sequences.contains(&sequence) {
            sequences.push(sequence);
        }
    }
    if sequences.first().is_some_and(|first| {
        sequences
            .iter()
            .all(|sequence| sequence.source == first.source)
    }) {
        sequences.sort_by_key(|sequence| {
            ir.lifting_sequence_source_order
                .get(*sequence)
                .copied()
                .unwrap_or(u32::MAX)
        });
    }
    // The sequences of an owner numbered as a whole rank as one: their positions already run in
    // source order across them.
    let sequence_rank = |sequence: &krusty::ir::IrLiftingSequence| {
        if sequence.owner.numbers_as_a_whole() {
            Some(0)
        } else {
            sequences.iter().position(|&s| s == sequence)
        }
    };
    let site = |function: &u32| &ir.lifted_functions[function];
    let is_lambda = |function: &u32| is_lifted_lambda(ir, *function);
    let (mut local_functions, lambdas): (Vec<u32>, Vec<u32>) = slots
        .iter()
        .map(|&slot| members[slot])
        .partition(|function| !is_lambda(function));
    local_functions.sort_by(|left, right| {
        let ((left_sequence, left_site), (right_sequence, right_site)) = (site(left), site(right));
        sequence_rank(left_sequence)
            .cmp(&sequence_rank(right_sequence))
            .then_with(|| {
                popup_body_order(
                    ir,
                    (left_sequence, enclosing(&left_site.path)),
                    (right_sequence, enclosing(&right_site.path)),
                )
            })
            .then_with(|| own_position(&left_site.path).cmp(&own_position(&right_site.path)))
    });
    // A lambda's body owner: the declared member (every one of which precedes the lifted local
    // functions), or the lifted local function whose path is the lambda's owning body.
    let body_rank = |function: &u32| {
        let (sequence, lambda_site) = site(function);
        let body = owning_function(&lambda_site.path);
        let owner = local_functions.iter().position(|local| {
            let (local_sequence, local_site) = site(local);
            local_sequence == sequence && *local_site.path == *body
        });
        match (body.is_empty(), owner) {
            (false, Some(owner)) => (1, owner),
            // A whole-numbered owner lifts member by member, in source order.
            _ if sequence.owner.numbers_as_a_whole() => (0, lambda_site.member_start as usize),
            // Overloads share a sequence, yet each one's lambdas belong to its own declaration:
            // they follow the declared members in source order.
            _ => (
                0,
                added_member_order(ir, function)
                    .or_else(|| declaring_member_order(ir, function))
                    .map_or_else(
                        || sequence_rank(sequence).unwrap_or(usize::MAX),
                        |order| order as usize,
                    ),
            ),
        }
    };
    let mut lambdas = lambdas;
    lambdas.sort_by(|left, right| {
        body_rank(left)
            .cmp(&body_rank(right))
            // A parameter default moves into the function's `$default` stub, lifted after the
            // function's own body.
            .then_with(|| {
                site(left)
                    .1
                    .in_parameter_default
                    .cmp(&site(right).1.in_parameter_default)
            })
            .then_with(|| {
                popup_body_order(
                    ir,
                    (&site(left).0, &site(left).1.path),
                    (&site(right).0, &site(right).1.path),
                )
            })
    });
    for (slot, function) in slots
        .into_iter()
        .zip(local_functions.into_iter().chain(lambdas))
    {
        members[slot] = function;
    }
}

/// Where `function` sorts among a class's members when a compiler plugin wrote it in a member it
/// added: after every source member.
fn added_member_order(ir: &IrFile, function: &u32) -> Option<u32> {
    let (sequence, site) = &ir.lifted_functions[function];
    let entry = own_position(&site.path)
        .and_then(|position| ir.lifting_sequences.get(sequence)?.get(&position))?;
    Some(match entry.added_member? {
        krusty::ir::AddedMember::Function => u32::MAX - 1,
        krusty::ir::AddedMember::Constructor => u32::MAX,
    })
}

/// The source order of the declared member whose body writes `function`, a lifted lambda: its
/// declaring function's, or else the earliest member of its sequence (a property initializer's
/// lambda has no function of its own).
fn declaring_member_order(ir: &IrFile, function: &u32) -> Option<u32> {
    let (sequence, site) = &ir.lifted_functions[function];
    let function_order = own_position(&site.path)
        .and_then(|position| ir.lifting_sequences.get(sequence)?.get(&position))
        .and_then(|entry| match entry.container? {
            krusty::ir::IrEnclosure::Function(member)
            | krusty::ir::IrEnclosure::DefaultFunction(member) => {
                ir.facts(member).source_order.as_ref().copied()
            }
            _ => None,
        });
    function_order.or_else(|| ir.lifting_sequence_source_order.get(sequence).copied())
}

fn own_position(path: &[krusty::fir::FirLiftingStep]) -> Option<u32> {
    path.last().map(|step| step.position)
}

/// The body a lifted local function is declared in: the path of the local callable, lambda or local
/// function, that encloses it, or the empty path of the container itself.
fn enclosing(path: &[krusty::fir::FirLiftingStep]) -> &[krusty::fir::FirLiftingStep] {
    &path[..path.len().saturating_sub(1)]
}

/// The function whose body a lambda's method is generated from: the path of its nearest enclosing
/// local function, or the empty path of the container itself.
fn owning_function(path: &[krusty::fir::FirLiftingStep]) -> &[krusty::fir::FirLiftingStep] {
    let enclosing = &path[..path.len().saturating_sub(1)];
    let depth = enclosing
        .iter()
        .rposition(|step| {
            step.kind == krusty::lifting_provenance::LiftingCallableKind::LocalFunction
        })
        .map_or(0, |index| index + 1);
    &enclosing[..depth]
}

/// Postfix order of two bodies (or lambdas) of one sequence: a nested one finishes before the one
/// enclosing it, and siblings finish in source order.
fn popup_body_order(
    ir: &IrFile,
    (left_sequence, left): (
        &krusty::ir::IrLiftingSequence,
        &[krusty::fir::FirLiftingStep],
    ),
    (right_sequence, right): (
        &krusty::ir::IrLiftingSequence,
        &[krusty::fir::FirLiftingStep],
    ),
) -> std::cmp::Ordering {
    // Siblings finish in the sequence's source order, not in position order: a SAM adapter takes a
    // position after every source callable but an order beside the value it adapts.
    let order = |sequence: &krusty::ir::IrLiftingSequence, step: &krusty::fir::FirLiftingStep| {
        ir.lifting_sequences
            .get(sequence)
            .and_then(|entries| entries.get(&step.position))
            .map_or_else(
                || krusty::lifting_provenance::LiftingOrder::of_source(step.position),
                |entry| entry.order,
            )
    };
    for (left_step, right_step) in left.iter().zip(right) {
        if left_step.position != right_step.position {
            return order(left_sequence, left_step).cmp(&order(right_sequence, right_step));
        }
    }
    // One path is a prefix of the other: the longer (nested) one finishes first.
    right.len().cmp(&left.len())
}

/// The `$annotations` marker methods emitted with their property's accessors, by fid. kotlinc emits a
/// marker directly after the accessors of the property it describes, not after every property's — so
/// the class's method loop must skip a marker it already wrote here.
pub(super) fn property_annotation_marker_fids(
    ir: &IrFile,
    c: &IrClass,
) -> krusty::fx_hash::HashSet<u32> {
    c.properties
        .iter()
        .filter_map(|property| {
            ir.property_annotation_markers
                .get(&(c.fq_name_id(), property.source_order))
                .copied()
        })
        .collect()
}

pub(super) struct PostPrimaryMembers<'a> {
    pub(super) declared: Vec<SourceOrderedMember<'a>>,
    pub(super) lifted: Vec<SourceOrderedMember<'a>>,
    pub(super) super_accessors: Vec<SourceOrderedMember<'a>>,
}

/// Split post-primary members into declared members (eligible for `@JvmOverloads`), lifted
/// functions/lambdas, and enclosing super accessors (which follow bridges).
pub(super) fn split_post_primary_members<'a>(
    ir: &IrFile,
    mut after_primary: Vec<SourceOrderedMember<'a>>,
    super_accessors: &crate::module_calls::SuperAccessors,
) -> PostPrimaryMembers<'a> {
    let mut lifted = after_primary.split_off(
        after_primary
            .iter()
            .position(|member| {
                matches!(
                    member,
                    SourceOrderedMember::Function(function)
                        if ir.lifted_functions.contains_key(function)
                            || super_accessors.contains_function(*function)
                )
            })
            .unwrap_or(after_primary.len()),
    );
    let super_accessors = lifted.split_off(
        lifted
            .iter()
            .position(|member| {
                matches!(
                    member,
                    SourceOrderedMember::Function(function)
                        if super_accessors.contains_function(*function)
                )
            })
            .unwrap_or(lifted.len()),
    );
    PostPrimaryMembers {
        declared: after_primary,
        lifted,
        super_accessors,
    }
}

#[cfg(test)]
mod tests;

/// Where the inherited interface default forwarders fall among the declared members: they are the
/// fake overrides of their supertypes, which kotlinc writes in supertype order, so a delegated
/// member of a later supertype ends the forwarders of the earlier ones. What no delegated member
/// displaced precedes `@JvmOverloads` and lifted callables.
pub(super) struct ForwarderSchedule {
    supertypes: Vec<krusty::types::TypeName>,
    positions: Vec<usize>,
    written: Vec<bool>,
    tail_position: Option<usize>,
}

pub(super) fn emit_declared<'a>(
    context: (&'a IrFile, &'a IrClass, &EmitEnv<'_>),
    members: Vec<SourceOrderedMember<'a>>,
    cw: &mut super::ClassWriter,
    emit_member: impl FnMut(SourceOrderedMember<'a>, &mut super::ClassWriter),
) {
    let (ir, class, env) = context;
    ForwarderSchedule::new(ir, class, env).emit_members(context, members, cw, emit_member);
}

impl ForwarderSchedule {
    pub(super) fn new(ir: &IrFile, class: &IrClass, env: &EmitEnv<'_>) -> Self {
        let positions =
            super::inherited_default_forwarders::forwarder_supertype_positions(ir, class, env);
        Self {
            supertypes: class.interfaces.iter().collect(),
            written: vec![false; positions.len()],
            positions,
            tail_position: None,
        }
    }

    fn delegated_position(&self, ir: &IrFile, member: &SourceOrderedMember<'_>) -> Option<usize> {
        let function = match member {
            SourceOrderedMember::Function(function) => Some(*function),
            SourceOrderedMember::Property(property) => property.getter.or(property.setter),
            _ => None,
        }?;
        let origin = ir.interface_delegation_origins.get(&function)?;
        Some(
            self.supertypes
                .iter()
                .position(|&interface| interface == origin.interface)
                .map_or(usize::MAX, |index| index + 1),
        )
    }

    /// Write `members` through `emit_member`, with the forwarders each one makes due before it and
    /// the rest after the last.
    pub(super) fn emit_members<'a>(
        mut self,
        context: (&IrFile, &IrClass, &EmitEnv<'_>),
        members: impl IntoIterator<Item = SourceOrderedMember<'a>>,
        cw: &mut super::ClassWriter,
        mut emit_member: impl FnMut(SourceOrderedMember<'a>, &mut super::ClassWriter),
    ) {
        for member in members {
            self.emit_due_before(context, &member, cw);
            emit_member(member, cw);
        }
        self.emit_remaining(context, cw);
    }

    /// Write the forwarders due before `member`: those of supertypes listed before the one whose
    /// delegated members `member` begins.
    fn emit_due_before(
        &mut self,
        (ir, class, env): (&IrFile, &IrClass, &EmitEnv<'_>),
        member: &SourceOrderedMember<'_>,
        cw: &mut super::ClassWriter,
    ) {
        let ready = self.due_before(ir, member);
        if !ready.is_empty() {
            super::inherited_default_forwarders::emit_default_impls_forwarders_matching(
                ir,
                class,
                cw,
                env,
                |index| ready.contains(&index),
            );
        }
    }

    /// Write the forwarders no delegated member displaced, after the last declared member.
    fn emit_remaining(
        &self,
        (ir, class, env): (&IrFile, &IrClass, &EmitEnv<'_>),
        cw: &mut super::ClassWriter,
    ) {
        super::inherited_default_forwarders::emit_default_impls_forwarders_matching(
            ir,
            class,
            cw,
            env,
            |index| !self.written[index],
        );
    }

    fn due_before(&mut self, ir: &IrFile, member: &SourceOrderedMember<'_>) -> Vec<usize> {
        if let Some(position) = self.delegated_position(ir, member) {
            self.tail_position = Some(position);
        }
        let Some(position) = self.tail_position else {
            return Vec::new();
        };
        let mut ready = Vec::new();
        for (index, &forwarder) in self.positions.iter().enumerate() {
            if !self.written[index] && forwarder < position {
                self.written[index] = true;
                ready.push(index);
            }
        }
        ready
    }
}
