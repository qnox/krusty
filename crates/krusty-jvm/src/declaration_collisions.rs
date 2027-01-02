//! JVM declaration-signature validation after representation selection.
//!
//! Kotlin declarations can be distinct at the source level while their JVM realizations collide.
//! This pass runs only after representation passes have selected physical method names and types,
//! so FIR and common lowering never depend on JVM descriptors.

use crate::jvm_checks::DeclarationClash;
use krusty::diag::{DiagSink, Span};
use krusty::ir::{FunId, IrFile};
use krusty::types::TyKind;

pub(crate) mod duplicate_class_names;
pub(crate) mod inherited_signature_diagnostics;
mod local_function_diagnostics;
mod package_method_diagnostics;
mod property_marker_diagnostics;
pub(crate) mod renamed_builtin_clashes;

pub(crate) use package_method_diagnostics::FacadeSlot;

/// Kotlin 2.5 reports a JVM signature clash of a generated or inherited member at the class name.
fn class_clash_span(ir: &IrFile, class: krusty::ir::ClassId) -> Option<Span> {
    if ir
        .reference
        .has(krusty::kotlin_version::Quirk::JvmClashPointsToClassName)
    {
        ir.class_name_span(class)
    } else {
        ir.class_diagnostic_span(class)
    }
}

/// Kotlin 2.5 reports a clash at the start of the written declaration.
pub(crate) fn source_clash_span(
    ir: &IrFile,
    keyword: Option<Span>,
    declaration: Option<Span>,
) -> Option<Span> {
    if ir
        .reference
        .has(krusty::kotlin_version::Quirk::JvmSourceClashPointsToDeclarationStart)
    {
        declaration.or(keyword)
    } else {
        keyword
    }
}

pub(crate) fn function_clash_offset(ir: &IrFile, function: FunId) -> Option<u32> {
    let position = ir.function_position(function);
    if ir
        .reference
        .has(krusty::kotlin_version::Quirk::JvmSourceClashPointsToDeclarationStart)
    {
        position.declaration_offset.or(position.signature_offset)
    } else {
        position.signature_offset
    }
}

/// The methods `ir`'s multifile part leaves its facade to forward, with their declarations.
pub(crate) fn facade_slots(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    diags: &mut DiagSink,
) -> Result<Vec<FacadeSlot>, ()> {
    package_method_diagnostics::facade_slots(ir, override_results).map_err(|errors| {
        for (span, message) in errors {
            diags.internal_error(span, message);
        }
    })
}

/// One physical `(name, descriptor)` slot and the part-indexed declarations occupying it.
type SlotGroup<'a> = ((&'a str, &'a str), Vec<(usize, &'a FacadeSlot)>);

/// kotlinc's platform declaration clashes between the parts of one multifile facade, in its
/// order: a signature that more than one part declares is one module error listing every
/// declaration. Each part's own clashes are reported where the part is checked. Kotlin 2.4.21
/// reports a signature shared by default stubs only when a source declaration also declares it.
pub(crate) fn facade_clashes<'a>(parts: impl IntoIterator<Item = &'a [FacadeSlot]>) -> Vec<String> {
    let mut groups: Vec<SlotGroup<'a>> = Vec::new();
    for (part, slots) in parts.into_iter().enumerate() {
        for slot in slots {
            let key = (slot.name.as_str(), slot.descriptor.as_str());
            match groups.iter_mut().find(|(candidate, _)| *candidate == key) {
                Some((_, members)) => members.push((part, slot)),
                None => groups.push((key, vec![(part, slot)])),
            }
        }
    }
    groups
        .into_iter()
        .filter(|(_, members)| {
            members.iter().any(|(part, _)| *part != members[0].0)
                && members.iter().any(|(_, slot)| slot.contributes_clash)
        })
        .map(|((name, descriptor), mut members)| {
            members.sort_by(|(_, left), (_, right)| left.order.cmp(&right.order));
            let listed = members
                .iter()
                .map(|(_, slot)| slot.rendered.clone())
                .collect::<Vec<_>>();
            clash_message(name, descriptor, &listed)
        })
        .collect()
}

pub(super) fn validate(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    callables: &krusty::backend::CheckedBackendCallables,
    delegated_arrays: &crate::property_references::DelegatedPropertyArrays,
    diags: &mut DiagSink,
) -> Result<(), ()> {
    let errors_before = diags.error_count();
    crate::jvm_checks::run(
        &crate::jvm_checks::ClashSubject {
            ir,
            slots: inherited_signature_diagnostics::SlotSignatureFacts {
                override_results,
                callables,
            },
        },
        diags,
    );
    let slot_clash = diags.error_count() > errors_before;
    let mut log = Vec::new();
    let platform_clash = report_platform_declaration_clashes(ir, override_results, &mut log)
        | slot_clash
        | report_jvm_field_companion_alias_clashes(ir, &mut log)
        | report_jvm_field_enum_entry_clashes(ir, &mut log)
        | report_jvm_field_companion_block_const_clashes(ir, &mut log)
        | report_delegated_property_array_clashes(ir, delegated_arrays, &mut log);
    crate::jvm_checks::report_declaration_clashes(ir, std::mem::take(&mut log), diags);
    let mut constructor_diagnostics = Vec::new();
    for (class_id, class) in ir.classes.iter().enumerate() {
        let mut reported = krusty::fx_hash::HashSet::default();
        for clash in crate::ir_emit::jvm_overloads::constructor_version_clashes(ir, class) {
            let primary = ir
                .primary_constructor_diagnostic_span(class_id as krusty::ir::ClassId)
                .or_else(|| class_clash_span(ir, class_id as krusty::ir::ClassId))
                .unwrap_or_else(|| Span::new(0, 0));
            let (spans, message) = constructor_version_clash_diagnostic(class, primary, clash);
            // The constructor's first occupied slot supplies its diagnostic. Several shortened
            // wrappers may clash at the same declaration, including those from @JvmOverloads.
            for span in spans {
                if reported.insert((span.lo, span.hi)) {
                    constructor_diagnostics.push((span, message.clone()));
                }
            }
        }
        if let Err(message) = reject_duplicate_constructors(ir, class) {
            report_clash(&mut log, Span::new(0, 0), message);
            crate::jvm_checks::report_declaration_clashes(ir, std::mem::take(&mut log), diags);
            return Err(());
        }
    }
    let constructor_clash = !constructor_diagnostics.is_empty();
    constructor_diagnostics.sort_by_key(|(span, _)| (span.lo, span.hi));
    for (span, message) in constructor_diagnostics {
        report_clash(&mut log, span, message);
    }
    crate::jvm_checks::report_declaration_clashes(ir, std::mem::take(&mut log), diags);
    let package_clashes = match package_method_diagnostics::report(ir, override_results) {
        Ok(clashes) => clashes,
        Err(errors) => {
            for (span, message) in errors {
                diags.internal_error(span, message);
            }
            return Err(());
        }
    };
    let package_clash = !package_clashes.is_empty();
    for (span, message) in package_clashes {
        report_clash(&mut log, span, message);
    }
    crate::jvm_checks::report_declaration_clashes(ir, std::mem::take(&mut log), diags);
    let local_function_clashes = match local_function_diagnostics::report(ir, override_results) {
        Ok(clashes) => clashes,
        Err(errors) => {
            for (span, message) in errors {
                diags.internal_error(span, message);
            }
            return Err(());
        }
    };
    let local_function_clash = !local_function_clashes.is_empty();
    for (span, message) in local_function_clashes {
        report_clash(&mut log, span, message);
    }
    crate::jvm_checks::report_declaration_clashes(ir, std::mem::take(&mut log), diags);
    if platform_clash || package_clash || local_function_clash || constructor_clash {
        Err(())
    } else {
        Ok(())
    }
}

/// A generated delegated-property array is itself a physical field declaration. Once a public
/// source field has displaced it to `$N`, an ordinary companion property with that exact allocated
/// signature is a platform clash; private-storage suffixing must not silently erase the source
/// declaration Kotlin reports.
fn report_delegated_property_array_clashes(
    ir: &IrFile,
    delegated_arrays: &crate::property_references::DelegatedPropertyArrays,
    log: &mut Vec<DeclarationClash>,
) -> bool {
    let mut clashes = Vec::new();
    for (class_id, class) in ir.classes.iter().enumerate() {
        if delegated_arrays.elements(class.fq_name).is_none() {
            continue;
        }
        let field_name = delegated_arrays.field_name(class.fq_name);
        for (index, field) in ir.statics.iter().enumerate() {
            if field.owner != Some(class.fq_name)
                || ir.static_field_jvm_name(index as u32) != field_name
                || krusty::jvm::names::type_descriptor(field.ty)
                    != crate::property_references::delegated_arrays::DESCRIPTOR
                || ir.is_jvm_field_static(index as u32)
            {
                continue;
            }
            let Some((_, property)) = ir.jvm_companion_static_declaration(index as u32) else {
                continue;
            };
            let (Some(class_span), Some(property_span)) = (
                class_clash_span(ir, class_id as u32),
                source_clash_span(ir, property.diagnostic_span, property.declaration_span),
            ) else {
                continue;
            };
            let Ok(property_ty) = source_type_name(property.ty) else {
                continue;
            };
            let owner = class.fq_name.render().replace(['/', '$'], ".");
            let kind = if property.is_var { "var" } else { "val" };
            let declaration = format!(
                "{kind} `{}`: {property_ty} defined in {owner}",
                property.name
            );
            let generated =
                format!("val `{field_name}`: Array<out KProperty<out Any?>> defined in {owner}");
            let message = clash_message(
                field_name,
                crate::property_references::delegated_arrays::DESCRIPTOR,
                &[declaration, generated],
            );
            clashes.push((class_span.lo, message.clone()));
            clashes.push((property_span.lo, message));
        }
    }
    clashes.sort_by_key(|(offset, _)| *offset);
    let found = !clashes.is_empty();
    for (offset, message) in clashes {
        report_clash(log, Span::new(offset, offset), message);
    }
    found
}

/// A companion property's public `@JvmField` surface cannot be renamed away from an enclosing
/// class's synthetic `Companion` alias. A same-signature declaration is therefore a platform
/// declaration clash, unlike ordinary private companion backing storage, which kotlinc is free to
/// disambiguate with a `$N` physical name.
fn report_jvm_field_companion_alias_clashes(ir: &IrFile, log: &mut Vec<DeclarationClash>) -> bool {
    let mut clashes = Vec::new();
    for (class_id, class) in ir.classes.iter().enumerate() {
        let Some(companion) = class.companion_class else {
            continue;
        };
        let name = crate::companion_storage::field_name(class.fq_name, companion);
        let descriptor = format!("L{};", companion.render());
        for (index, _) in ir.statics.iter().enumerate().filter(|(_, storage)| {
            storage.owner == Some(class.fq_name)
                && storage.name == name
                && krusty::jvm::names::type_descriptor(storage.ty) == descriptor
        }) {
            if !ir.is_jvm_field_static(index as u32) {
                continue;
            }
            let Some((_, property)) = ir.jvm_companion_static_declaration(index as u32) else {
                continue;
            };
            let Ok(ty) = source_type_name(property.ty) else {
                continue;
            };
            let owner = class.fq_name.render().replace(['/', '$'], ".");
            let kind = if property.is_var { "var" } else { "val" };
            let declaration = format!("{kind} {}: {ty} defined in {owner}", property.name);
            let message = format!(
                "Platform declaration clash: The following declarations have the same JVM signature ({name}{descriptor}):\n    {declaration}\n    {declaration}"
            );
            let class_span = class_clash_span(ir, class_id as u32)
                .expect("a source class with a companion retains its exact diagnostic span");
            clashes.push((class_span.lo, message.clone()));
            let span = source_clash_span(ir, property.diagnostic_span, property.declaration_span)
                .expect("a source companion @JvmField retains its exact diagnostic span");
            clashes.push((span.lo, message));
        }
    }
    clashes.sort_by_key(|(offset, _)| *offset);
    let found = !clashes.is_empty();
    for (offset, message) in clashes {
        report_clash(log, Span::new(offset, offset), message);
    }
    found
}

/// An enum entry and a companion `@JvmField` are both public static fields on the enum class. When
/// their full JVM signatures match, neither declaration may receive the private-storage `$N`
/// disambiguation: both spellings are part of the Java-facing ABI.
fn report_jvm_field_enum_entry_clashes(ir: &IrFile, log: &mut Vec<DeclarationClash>) -> bool {
    let mut clashes = Vec::new();
    for class in ir.classes.iter().filter(|class| class.is_enum) {
        let descriptor = format!("L{};", class.fq_name.render());
        let owner = class.fq_name.render().replace(['/', '$'], ".");
        for (index, field) in ir.statics.iter().enumerate().filter(|(_, field)| {
            field.owner == Some(class.fq_name)
                && krusty::jvm::names::type_descriptor(field.ty) == descriptor
        }) {
            if !ir.is_jvm_field_static(index as u32) {
                continue;
            }
            let Some((_, property)) = ir.jvm_companion_static_declaration(index as u32) else {
                continue;
            };
            let Some(entry) = class
                .enum_entries
                .iter()
                .find(|entry| entry.name == field.name)
            else {
                continue;
            };
            let (Some(entry_span), Some(property_span)) = (
                entry.diagnostic_span,
                source_clash_span(ir, property.diagnostic_span, property.declaration_span),
            ) else {
                continue;
            };
            let Ok(ty) = source_type_name(property.ty) else {
                continue;
            };
            let kind = if property.is_var { "var" } else { "val" };
            let mut declarations = vec![
                (
                    entry_span,
                    format!("val {}: {ty} defined in {owner}", entry.name),
                ),
                (
                    property_span,
                    format!("{kind} {}: {ty} defined in {owner}", property.name),
                ),
            ];
            declarations.sort_by_key(|(span, _)| span.lo);
            let rendered = declarations
                .iter()
                .map(|(_, declaration)| declaration.clone())
                .collect::<Vec<_>>();
            let message = clash_message(&field.name, &descriptor, &rendered);
            clashes.extend(
                declarations
                    .into_iter()
                    .map(|(span, _)| (span.lo, message.clone())),
            );
        }
    }
    clashes.sort_by_key(|(offset, _)| *offset);
    let found = !clashes.is_empty();
    for (offset, message) in clashes {
        report_clash(log, Span::new(offset, offset), message);
    }
    found
}

/// A companion-block `const val` and a companion-object `@JvmField` are both public fields on the
/// enclosing class. Neither public ABI may receive the backing-storage `$N` disambiguation used
/// for an ordinary private block field, so an exact physical-signature collision is rejected.
fn report_jvm_field_companion_block_const_clashes(
    ir: &IrFile,
    log: &mut Vec<DeclarationClash>,
) -> bool {
    let mut clashes = Vec::new();
    for (jvm_field_index, jvm_field) in ir.statics.iter().enumerate() {
        if !ir.is_jvm_field_static(jvm_field_index as u32) {
            continue;
        }
        let Some(owner) = jvm_field.owner else {
            continue;
        };
        let descriptor = krusty::jvm::names::type_descriptor(jvm_field.ty);
        let Some((_, property)) = ir.jvm_companion_static_declaration(jvm_field_index as u32)
        else {
            continue;
        };
        let Some(property_span) =
            source_clash_span(ir, property.diagnostic_span, property.declaration_span)
        else {
            continue;
        };
        let Some(block) = ir.companion_blocks.properties_of(owner).find(|block| {
            block.is_const
                && block.storage.is_some_and(|storage| {
                    let storage = &ir.statics[storage as usize];
                    storage.name == jvm_field.name
                        && krusty::jvm::names::type_descriptor(storage.ty) == descriptor
                })
        }) else {
            continue;
        };
        let Some(block_span) = source_clash_span(ir, block.diagnostic_span, block.declaration_span)
        else {
            continue;
        };
        let (Ok(block_ty), Ok(property_ty)) =
            (source_type_name(block.ty), source_type_name(property.ty))
        else {
            continue;
        };
        let outer = owner.render().replace(['/', '$'], ".");
        let block_kind = if block.is_var { "var" } else { "val" };
        let property_kind = if property.is_var { "var" } else { "val" };
        let mut declarations = vec![
            (
                block_span,
                format!("{block_kind} {}: {block_ty} defined in {outer}", block.name),
            ),
            (
                property_span,
                format!(
                    "{property_kind} {}: {property_ty} defined in {outer}",
                    property.name
                ),
            ),
        ];
        declarations.sort_by_key(|(span, _)| span.lo);
        let rendered = declarations
            .iter()
            .map(|(_, declaration)| declaration.clone())
            .collect::<Vec<_>>();
        let message = clash_message(&jvm_field.name, &descriptor, &rendered);
        clashes.extend(
            declarations
                .into_iter()
                .map(|(span, _)| (span.lo, message.clone())),
        );
    }
    clashes.sort_by_key(|(offset, _)| *offset);
    let found = !clashes.is_empty();
    for (offset, message) in clashes {
        report_clash(log, Span::new(offset, offset), message);
    }
    found
}

/// Source methods whose physical JVM name and descriptor are identical. Kotlin already rejected
/// members that share a declaration signature, so a group here differs in Kotlin and collides only
/// after erasure. A generated property-annotation marker is the one representation that must join
/// these groups: it occupies the class method namespace and kotlinc reports its clash at the class
/// header as well as at each colliding source method.
#[derive(Clone, Copy)]
enum MemberMethodDeclaration {
    Source {
        offset: u32,
        function: FunId,
    },
    /// The outer class's static bridge of `@JvmStatic` companion member `function`, reported at
    /// that member's declaration.
    CompanionBridge {
        offset: u32,
        function: FunId,
    },
    /// The outer class's static bridge of the compiler-default accessor of `@JvmStatic` property
    /// `property` of the companion `companion`, reported at the property.
    CompanionAccessorBridge {
        offset: u32,
        companion: usize,
        property: usize,
        setter: bool,
    },
    GeneratedDataMember {
        offset: u32,
        function: FunId,
    },
    GeneratedMethod {
        offset: u32,
    },
    InPlaceDelegate {
        offset: u32,
        function: FunId,
        source_order: u32,
    },
    DelegationForwarder {
        offset: u32,
        function: FunId,
    },
    PropertyAnnotationMarker {
        offset: u32,
        function: FunId,
        source_order: u32,
    },
    PropertyAccessor {
        offset: u32,
        function: Option<FunId>,
        property: PropertyAccessorDeclaration,
        setter: bool,
    },
}

impl MemberMethodDeclaration {
    /// The source offset this declaration's clash is reported at.
    fn offset(self) -> u32 {
        match self {
            Self::Source { offset, .. }
            | Self::CompanionBridge { offset, .. }
            | Self::CompanionAccessorBridge { offset, .. }
            | Self::GeneratedDataMember { offset, .. }
            | Self::GeneratedMethod { offset }
            | Self::InPlaceDelegate { offset, .. }
            | Self::DelegationForwarder { offset, .. }
            | Self::PropertyAnnotationMarker { offset, .. }
            | Self::PropertyAccessor { offset, .. } => offset,
        }
    }
}

#[derive(Clone, Copy)]
enum PropertyAccessorDeclaration {
    Member(usize),
    MemberExtension(usize),
    CompanionBlock(u32),
}

fn property_accessor_declaration(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    function: FunId,
) -> Option<(PropertyAccessorDeclaration, bool)> {
    for (index, property) in class.properties.iter().enumerate() {
        if property.getter == Some(function) {
            return Some((PropertyAccessorDeclaration::Member(index), false));
        }
        if property.setter == Some(function) {
            return Some((PropertyAccessorDeclaration::Member(index), true));
        }
    }
    if let Some(properties) = ir.member_ext_props.get(&class.fq_name) {
        for (index, property) in properties.iter().enumerate() {
            if property.getter == function {
                return Some((PropertyAccessorDeclaration::MemberExtension(index), false));
            }
            if property.setter == Some(function) {
                return Some((PropertyAccessorDeclaration::MemberExtension(index), true));
            }
        }
    }
    ir.companion_blocks
        .properties_of(class.fq_name_id())
        .find_map(|property| {
            if property.getter == Some(function) {
                Some((
                    PropertyAccessorDeclaration::CompanionBlock(property.source_order),
                    false,
                ))
            } else if property.setter == Some(function) {
                Some((
                    PropertyAccessorDeclaration::CompanionBlock(property.source_order),
                    true,
                ))
            } else {
                None
            }
        })
}

fn report_platform_declaration_clashes(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    log: &mut Vec<DeclarationClash>,
) -> bool {
    let mut clashes = Vec::new();
    let delegate_getters = ir
        .jvm_delegate_methods_with_getters()
        .collect::<krusty::fx_hash::HashMap<_, _>>();
    for (class_id, class) in ir.classes.iter().enumerate() {
        let mut groups: krusty::fx_hash::HashMap<(String, String), Vec<MemberMethodDeclaration>> =
            krusty::fx_hash::HashMap::default();
        for &method in &class.methods {
            // A function whose body was expanded where it is called is no method of the class: a
            // lambda invoked where it is written keeps the spelling of the method it would have
            // been, which another lifted callable of the sequence may take.
            if ir.inline_only_fns.contains(&method) {
                continue;
            }
            let Some(function) = ir.functions.get(method as usize) else {
                continue;
            };
            let declaration = if let Some(offset) = function_clash_offset(ir, method) {
                MemberMethodDeclaration::Source {
                    offset,
                    function: method,
                }
            } else if ir.is_data_class_member(class.fq_name_id(), method) {
                let Some(offset) = class_clash_span(ir, class_id as u32).map(|span| span.lo) else {
                    continue;
                };
                MemberMethodDeclaration::GeneratedDataMember {
                    offset,
                    function: method,
                }
            } else if let Some(&getter) = delegate_getters.get(&method) {
                MemberMethodDeclaration::InPlaceDelegate {
                    offset: class_clash_span(ir, class_id as u32).map_or(0, |span| span.lo),
                    function: method,
                    source_order: ir
                        .facts(getter)
                        .source_order
                        .as_ref()
                        .copied()
                        .unwrap_or(u32::MAX),
                }
            } else if member_method_is_inventoried(ir, class_id as u32, class, method) {
                // A property accessor or annotation marker is inserted below with its semantic
                // declaration identity and exact source span.
                continue;
            } else if ir.local_function_spans.contains_key(&method) {
                // A lifted local function is reported at its own declaration by
                // `local_function_diagnostics`.
                continue;
            } else if ir.interface_delegation_forwarders.contains(&method) {
                let offset = class_clash_span(ir, class_id as u32).map_or(0, |span| span.lo);
                if let Some((property, setter)) = property_accessor_declaration(ir, class, method) {
                    MemberMethodDeclaration::PropertyAccessor {
                        offset,
                        function: Some(method),
                        property,
                        setter,
                    }
                } else {
                    MemberMethodDeclaration::DelegationForwarder {
                        offset,
                        function: method,
                    }
                }
            } else {
                // Uninventoried representation-only methods still occupy the same physical
                // namespace as implicit property accessors. Associate them with the owning class
                // for diagnostics; the group key already carries the descriptor selected by the
                // backend from their function identity.
                MemberMethodDeclaration::GeneratedMethod {
                    offset: class_clash_span(ir, class_id as u32).map_or(0, |span| span.lo),
                }
            };
            let descriptor = crate::ir_emit::function_descriptor(ir, override_results, method);
            groups
                .entry((function.name.clone(), descriptor))
                .or_default()
                .push(declaration);
        }
        for bridge in crate::ir_emit::jvm_static_members::companion_bridges(ir, class) {
            let crate::ir_emit::jvm_static_members::CompanionBridgeTarget::DefaultAccessor {
                property,
                side,
            } = bridge
            else {
                continue;
            };
            let Some((signature, Some(offset))) =
                crate::ir_emit::jvm_static_members::companion_default_accessor_bridge_signature(
                    ir,
                    class,
                    property,
                    side,
                    override_results,
                )
            else {
                continue;
            };
            let companion = class
                .companion_class
                .and_then(|companion| ir.class_id_by_name(companion))
                .expect("a companion bridge has a companion");
            groups
                .entry((signature.name, signature.descriptor))
                .or_default()
                .push(MemberMethodDeclaration::CompanionAccessorBridge {
                    offset,
                    companion: companion as usize,
                    property: property as usize,
                    setter: matches!(side, crate::ir_emit::PropertyAccessorSide::Setter),
                });
        }
        for function in crate::ir_emit::jvm_static_members::companion_bridge_functions(ir, class) {
            let Some(offset) =
                crate::ir_emit::jvm_static_members::companion_bridge_diagnostic_offset(
                    ir, class, function,
                )
            else {
                continue;
            };
            let descriptor = crate::ir_emit::function_descriptor(ir, override_results, function);
            groups
                .entry((ir.functions[function as usize].name.clone(), descriptor))
                .or_default()
                .push(MemberMethodDeclaration::CompanionBridge { offset, function });
        }
        for (property_index, property) in class.properties.iter().enumerate() {
            for (setter, function, span, side) in [
                (
                    false,
                    property.getter,
                    property.getter_diagnostic_span,
                    crate::ir_emit::PropertyAccessorSide::Getter,
                ),
                (
                    true,
                    property.setter,
                    property.setter_diagnostic_span,
                    crate::ir_emit::PropertyAccessorSide::Setter,
                ),
            ] {
                let property_span =
                    source_clash_span(ir, property.diagnostic_span, property.declaration_span);
                let Some(offset) = span.or(property_span).map(|span| span.lo) else {
                    continue;
                };
                let signature = if let Some(function) = function {
                    if ir.function_position(function).signature_offset.is_some() {
                        continue;
                    }
                    let declaration = &ir.functions[function as usize];
                    Some((
                        declaration.name.clone(),
                        crate::ir_emit::function_descriptor(ir, override_results, function),
                    ))
                } else {
                    crate::ir_emit::declared_property_accessor_signature(
                        ir,
                        class,
                        property,
                        side,
                        override_results,
                    )
                    .map(|signature| (signature.name, signature.descriptor))
                };
                let Some(signature) = signature else {
                    continue;
                };
                groups.entry(signature).or_default().push(
                    MemberMethodDeclaration::PropertyAccessor {
                        offset,
                        function,
                        property: PropertyAccessorDeclaration::Member(property_index),
                        setter,
                    },
                );
            }
        }
        if let Some(properties) = ir.member_ext_props.get(&class.fq_name) {
            for (property_index, property) in properties.iter().enumerate() {
                for (setter, function, span) in [
                    (
                        false,
                        Some(property.getter),
                        property.getter_diagnostic_span,
                    ),
                    (true, property.setter, property.setter_diagnostic_span),
                ] {
                    let Some(function) = function else { continue };
                    if ir.function_position(function).signature_offset.is_some() {
                        continue;
                    }
                    let property_span =
                        source_clash_span(ir, property.diagnostic_span, property.declaration_span);
                    let Some(offset) = span.or(property_span).map(|span| span.lo) else {
                        continue;
                    };
                    let declaration = &ir.functions[function as usize];
                    let signature = (
                        declaration.name.clone(),
                        crate::ir_emit::function_descriptor(ir, override_results, function),
                    );
                    groups.entry(signature).or_default().push(
                        MemberMethodDeclaration::PropertyAccessor {
                            offset,
                            function: Some(function),
                            property: PropertyAccessorDeclaration::MemberExtension(property_index),
                            setter,
                        },
                    );
                }
            }
        }
        for property in ir.companion_blocks.properties_of(class.fq_name_id()) {
            for (setter, function, span) in [
                (false, property.getter, property.getter_diagnostic_span),
                (true, property.setter, property.setter_diagnostic_span),
            ] {
                let Some(function) = function else {
                    continue;
                };
                if ir.function_position(function).signature_offset.is_some() {
                    continue;
                }
                let property_span =
                    source_clash_span(ir, property.diagnostic_span, property.declaration_span);
                let Some(offset) = span.or(property_span).map(|span| span.lo) else {
                    continue;
                };
                let declaration = &ir.functions[function as usize];
                let signature = (
                    declaration.name.clone(),
                    crate::ir_emit::function_descriptor(ir, override_results, function),
                );
                groups.entry(signature).or_default().push(
                    MemberMethodDeclaration::PropertyAccessor {
                        offset,
                        function: Some(function),
                        property: PropertyAccessorDeclaration::CompanionBlock(
                            property.source_order,
                        ),
                        setter,
                    },
                );
            }
        }
        for (&(owner, source_order), &marker) in &ir.property_annotation_markers {
            if owner != class.fq_name_id() {
                continue;
            }
            let class_offset = class_clash_span(ir, class_id as u32)
                .expect("a source class with an annotation marker retains its diagnostic span")
                .lo;
            let function = &ir.functions[marker as usize];
            let descriptor = crate::ir_emit::function_descriptor(ir, override_results, marker);
            groups
                .entry((function.name.clone(), descriptor))
                .or_default()
                .push(MemberMethodDeclaration::PropertyAnnotationMarker {
                    offset: class_offset,
                    function: marker,
                    source_order,
                });
        }
        let mut groups = groups
            .into_iter()
            .filter(|(_, declarations)| declarations.len() >= 2)
            .collect::<Vec<_>>();
        groups.sort_by(|(left_signature, left), (right_signature, right)| {
            property_marker_diagnostics::member_method_group_source_order(ir, class, left)
                .cmp(
                    &property_marker_diagnostics::member_method_group_source_order(
                        ir, class, right,
                    ),
                )
                .then_with(|| left_signature.cmp(right_signature))
        });
        let mut reported_marker_header = false;
        let mut reported_delegate_header = false;
        for ((name, descriptor), declarations) in groups {
            let includes_marker = declarations.iter().any(|declaration| {
                matches!(
                    declaration,
                    MemberMethodDeclaration::PropertyAnnotationMarker { .. }
                )
            });
            let includes_generated_data_member = declarations.iter().any(|declaration| {
                matches!(
                    declaration,
                    MemberMethodDeclaration::GeneratedDataMember { .. }
                )
            });
            let includes_generated_method = declarations.iter().any(|declaration| {
                matches!(declaration, MemberMethodDeclaration::GeneratedMethod { .. })
            });
            let includes_delegate = declarations.iter().any(|declaration| {
                matches!(declaration, MemberMethodDeclaration::InPlaceDelegate { .. })
            });
            let includes_delegation_forwarder =
                declarations.iter().any(|declaration| match declaration {
                    MemberMethodDeclaration::DelegationForwarder { .. } => true,
                    MemberMethodDeclaration::PropertyAccessor {
                        function: Some(function),
                        ..
                    } => ir.interface_delegation_forwarders.contains(function),
                    _ => false,
                });
            let includes_companion_bridge = declarations.iter().any(|declaration| {
                matches!(
                    declaration,
                    MemberMethodDeclaration::CompanionBridge { .. }
                        | MemberMethodDeclaration::CompanionAccessorBridge { .. }
                )
            });
            let declarations_are_renderable = declarations.iter().all(|&declaration| {
                member_method_declaration_is_renderable(ir, class, declaration)
            });
            let message = if !includes_generated_method
                && declarations_are_renderable
                && (includes_marker
                    || includes_generated_data_member
                    || includes_delegate
                    || includes_delegation_forwarder
                    || includes_companion_bridge)
            {
                let owner = class.fq_name.render().replace(['/', '$'], ".");
                let mut listed = declarations.clone();
                // kotlinc lists a companion bridge and the members it clashes with in source order.
                if includes_companion_bridge {
                    listed.sort_by_key(|declaration| declaration.offset());
                }
                let kind_order = |declaration: &MemberMethodDeclaration| match declaration {
                    MemberMethodDeclaration::GeneratedDataMember { .. } => 0,
                    MemberMethodDeclaration::GeneratedMethod { .. } => 0,
                    MemberMethodDeclaration::InPlaceDelegate { .. } => 0,
                    MemberMethodDeclaration::DelegationForwarder { .. } => 1,
                    MemberMethodDeclaration::PropertyAccessor {
                        property: PropertyAccessorDeclaration::MemberExtension(_),
                        ..
                    } => 2,
                    MemberMethodDeclaration::PropertyAccessor { .. } => 0,
                    MemberMethodDeclaration::PropertyAnnotationMarker { .. } => 1,
                    MemberMethodDeclaration::Source { .. }
                    | MemberMethodDeclaration::CompanionBridge { .. } => 2,
                    // kotlinc lists a default accessor's bridge after the members it clashes with.
                    MemberMethodDeclaration::CompanionAccessorBridge { .. } => 3,
                };
                listed.sort_by_key(kind_order);
                let type_context = listed
                    .iter()
                    .flat_map(|declaration| {
                        property_marker_diagnostics::declaration_types(ir, class, *declaration)
                    })
                    .collect::<Vec<_>>();
                property_marker_diagnostics::order_marker_sources(ir, &mut listed);
                let listed = listed
                    .into_iter()
                    .map(|declaration| {
                        render_member_method_declaration(
                            ir,
                            class,
                            declaration,
                            &name,
                            &owner,
                            &type_context,
                        )
                    })
                    .collect::<Vec<_>>();
                clash_message(&name, &descriptor, &listed)
            } else {
                format!(
                    "Platform declaration clash: The following declarations have the same JVM signature ({name}{descriptor}):"
                )
            };
            for declaration in declarations {
                // A class header carries one report for its delegates and one for its markers.
                match declaration {
                    MemberMethodDeclaration::InPlaceDelegate { .. } => {
                        if reported_delegate_header {
                            continue;
                        }
                        reported_delegate_header = true;
                    }
                    MemberMethodDeclaration::PropertyAnnotationMarker { .. } => {
                        if reported_marker_header {
                            continue;
                        }
                        reported_marker_header = true;
                    }
                    _ => {}
                }
                clashes.push((declaration.offset(), message.clone()));
            }
        }
    }
    clashes.sort_by_key(|(offset, _)| *offset);
    let found = !clashes.is_empty();
    for (offset, message) in clashes {
        report_clash(log, Span::new(offset, offset), message);
    }
    found
}

fn member_method_declaration_is_renderable(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    declaration: MemberMethodDeclaration,
) -> bool {
    let function = match declaration {
        MemberMethodDeclaration::Source { function, .. }
        | MemberMethodDeclaration::CompanionBridge { function, .. }
        | MemberMethodDeclaration::GeneratedDataMember { function, .. }
        | MemberMethodDeclaration::DelegationForwarder { function, .. } => Some(function),
        MemberMethodDeclaration::InPlaceDelegate { function, .. } => {
            return determined_function_signature(&ir.functions[function as usize]).is_ok();
        }
        MemberMethodDeclaration::PropertyAccessor {
            function: Some(function),
            property: PropertyAccessorDeclaration::Member(_),
            ..
        } => Some(function),
        MemberMethodDeclaration::PropertyAccessor {
            function: None,
            property: PropertyAccessorDeclaration::Member(index),
            ..
        } => {
            let Some(property) = class.properties.get(index) else {
                return false;
            };
            return ensure_determined_type(property.ty).is_ok()
                && property
                    .context_params
                    .iter()
                    .all(|(_, _, ty)| ensure_determined_type(*ty).is_ok());
        }
        MemberMethodDeclaration::PropertyAccessor {
            function,
            property:
                PropertyAccessorDeclaration::MemberExtension(_)
                | PropertyAccessorDeclaration::CompanionBlock(_),
            ..
        } => {
            let Some(function) = function else {
                return false;
            };
            Some(function)
        }
        MemberMethodDeclaration::CompanionAccessorBridge {
            companion,
            property,
            ..
        } => {
            let Some(property) = ir.classes[companion].properties.get(property) else {
                return false;
            };
            return ensure_determined_type(property.ty).is_ok()
                && property
                    .context_params
                    .iter()
                    .all(|(_, _, ty)| ensure_determined_type(*ty).is_ok());
        }
        MemberMethodDeclaration::PropertyAnnotationMarker { .. } => return true,
        MemberMethodDeclaration::GeneratedMethod { .. } => return false,
    };
    let function = function.expect("renderable source declaration has a function identity");
    let parameters = semantic_function_parameters(ir, function);
    let Some(identities) = ir.function_parameter_identities(function) else {
        return false;
    };
    identities.len() == parameters.len()
        && identities.iter().all(|identity| match identity.role {
            krusty::ir::IrParameterRole::ContextValue | krusty::ir::IrParameterRole::Value => {
                identity.source_name.is_some()
            }
            krusty::ir::IrParameterRole::AnonymousContextParameter { .. }
            | krusty::ir::IrParameterRole::ContextReceiver { .. }
            | krusty::ir::IrParameterRole::ExtensionReceiver
            | krusty::ir::IrParameterRole::PropertySetterValue
            | krusty::ir::IrParameterRole::Generated(
                krusty::ir::IrGeneratedParameterRole::InterfaceDelegationValue { .. },
            ) => true,
            _ => false,
        })
        && ir.signatures.get(&function).is_none_or(|signature| {
            signature.type_params.iter().all(|parameter| {
                parameter
                    .bounds
                    .iter()
                    .all(|(bound, _)| ensure_determined_type(*bound).is_ok())
            })
        })
}

fn render_member_method_declaration(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    declaration: MemberMethodDeclaration,
    name: &str,
    owner: &str,
    type_context: &[krusty::types::Ty],
) -> String {
    let (function, parameters) = match declaration {
        MemberMethodDeclaration::Source { function, .. }
        | MemberMethodDeclaration::CompanionBridge { function, .. } => {
            return render_source_member_method(ir, function, name, owner, type_context);
        }
        MemberMethodDeclaration::GeneratedDataMember { function, .. } => {
            return render_source_member_method(ir, function, name, owner, type_context);
        }
        MemberMethodDeclaration::InPlaceDelegate { function, .. } => {
            return render_generated_member_delegate(
                &ir.functions[function as usize],
                class.fq_name,
            )
            .expect("a renderable in-place delegate has determined JVM types");
        }
        MemberMethodDeclaration::GeneratedMethod { .. } => {
            unreachable!("generated methods use the generic platform-clash diagnostic")
        }
        MemberMethodDeclaration::CompanionAccessorBridge {
            companion,
            property,
            setter,
            ..
        } => {
            return render_property_accessor_declaration(
                ir,
                &ir.classes[companion].properties[property],
                PropertyAccessorRendering {
                    function: None,
                    name: Some(name),
                    setter,
                },
                owner,
                type_context,
            );
        }
        MemberMethodDeclaration::DelegationForwarder { function, .. } => {
            return render_source_member_method(ir, function, name, owner, type_context);
        }
        MemberMethodDeclaration::PropertyAccessor {
            function,
            property,
            setter,
            ..
        } => {
            return match property {
                PropertyAccessorDeclaration::Member(property) => {
                    render_property_accessor_declaration(
                        ir,
                        &class.properties[property],
                        PropertyAccessorRendering {
                            function,
                            name: None,
                            setter,
                        },
                        owner,
                        type_context,
                    )
                }
                PropertyAccessorDeclaration::MemberExtension(property) => {
                    let property = &ir.member_ext_props[&class.fq_name][property];
                    let callable = if setter {
                        format!("<set-{}>", property.name)
                    } else {
                        format!("<get-{}>", property.name)
                    };
                    render_source_member_method(
                        ir,
                        function.expect("a source member-extension accessor has a function"),
                        &callable,
                        owner,
                        type_context,
                    )
                }
                PropertyAccessorDeclaration::CompanionBlock(source_order) => {
                    let property = ir
                        .companion_blocks
                        .properties_of(class.fq_name_id())
                        .find(|property| property.source_order == source_order)
                        .expect("a recorded companion-block accessor retains its property");
                    let callable = if setter {
                        format!("<set-{}>", property.name)
                    } else {
                        format!("<get-{}>", property.name)
                    };
                    render_source_member_method(
                        ir,
                        function.expect("a source companion-block accessor has a function"),
                        &callable,
                        owner,
                        type_context,
                    )
                }
            };
        }
        MemberMethodDeclaration::PropertyAnnotationMarker { function, .. } => (
            function,
            property_marker_diagnostics::marker_parameters(ir, function),
        ),
    };
    let identities = ir
        .function_parameter_identities(function)
        .unwrap_or_default();
    assert_eq!(
        identities.len(),
        parameters.len(),
        "a colliding method retains one identity per semantic parameter"
    );
    let physical = &ir.functions[function as usize].params;
    let marker_names =
        crate::parameter_names::property_annotation_marker_locals(ir, function, physical)
            .expect("a property annotation marker retains its parameter identities");
    let mut rendered = format!("fun {}(", rendered_callable_name(name));
    for (index, ty) in parameters.into_iter().enumerate() {
        if index > 0 {
            rendered.push_str(", ");
        }
        let parameter = marker_names[index]
            .as_deref()
            .expect("a marker parameter has a diagnostic spelling");
        rendered.push_str(&rendered_callable_name(parameter));
        rendered.push_str(": ");
        rendered.push_str(
            &source_member_type_name_in(ty, type_context)
                .expect("a reported member clash has determined source types"),
        );
    }
    rendered.push_str("): ");
    let ret = ir
        .vc_declared_sigs
        .get(&function)
        .map(|(_, _, ret)| *ret)
        .unwrap_or(ir.functions[function as usize].ret);
    rendered.push_str(
        &source_member_type_name_in(ret, type_context)
            .expect("a reported member clash has a determined return type"),
    );
    rendered.push_str(" defined in ");
    rendered.push_str(owner);
    rendered
}

/// How a property accessor is named in a clash listing: by its function when source wrote one,
/// else as `<get-x>`/`<set-x>`, or by `name` for the static bridge that calls it.
struct PropertyAccessorRendering<'a> {
    function: Option<FunId>,
    name: Option<&'a str>,
    setter: bool,
}

fn render_property_accessor_declaration(
    ir: &IrFile,
    property: &krusty::ir::IrProperty,
    PropertyAccessorRendering {
        function,
        name,
        setter,
    }: PropertyAccessorRendering<'_>,
    owner: &str,
    type_context: &[krusty::types::Ty],
) -> String {
    let callable = match name {
        Some(name) => name.to_string(),
        None if setter => format!("<set-{}>", property.name),
        None => format!("<get-{}>", property.name),
    };
    if let Some(function) = function {
        return render_source_member_method(ir, function, &callable, owner, type_context);
    }
    let mut parameters = property
        .context_params
        .iter()
        .map(|(name, kind, ty)| {
            let name = match kind {
                krusty::types::ContextParameterKind::Named => name.as_str(),
                krusty::types::ContextParameterKind::Anonymous => "_",
                krusty::types::ContextParameterKind::LegacyReceiver => "_",
                krusty::types::ContextParameterKind::None => {
                    panic!("a property context parameter retains its semantic role")
                }
            };
            format!(
                "{}: {}",
                rendered_callable_name(name),
                source_member_type_name_in(*ty, type_context)
                    .expect("a reported property-accessor clash has determined source types")
            )
        })
        .collect::<Vec<_>>();
    if setter {
        parameters.push(format!(
            "{}: {}",
            rendered_callable_name("<set-?>"),
            source_member_type_name_in(property.ty, type_context)
                .expect("a reported property-accessor clash has a determined property type")
        ));
    }
    let ret = if setter {
        krusty::types::Ty::Unit
    } else {
        property.ty
    };
    format!(
        "fun {}({}): {} defined in {owner}",
        rendered_callable_name(&callable),
        parameters.join(", "),
        source_member_type_name_in(ret, type_context)
            .expect("a reported property-accessor clash has a determined return type")
    )
}

fn render_source_member_method(
    ir: &IrFile,
    function: FunId,
    name: &str,
    owner: &str,
    type_context: &[krusty::types::Ty],
) -> String {
    let parameters = semantic_function_parameters(ir, function);
    let defaults = ir.declared_param_defaults(function);
    let identities = ir
        .function_parameter_identities(function)
        .unwrap_or_default();
    assert_eq!(
        identities.len(),
        parameters.len(),
        "a colliding source method retains one identity per semantic parameter"
    );
    let mut contexts = Vec::new();
    let mut receiver = None;
    let mut values = Vec::new();
    let mut value_index = 0;
    for (identity, &ty) in identities.iter().zip(parameters) {
        let ty = source_member_type_name_in(ty, type_context)
            .expect("a reported member clash has determined source types");
        match identity.role {
            krusty::ir::IrParameterRole::ContextValue => {
                let name = identity
                    .source_name
                    .as_deref()
                    .expect("a named context parameter retains its source spelling");
                contexts.push(format!("{}: {ty}", rendered_callable_name(name)));
            }
            krusty::ir::IrParameterRole::AnonymousContextParameter { .. } => {
                contexts.push(format!("_: {ty}"));
            }
            krusty::ir::IrParameterRole::ContextReceiver { .. } => contexts.push(ty),
            krusty::ir::IrParameterRole::ExtensionReceiver => {
                assert!(
                    receiver.replace(ty).is_none(),
                    "a function has one extension receiver"
                );
            }
            krusty::ir::IrParameterRole::Value => {
                let name = identity
                    .source_name
                    .as_deref()
                    .expect("a source value parameter retains its source spelling");
                let mut value = format!("{}: {ty}", rendered_callable_name(name));
                if defaults
                    .and_then(|defaults| defaults.get(value_index))
                    .is_some_and(Option::is_some)
                {
                    value.push_str(" = ...");
                }
                values.push(value);
                value_index += 1;
            }
            krusty::ir::IrParameterRole::PropertySetterValue => {
                values.push(format!("{}: {ty}", rendered_callable_name("<set-?>")));
                value_index += 1;
            }
            krusty::ir::IrParameterRole::Generated(
                krusty::ir::IrGeneratedParameterRole::InterfaceDelegationValue { .. },
            ) => {
                let name = crate::parameter_names::local_variable(
                    identity,
                    &ir.functions[function as usize].name,
                )
                .expect("an interface-delegation parameter has a JVM diagnostic spelling");
                values.push(format!("{}: {ty}", rendered_callable_name(&name)));
                value_index += 1;
            }
            role => panic!("a source member clash contains non-source parameter role {role:?}"),
        }
    }
    let mut rendered = String::new();
    if !contexts.is_empty() {
        rendered.push_str("context(");
        rendered.push_str(&contexts.join(", "));
        rendered.push_str(") ");
    }
    rendered.push_str("fun ");
    let trailing_bounds = ir
        .signatures
        .get(&function)
        .map_or_else(Vec::new, |signature| {
            render_member_type_parameters(&mut rendered, &signature.type_params, type_context)
        });
    if let Some(receiver) = receiver {
        rendered.push_str(&receiver);
        rendered.push('.');
    }
    rendered.push_str(&rendered_callable_name(name));
    rendered.push('(');
    rendered.push_str(&values.join(", "));
    rendered.push_str("): ");
    let ret = ir
        .vc_declared_sigs
        .get(&function)
        .map(|(_, _, ret)| *ret)
        .or_else(|| {
            ir.signatures
                .get(&function)
                .and_then(|signature| signature.ret)
        })
        .unwrap_or(ir.functions[function as usize].ret);
    rendered.push_str(
        &source_member_type_name_in(ret, type_context)
            .expect("a reported member clash has a determined return type"),
    );
    render_member_where_clause(&mut rendered, &trailing_bounds, type_context);
    rendered.push_str(" defined in ");
    rendered.push_str(owner);
    rendered
}

fn render_member_type_parameters<'a>(
    rendered: &mut String,
    parameters: &'a [krusty::ir::IrTypeParameter],
    type_context: &[krusty::types::Ty],
) -> Vec<(&'a str, krusty::types::Ty)> {
    if parameters.is_empty() {
        return Vec::new();
    }
    let mut trailing_bounds = Vec::new();
    rendered.push('<');
    for (index, parameter) in parameters.iter().enumerate() {
        if index > 0 {
            rendered.push_str(", ");
        }
        rendered.push_str(&rendered_callable_name(&parameter.name));
        let bounds = parameter
            .bounds
            .iter()
            .map(|(bound, _)| *bound)
            .filter(|bound| !is_default_bound(*bound))
            .collect::<Vec<_>>();
        if let Some((&first, remaining)) = bounds.split_first() {
            rendered.push_str(" : ");
            rendered.push_str(
                &source_member_type_name_in(first, type_context)
                    .expect("a reported member clash has determined type-parameter bounds"),
            );
            for &bound in remaining {
                trailing_bounds.push((parameter.name.as_str(), bound));
            }
        }
    }
    rendered.push_str("> ");
    trailing_bounds
}

fn render_member_where_clause(
    rendered: &mut String,
    trailing_bounds: &[(&str, krusty::types::Ty)],
    type_context: &[krusty::types::Ty],
) {
    if trailing_bounds.is_empty() {
        return;
    }
    rendered.push_str(" where ");
    for (index, (parameter, bound)) in trailing_bounds.iter().enumerate() {
        if index > 0 {
            rendered.push_str(", ");
        }
        rendered.push_str(&rendered_callable_name(parameter));
        rendered.push_str(" : ");
        rendered.push_str(
            &source_member_type_name_in(*bound, type_context)
                .expect("a reported member clash has determined type-parameter bounds"),
        );
    }
}

fn source_member_type_name_in(
    ty: krusty::types::Ty,
    type_context: &[krusty::types::Ty],
) -> Result<String, UndeterminedDiagnosticType> {
    ensure_determined_type(ty)?;
    Ok(
        ty.source_name_with_type_parameter_in(type_context, &|name| {
            rendered_callable_name(krusty::types::type_parameter_source_name(name))
        }),
    )
}

fn semantic_function_parameters(ir: &IrFile, function: FunId) -> &[krusty::types::Ty] {
    ir.vc_declared_sigs
        .get(&function)
        .map(|(_, parameters, _)| parameters.as_slice())
        .or_else(|| {
            ir.signatures
                .get(&function)
                .map(|signature| signature.params.as_slice())
        })
        .unwrap_or(&ir.functions[function as usize].params)
}

fn constructor_version_clash_diagnostic(
    class: &krusty::ir::IrClass,
    primary: Span,
    clash: crate::ir_emit::jvm_overloads::ConstructorVersionClash,
) -> (Vec<Span>, String) {
    use crate::ir_emit::jvm_overloads::{ConstructorSlotKind, ConstructorSlotOwner};

    let owner = class.fq_name().replace('/', ".");
    let short_name = owner.rsplit(['.', '$']).next().unwrap_or(&owner);
    let params = &class.ctor_args[class.constructor_prefix_count as usize..];
    let mut spans = Vec::new();
    let mut declarations = Vec::new();
    for slot in clash.slots {
        let versioned = slot.kind == ConstructorSlotKind::Versioned;
        let renders_defaults = slot.kind != ConstructorSlotKind::JvmOverload;
        match slot.owner {
            ConstructorSlotOwner::Primary => {
                let parameters = slot.kept.iter().map(|&index| {
                    let argument = &params[index];
                    (
                        argument.name.as_deref().unwrap_or("_"),
                        argument.declared_ty.unwrap_or(argument.ty),
                        renders_defaults && argument.has_default,
                    )
                });
                spans.push(primary);
                declarations.push((
                    !versioned,
                    render_constructor(short_name, &owner, parameters),
                ));
            }
            ConstructorSlotOwner::Secondary(ordinal) => {
                let constructor = &class.secondary_ctors[ordinal];
                let parameters = slot.kept.iter().map(|&index| {
                    let (name, ty) = &constructor.named_params[index];
                    let default = renders_defaults
                        && constructor.defaults.get(index).is_some_and(Option::is_some);
                    (name.as_str(), *ty, default)
                });
                spans.extend(constructor.lines.signature_span);
                declarations.push((
                    !versioned,
                    render_constructor(short_name, &owner, parameters),
                ));
            }
        }
    }
    if spans.is_empty() {
        spans.push(primary);
    }
    declarations.sort();
    let declarations = declarations
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>();
    (
        spans,
        clash_message("<init>", &clash.descriptor, &declarations),
    )
}

fn render_constructor<'a>(
    name: &str,
    owner: &str,
    parameters: impl IntoIterator<Item = (&'a str, krusty::types::Ty, bool)>,
) -> String {
    let parameters = parameters
        .into_iter()
        .map(|(name, ty, default)| {
            let name = rendered_callable_name(name);
            let ty = ty.source_name();
            let default = if default { " = ..." } else { "" };
            format!("{name}: {ty}{default}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("constructor {name}({parameters}) defined in {owner}")
}

fn reject_duplicate_constructors(ir: &IrFile, class: &krusty::ir::IrClass) -> Result<(), String> {
    let mut descriptors = krusty::fx_hash::HashSet::default();
    if class.has_primary_ctor {
        descriptors.insert(krusty::jvm::names::method_descriptor(
            &crate::ir_emit::class_ctor_jvm_tys(ir, class),
            krusty::types::Ty::Unit,
        ));
    }
    for constructor in &class.secondary_ctors {
        let parameters = crate::ir_emit::secondary_prefix_jvm_tys(ir, class, constructor)
            .into_iter()
            .chain(crate::ir_emit::jvm_tys(&constructor.params))
            .collect::<Vec<_>>();
        let descriptor =
            krusty::jvm::names::method_descriptor(&parameters, krusty::types::Ty::Unit);
        if !descriptors.insert(descriptor.clone()) {
            return Err(format!(
                "Platform declaration clash: '{}' contains duplicate JVM constructor <init>{descriptor}",
                class.fq_name
            ));
        }
    }
    Ok(())
}

/// Whether the exact declaration-clash inventory above already owns this method identity.
///
/// Compiler passes may append representation-only helpers to `class.methods` without a source
/// signature. Those still need the conservative duplicate-method fallback. Source functions,
/// property accessors, annotation markers, generated data-class declarations, and recorded
/// in-place delegate methods all have a semantic declaration shape and must not also produce that
/// fallback's generic diagnostic.
fn member_method_is_inventoried(
    ir: &IrFile,
    class_id: krusty::ir::ClassId,
    class: &krusty::ir::IrClass,
    function: FunId,
) -> bool {
    ir.function_position(function).signature_offset.is_some()
        || (ir.is_data_class_member(class.fq_name_id(), function)
            && ir.class_diagnostic_span(class_id).is_some())
        || ir.is_jvm_delegate_method(function)
        || class.properties.iter().any(|property| {
            (property.getter == Some(function)
                && property
                    .getter_diagnostic_span
                    .or(property.diagnostic_span)
                    .is_some())
                || (property.setter == Some(function)
                    && property
                        .setter_diagnostic_span
                        .or(property.diagnostic_span)
                        .is_some())
        })
        || ir
            .member_ext_props
            .get(&class.fq_name)
            .is_some_and(|properties| {
                properties.iter().any(|property| {
                    (property.getter == function
                        && property
                            .getter_diagnostic_span
                            .or(property.diagnostic_span)
                            .is_some())
                        || (property.setter == Some(function)
                            && property
                                .setter_diagnostic_span
                                .or(property.diagnostic_span)
                                .is_some())
                })
            })
        || ir
            .companion_blocks
            .properties_of(class.fq_name_id())
            .any(|property| {
                (property.getter == Some(function)
                    && property
                        .getter_diagnostic_span
                        .or(property.diagnostic_span)
                        .is_some())
                    || (property.setter == Some(function)
                        && property
                            .setter_diagnostic_span
                            .or(property.diagnostic_span)
                            .is_some())
            })
        || ir
            .property_annotation_markers
            .iter()
            .any(|(&(owner, _), &marker)| owner == class.fq_name_id() && marker == function)
}

/// Record that two declarations of one class or file share a JVM signature, as the platform
/// declaration clash text `message`. The `conflicting_jvm_declarations` check reports it.
fn report_clash(log: &mut Vec<DeclarationClash>, span: Span, message: String) {
    log.push(DeclarationClash { span, message });
}

fn clash_message(name: &str, descriptor: &str, declarations: &[String]) -> String {
    let mut message = format!(
        "Platform declaration clash: The following declarations have the same JVM signature ({name}{descriptor}):"
    );
    for declaration in declarations {
        message.push('\n');
        message.push_str("    ");
        message.push_str(declaration);
    }
    message
}

fn render_generated_member_delegate(
    function: &krusty::ir::IrFunction,
    owner: krusty::types::TypeName,
) -> Result<String, UndeterminedDiagnosticType> {
    render_physical_function(
        function,
        (0..function.params.len()).map(|_| "<this>"),
        &owner.render().replace(['/', '$'], "."),
    )
}

fn render_physical_function<'a>(
    function: &krusty::ir::IrFunction,
    parameter_names: impl IntoIterator<Item = &'a str>,
    owner: &str,
) -> Result<String, UndeterminedDiagnosticType> {
    determined_function_signature(function)?;
    let names = parameter_names.into_iter().collect::<Vec<_>>();
    if names.len() != function.params.len() {
        return Err(UndeterminedDiagnosticType::InvalidContextParameterCount);
    }
    let mut rendered = format!("fun {}(", rendered_callable_name(&function.name));
    for (index, (name, ty)) in names.into_iter().zip(&function.params).enumerate() {
        if index > 0 {
            rendered.push_str(", ");
        }
        rendered.push_str(&rendered_callable_name(name));
        rendered.push_str(": ");
        rendered.push_str(&source_type_name(*ty)?);
    }
    rendered.push_str("): ");
    rendered.push_str(&source_type_name(function.ret)?);
    rendered.push_str(" defined in ");
    rendered.push_str(owner);
    Ok(rendered)
}

fn rendered_callable_name(name: &str) -> String {
    let mut characters = name.chars();
    let ordinary = characters
        .next()
        .is_some_and(krusty::names::is_identifier_start)
        && characters.all(krusty::names::is_identifier_continue)
        && name != "_"
        && !matches!(
            name,
            "as" | "break"
                | "class"
                | "continue"
                | "do"
                | "else"
                | "false"
                | "for"
                | "fun"
                | "if"
                | "in"
                | "interface"
                | "is"
                | "null"
                | "object"
                | "package"
                | "return"
                | "super"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "typealias"
                | "typeof"
                | "val"
                | "var"
                | "when"
                | "while"
        );
    if ordinary {
        name.to_string()
    } else {
        format!("`{name}`")
    }
}

fn is_default_bound(bound: krusty::types::Ty) -> bool {
    matches!(bound.kind(), krusty::types::TyKind::Nullable(inner)
        if matches!(inner.kind(), krusty::types::TyKind::Obj(name, arguments)
            if arguments.is_empty() && name == krusty::types::wk::any()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UndeterminedDiagnosticType {
    Error,
    Pending,
    InvalidContextParameterCount,
}

fn undetermined_type_message(kind: UndeterminedDiagnosticType) -> String {
    match kind {
        UndeterminedDiagnosticType::Error => {
            "internal error: package function platform-clash diagnostic contains an error type"
                .to_string()
        }
        UndeterminedDiagnosticType::Pending => {
            "internal error: package function platform-clash diagnostic contains a pending type"
                .to_string()
        }
        UndeterminedDiagnosticType::InvalidContextParameterCount => {
            "internal error: package function platform-clash diagnostic has an invalid context-parameter count"
                .to_string()
        }
    }
}

fn determined_function_signature(
    function: &krusty::ir::IrFunction,
) -> Result<(), UndeterminedDiagnosticType> {
    for &parameter in &function.params {
        ensure_determined_type(parameter)?;
    }
    ensure_determined_type(function.ret)?;
    Ok(())
}

fn source_type_name(ty: krusty::types::Ty) -> Result<String, UndeterminedDiagnosticType> {
    ensure_determined_type(ty)?;
    Ok(ty.source_name())
}

fn ensure_determined_type(ty: krusty::types::Ty) -> Result<(), UndeterminedDiagnosticType> {
    match ty.kind() {
        TyKind::Error => Err(UndeterminedDiagnosticType::Error),
        TyKind::Pending | TyKind::Var(..) => Err(UndeterminedDiagnosticType::Pending),
        TyKind::Obj(_, arguments) => {
            for &argument in arguments {
                ensure_determined_type(argument)?;
            }
            Ok(())
        }
        TyKind::Fun(signature) => {
            for &parameter in &signature.params {
                ensure_determined_type(parameter)?;
            }
            ensure_determined_type(signature.ret)
        }
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::TyParam(_, inner) => ensure_determined_type(inner),
        TyKind::Intersection(parts) => {
            for &part in parts {
                ensure_determined_type(part)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn qualified_type_name(ty: krusty::types::Ty) -> Result<String, UndeterminedDiagnosticType> {
    Ok(match ty.kind() {
        TyKind::INT => "kotlin.Int".to_string(),
        TyKind::BYTE => "kotlin.Byte".to_string(),
        TyKind::SHORT => "kotlin.Short".to_string(),
        TyKind::LONG => "kotlin.Long".to_string(),
        TyKind::FLOAT => "kotlin.Float".to_string(),
        TyKind::DOUBLE => "kotlin.Double".to_string(),
        TyKind::BOOLEAN => "kotlin.Boolean".to_string(),
        TyKind::CHAR => "kotlin.Char".to_string(),
        TyKind::UBYTE => "kotlin.UByte".to_string(),
        TyKind::USHORT => "kotlin.UShort".to_string(),
        TyKind::UINT => "kotlin.UInt".to_string(),
        TyKind::ULONG => "kotlin.ULong".to_string(),
        TyKind::STRING => "kotlin.String".to_string(),
        TyKind::Unit => "kotlin.Unit".to_string(),
        TyKind::Nothing => "kotlin.Nothing".to_string(),
        TyKind::Null => "null".to_string(),
        TyKind::Obj(name, arguments) => {
            let base = name.render().replace(['/', '$'], ".");
            if arguments.is_empty() || ty.is_raw_application() {
                base
            } else {
                let arguments = arguments
                    .iter()
                    .map(|argument| qualified_type_name(*argument))
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", ");
                format!("{base}<{arguments}>")
            }
        }
        TyKind::Nullable(inner) => {
            let rendered = qualified_type_name(inner)?;
            if inner.is_fun() {
                format!("({rendered})?")
            } else {
                format!("{rendered}?")
            }
        }
        TyKind::PlatformNullable(inner) => format!("{}!", qualified_type_name(inner)?),
        TyKind::MutabilityFlexible(inner) => qualified_type_name(inner)?,
        TyKind::DefinitelyNotNull(inner) => {
            format!("{} & Any", qualified_type_name(inner)?)
        }
        TyKind::Intersection(parts) => parts
            .iter()
            .map(|part| qualified_type_name(*part))
            .collect::<Result<Vec<_>, _>>()?
            .join(" & "),
        TyKind::TyParam(name, _) => {
            krusty::types::type_parameter_source_name(name.as_str()).to_string()
        }
        TyKind::Fun(signature) => {
            let parameters = signature
                .params
                .iter()
                .map(|parameter| qualified_type_name(*parameter))
                .collect::<Result<Vec<_>, _>>()?
                .join(", ");
            let suspend = if signature.suspend { "suspend " } else { "" };
            format!(
                "{suspend}({parameters}) -> {}",
                qualified_type_name(signature.ret)?
            )
        }
        TyKind::InProjection(inner) => format!("in {}", qualified_type_name(inner)?),
        TyKind::OutProjection(inner) => format!("out {}", qualified_type_name(inner)?),
        TyKind::StarProjection(_) => "*".to_string(),
        TyKind::RawProjection(inner) => qualified_type_name(inner)?,
        TyKind::Error => return Err(UndeterminedDiagnosticType::Error),
        TyKind::Pending | TyKind::Var(..) | TyKind::Captured(..) => {
            return Err(UndeterminedDiagnosticType::Pending);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member_function(owner: krusty::types::TypeName, name: &str) -> krusty::ir::IrFunction {
        krusty::ir::IrFunction {
            name: name.to_string(),
            params: Vec::new(),
            ret: krusty::types::Ty::Int,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        }
    }

    fn platform_clash_rows(
        ir: &IrFile,
        override_results: &crate::override_results::OverrideResults,
    ) -> Vec<(Span, String)> {
        let mut log = Vec::new();
        assert!(report_platform_declaration_clashes(
            ir,
            override_results,
            &mut log,
        ));
        log.into_iter()
            .map(|clash| (clash.span, clash.message))
            .collect()
    }

    #[test]
    fn uninventoried_generated_method_still_clashes_with_source_method() {
        let mut ir = IrFile::default();
        let owner = krusty::types::type_name("fixtures/Owner");
        let source = ir.add_fun(member_function(owner, "getValue"));
        let generated_accessor = ir.add_fun(member_function(owner, "getValue"));
        ir.function_position_mut(source).signature_offset = Some(11);

        let mut class = krusty::ir::IrClass::synthetic(owner);
        class.methods = vec![source, generated_accessor];
        let class_id = ir.add_class(class);

        assert!(member_method_is_inventoried(
            &ir,
            class_id,
            &ir.classes[class_id as usize],
            source,
        ));
        assert!(!member_method_is_inventoried(
            &ir,
            class_id,
            &ir.classes[class_id as usize],
            generated_accessor,
        ));
        let message = "Platform declaration clash: The following declarations have the same JVM signature (getValue()I):";
        assert_eq!(
            platform_clash_rows(&ir, &crate::override_results::OverrideResults::default(),),
            vec![
                (Span::new(0, 0), message.to_string()),
                (Span::new(11, 11), message.to_string()),
            ],
        );
    }

    #[test]
    fn uninventoried_accessor_compares_boxed_override_descriptor() {
        let mut ir = IrFile::default();
        let owner = krusty::types::type_name("fixtures/Owner");
        let boxed_override = ir.add_fun(member_function(owner, "getValue"));
        let mut generated = member_function(owner, "getValue");
        generated.ret = krusty::types::Ty::nullable(krusty::types::Ty::Int);
        let generated_accessor = ir.add_fun(generated);
        ir.function_position_mut(boxed_override).signature_offset = Some(11);

        let mut class = krusty::ir::IrClass::synthetic(owner);
        class.methods = vec![boxed_override, generated_accessor];
        class.sam_wrapper = Some(krusty::ir::IrSamWrapperClass {
            interface: krusty::types::type_name("fixtures/GenericGetter"),
            method: boxed_override,
            boxes_primitive_result: true,
            suspend_arity: None,
            public_inline: false,
            function_adapter: false,
        });
        ir.add_class(class);

        let override_results = crate::override_results::box_scalar_override_results(
            &ir,
            &krusty::backend::CheckedBackendCallables::default(),
            &crate::property_realizations::PropertyRealizations::default(),
        )
        .expect("the generated SAM wrapper has a complete physical result plan");
        assert_eq!(
            crate::ir_emit::function_descriptor(&ir, &override_results, boxed_override),
            "()Ljava/lang/Integer;"
        );
        let message = "Platform declaration clash: The following declarations have the same JVM signature (getValue()Ljava/lang/Integer;):";
        assert_eq!(
            platform_clash_rows(&ir, &override_results),
            vec![
                (Span::new(0, 0), message.to_string()),
                (Span::new(11, 11), message.to_string()),
            ],
        );
    }

    #[test]
    fn delegation_forwarder_renders_provider_owned_parameter_ordinals() {
        let mut ir = IrFile::default();
        let owner = krusty::types::type_name("fixtures/Owner");
        let mut delegated = member_function(owner, "value");
        delegated.params = vec![krusty::types::Ty::Int];
        let bound = krusty::types::Ty::obj("kotlin/CharSequence");
        let parameter = krusty::types::Ty::ty_param("T value", bound);
        let comparable = krusty::types::Ty::obj_args("kotlin/Comparable", &[parameter]);
        delegated.ret = bound;
        let delegated = ir.add_fun(delegated);
        ir.facts_mut(delegated).params = Some(krusty::ir::FnParamInfo::identities(vec![
            krusty::ir::IrParameterIdentity::generated(
                krusty::ir::IrGeneratedParameterRole::InterfaceDelegationValue { ordinal: 0 },
                None,
            ),
        ]));
        ir.signatures.insert(
            delegated,
            krusty::ir::IrGenericSig {
                type_params: vec![krusty::ir::IrTypeParameter {
                    name: "T value".to_string(),
                    semantic_name: "T value".to_string(),
                    erased_upper_bound: krusty::ir::erased_upper_bound(&[
                        (bound, false),
                        (comparable, true),
                    ]),
                    bounds: vec![(bound, false), (comparable, true)],
                    variance: krusty::types::TypeVariance::Invariant,
                    reified: false,
                    captured_from_enclosing: false,
                }],
                params: vec![krusty::types::Ty::Int],
                ret: Some(parameter),
                supers: Vec::new(),
            },
        );

        let class = krusty::ir::IrClass::synthetic(owner);
        assert!(member_method_declaration_is_renderable(
            &ir,
            &class,
            MemberMethodDeclaration::DelegationForwarder {
                offset: 0,
                function: delegated,
            },
        ));
        assert_eq!(
            render_source_member_method(
                &ir,
                delegated,
                "value",
                "fixtures.Owner",
                &[krusty::types::Ty::Int, parameter, bound, comparable],
            ),
            "fun <`T value` : CharSequence> value(p0: Int): `T value` where `T value` : Comparable<`T value`> defined in fixtures.Owner"
        );
    }

    #[test]
    fn cps_delegation_forwarder_uses_generic_clash_diagnostic() {
        let mut ir = IrFile::default();
        let owner = krusty::types::type_name("fixtures/Owner");
        let continuation = krusty::types::Ty::obj_args(
            "kotlin/coroutines/Continuation",
            &[krusty::types::Ty::String],
        );
        let erased_result =
            krusty::types::Ty::nullable(krusty::types::Ty::obj_name(krusty::types::wk::any()));
        let mut source = member_function(owner, "fetch");
        source.params = vec![krusty::types::Ty::Int, continuation];
        source.ret = erased_result;
        let source = ir.add_fun(source);
        let mut delegated = member_function(owner, "fetch");
        delegated.params = vec![krusty::types::Ty::Int, continuation];
        delegated.ret = erased_result;
        let delegated = ir.add_fun(delegated);
        ir.function_position_mut(source).signature_offset = Some(11);
        ir.facts_mut(source).params = Some(krusty::ir::FnParamInfo::source_names(vec![
            "value".to_string(),
            "continuation".to_string(),
        ]));
        ir.facts_mut(delegated).params = Some(krusty::ir::FnParamInfo::identities(vec![
            krusty::ir::IrParameterIdentity::generated(
                krusty::ir::IrGeneratedParameterRole::InterfaceDelegationValue { ordinal: 0 },
                None,
            ),
            krusty::ir::IrParameterIdentity::generated(
                krusty::ir::IrGeneratedParameterRole::Continuation,
                None,
            ),
        ]));
        ir.interface_delegation_forwarders.insert(delegated);

        let mut class = krusty::ir::IrClass::synthetic(owner);
        class.methods = vec![source, delegated];
        ir.add_class(class);

        let descriptor = "(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let message = format!(
            "Platform declaration clash: The following declarations have the same JVM signature (fetch{descriptor}):"
        );
        assert_eq!(
            platform_clash_rows(&ir, &crate::override_results::OverrideResults::default(),),
            vec![
                (Span::new(0, 0), message.clone()),
                (Span::new(11, 11), message),
            ]
        );
    }

    #[test]
    fn diagnostic_type_rendering_rejects_undetermined_types() {
        assert_eq!(
            qualified_type_name(krusty::types::Ty::Error),
            Err(UndeterminedDiagnosticType::Error)
        );
        assert_eq!(
            qualified_type_name(krusty::types::Ty::Pending),
            Err(UndeterminedDiagnosticType::Pending)
        );
        assert_eq!(
            qualified_type_name(krusty::types::Ty::obj_args(
                "repo/Payload",
                &[krusty::types::Ty::Error]
            )),
            Err(UndeterminedDiagnosticType::Error)
        );
        assert_eq!(
            undetermined_type_message(UndeterminedDiagnosticType::Error),
            "internal error: package function platform-clash diagnostic contains an error type"
        );
        assert_eq!(
            undetermined_type_message(UndeterminedDiagnosticType::Pending),
            "internal error: package function platform-clash diagnostic contains a pending type"
        );
    }

    #[test]
    fn diagnostic_type_rendering_preserves_definitely_non_null_identity() {
        let caller = krusty::types::Ty::ty_param(
            "T",
            krusty::types::Ty::nullable(krusty::types::Ty::obj_name(krusty::types::wk::any())),
        );
        let intersection = caller.contributed_through_nullable_formal();

        assert_eq!(qualified_type_name(intersection), Ok("T & Any".to_string()));
    }

    #[test]
    fn default_bound_uses_resolved_builtin_identity() {
        assert!(is_default_bound(krusty::types::Ty::nullable(
            krusty::types::Ty::obj_name(krusty::types::wk::any())
        )));
        assert!(!is_default_bound(krusty::types::Ty::obj_name(
            krusty::types::wk::any()
        )));
        assert!(!is_default_bound(krusty::types::Ty::obj("repo/Any")));
    }

    #[test]
    fn diagnostic_identifiers_escape_hard_keywords_and_bare_underscore() {
        assert_eq!(rendered_callable_name("class"), "`class`");
        assert_eq!(rendered_callable_name("_"), "`_`");
        assert_eq!(rendered_callable_name("value"), "value");
        assert_eq!(rendered_callable_name("T value"), "`T value`");
        assert_eq!(rendered_callable_name("π٢"), "π٢");
        assert_eq!(rendered_callable_name("Ⅻ"), "`Ⅻ`");
        assert_eq!(rendered_callable_name("²"), "`²`");
    }

    #[test]
    fn a_package_function_without_an_ir_function_is_an_internal_invariant_not_a_source_error() {
        let mut ir = IrFile::default();
        ir.package_functions.push(krusty::ir::IrPackageFunction {
            function: 7,
            name: "f".to_string(),
            params: Vec::new(),
            ret: krusty::types::Ty::Unit,
            receiver: None,
            param_defaults: Vec::new(),
            suspend: false,
            inline: false,
            operator: false,
            infix: false,
            tailrec: false,
            has_function_typed_parameter: false,
            companion: false,
            contract: None,
            type_params: Vec::new(),
            context_count: 0,
            vararg_index: None,
            visibility: krusty::types::Visibility::Public,
            spellings: Default::default(),
            source_order: 0,
            signature_span: Span::new(4, 9),
            external: None,
            parameter_spans: Box::default(),
        });
        let mut diags = DiagSink::new();
        let result = validate(
            &ir,
            &crate::override_results::OverrideResults::default(),
            &krusty::backend::CheckedBackendCallables::default(),
            &crate::property_references::DelegatedPropertyArrays::default(),
            &mut diags,
        );
        assert!(result.is_err());
        let reported = diags
            .diags
            .iter()
            .map(|diagnostic| (diagnostic.kind, diagnostic.span, diagnostic.msg.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            reported,
            [(
                krusty::diag::DiagnosticKind::InternalInvariant,
                Span::new(4, 9),
                "internal error: package function platform-clash validation has no IR function"
            )]
        );
    }
}
