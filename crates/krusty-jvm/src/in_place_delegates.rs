//! JVM realization of a delegated property whose delegate is a singleton, a constant, or a read
//! of a final stored top-level value or member property.
//!
//! kotlinc's `SingletonOrConstantDelegationLowering`: such a delegate needs no storage, because
//! evaluating it again yields the same value. A member's delegate may read its class's instance
//! receiver (`by store` for a final `val store`), which the static delegate method takes as its
//! first parameter. The JVM therefore declares no `x$delegate` field.
//! Each accessor evaluates the delegate where it read the field, and a private static
//! `get<X>$delegate` method returns it for reflection's `getDelegate`, named from the property's
//! `JvmPropertySignature`. A singleton is still evaluated where the field was initialized, since
//! reading it may initialize its class; a constant has nothing to evaluate.
//!
//! The decision reads the checked initializer's IR shape and the exact storage identity common
//! lowering recorded for the property; it never consults a spelling. Runs before companion
//! hoisting, which then finds no delegate field to move. The method is recorded with its getter, so
//! value-class lowering renames it from the getter's mangled name (`getX-<hash>$delegate`).

use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{
    ClassId, ExprId, FnParamInfo, FunId, IrConst, IrExpr, IrFile, IrFunction,
    IrGeneratedParameterRole, IrLocalPropertyLayout, IrParameterIdentity, IrPropertyModality,
    IrStatic, IrStaticAccessor, IrTypeOp,
};
use krusty::kotlin_version::Quirk;
use krusty::types::{Ty, TyKind, TypeName, Visibility};

use crate::delegate_store_copies::{copied_stores, drop_stores};
use crate::property_realizations::{PropertyRealization, PropertyRealizations};
use crate::property_reference_delegates::{DelegateMethodValue, PropertyReferenceDelegates};

/// What evaluating a delegate in place keeps at its initialization site.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InPlaceDelegate {
    /// An object, companion or enum entry, or a read of a final stored property: the value is
    /// still evaluated where the field was initialized, since reading it may run a class
    /// initializer.
    Singleton,
    /// A literal, `this`, or `inner`-class enclosing `this` chain: nothing to evaluate.
    Constant,
}

/// Where a delegate is evaluated: a package property's initializer has no instance receiver, while
/// a member's is evaluated on its class's `this`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DelegateScope {
    Package,
    Member,
}

/// kotlinc's `isInlineable`: a constant, a singleton, the class's own instance receiver, or a call
/// of a final property's default getter whose receivers are themselves inlineable.
fn in_place_delegate(
    ir: &IrFile,
    realizations: &PropertyRealizations,
    scope: DelegateScope,
    delegate: ExprId,
) -> Option<InPlaceDelegate> {
    match ir.expr(delegate) {
        // A callable reference is no singleton for kotlinc, though the JVM realizes an unbound
        // one as its class's instance.
        IrExpr::StaticInstance { ty, .. }
            if ir.classes[*ty as usize].prop_ref.is_some()
                || ir.classes[*ty as usize].func_ref.is_some() =>
        {
            None
        }
        IrExpr::SingletonValue { .. }
        | IrExpr::UnitInstance
        | IrExpr::EnumEntry {
            self_receiver: None,
            ..
        }
        | IrExpr::StaticInstance { .. }
        | IrExpr::ExternalStaticInstance { .. } => Some(InPlaceDelegate::Singleton),
        // An unsigned literal is a value-class construction on the JVM, not a constant there.
        IrExpr::Const(
            IrConst::UByte(_) | IrConst::UShort(_) | IrConst::UInt(_) | IrConst::ULong(_),
        ) => None,
        IrExpr::Const(_) => Some(InPlaceDelegate::Constant),
        // A final top-level `val` whose getter is the default one reads the same stored value
        // however often it is read, so kotlinc evaluates it in place like a singleton.
        IrExpr::GetStatic(index) if reads_final_stored_value(&ir.statics[*index as usize]) => {
            Some(InPlaceDelegate::Singleton)
        }
        // A member initializer's value 0 is its class's instance receiver (`this`), and an
        // `inner`-class `EnclosingInstance` chain from it reads an enclosing receiver (`this@Outer`).
        // Neither has an initialization side effect, so kotlinc drops the field store without a `nop`.
        IrExpr::GetValue(0) | IrExpr::EnclosingInstance { .. }
            if scope == DelegateScope::Member && is_member_this_chain(ir, delegate) =>
        {
            Some(InPlaceDelegate::Constant)
        }
        IrExpr::PropertyRead {
            receiver,
            operation,
            ..
        } if reads_final_stored_member(ir, realizations, operation.unwrap_or(delegate))
            && receiver.is_none_or(|receiver| {
                in_place_delegate(ir, realizations, scope, receiver).is_some()
            }) =>
        {
            Some(InPlaceDelegate::Singleton)
        }
        _ => None,
    }
}

/// Whether `delegate` reads the class's own instance receiver (`this`, value 0) or follows a chain
/// of `inner`-class enclosing-instance edges (`this@Outer`) from it.
fn is_member_this_chain(ir: &IrFile, delegate: ExprId) -> bool {
    match ir.expr(delegate) {
        IrExpr::GetValue(0) => true,
        IrExpr::EnclosingInstance { receiver, .. } => is_member_this_chain(ir, *receiver),
        _ => false,
    }
}

/// kotlinc's `isInlineable` for a top-level property read: a final property whose getter is the
/// default accessor returning its final backing field.
fn reads_final_stored_value(declaration: &IrStatic) -> bool {
    !declaration.is_var
        && !declaration.is_lateinit
        && !declaration.property_delegate
        && declaration.accessors.getter != IrStaticAccessor::Declared
}

/// kotlinc's `isInlineable` for a property read: the read selects a final member property of this
/// module, declared by the class it is read on, whose getter is the default accessor returning its
/// final backing field. A read through a subclass names a fake override, which kotlinc does not
/// inline.
fn reads_final_stored_member(
    ir: &IrFile,
    realizations: &PropertyRealizations,
    operation: ExprId,
) -> bool {
    let Some(PropertyRealization::Local(target)) = realizations.get(operation) else {
        return false;
    };
    let Some(IrLocalPropertyLayout::Member {
        class, property, ..
    }) = ir.local_property_layouts.get(target)
    else {
        return false;
    };
    let declared = &ir.classes[*class as usize];
    if ir
        .member_dispatch
        .classes
        .get(&operation)
        .is_some_and(|dispatch| *dispatch != declared.fq_name)
    {
        return false;
    }
    let declaration = &declared.properties[*property as usize];
    !declaration.is_var
        && declaration.modifiers.modality == IrPropertyModality::Final
        && !declaration.modifiers.declared_getter
        && !declaration.modifiers.delegated
        && !declaration.modifiers.lateinit
        && declaration.backing_field.is_some()
}

/// Realize every package and member delegated property whose delegate is a singleton or constant,
/// and add the `get<X>$delegate` method of each property-reference delegate `references` lowered.
pub(crate) fn realize(
    ir: &mut IrFile,
    references: &PropertyReferenceDelegates,
    realizations: &PropertyRealizations,
) {
    drop_copied_receiver_stores(ir, references);
    realize_package_delegates(ir, references, realizations);
    realize_member_delegates(ir, references, realizations);
}

/// kotlinc's delegation lowering leaves nothing where a compiler plugin copied the store that now
/// holds a bound receiver, so the field stays null there.
fn drop_copied_receiver_stores(ir: &mut IrFile, references: &PropertyReferenceDelegates) {
    if !ir
        .reference
        .has(Quirk::CopiedBoundReferenceDelegateStoreIsDropped)
    {
        return;
    }
    for &store in references.receiver_stores() {
        let IrExpr::SetField { class, index, .. } = *ir.expr(store) else {
            unreachable!("a receiver's declaration store writes its field");
        };
        drop_stores(ir, &copied_stores(ir, class, index, store));
    }
}

/// Extend each generated delegate method from its getter's final internal JVM name.
///
/// Value-class lowering may already have added both the getter's signature hash and the delegate
/// method's own hash. Internal naming runs later and records the getter's exact old identity here;
/// replacing only that prefix preserves the delegate suffix without deriving a property name.
pub(crate) fn follow_internal_getter_names(ir: &mut IrFile, old_names: &HashMap<FunId, String>) {
    let renames = ir
        .jvm_delegate_methods_with_getters()
        .filter_map(|(method, getter)| {
            let old_getter = old_names.get(&getter)?;
            let method_name = &ir.functions[method as usize].name;
            let suffix = method_name
                .strip_prefix(old_getter)
                .filter(|suffix| suffix.starts_with("$delegate"))
                .expect("an in-place delegate method extends its recorded getter's JVM name");
            Some((
                method,
                format!("{}{suffix}", ir.functions[getter as usize].name),
            ))
        })
        .collect::<Vec<_>>();
    for (method, name) in renames {
        ir.functions[method as usize].name = name;
    }
}

fn realize_package_delegates(
    ir: &mut IrFile,
    references: &PropertyReferenceDelegates,
    realizations: &PropertyRealizations,
) {
    let candidates = ir
        .package_properties
        .iter()
        .filter(|declaration| declaration.context_parameters.is_empty())
        .filter_map(
            |declaration| match ir.local_property_layouts.get(&declaration.property) {
                Some(IrLocalPropertyLayout::TopLevelAccessor {
                    getter,
                    delegate,
                    receiver,
                    ..
                }) => Some((
                    declaration.property,
                    *getter,
                    *delegate,
                    receiver.map(|receiver| {
                        approximate_delegate_receiver(
                            receiver,
                            declaration
                                .type_params
                                .iter()
                                .map(|parameter| parameter.semantic_name.as_str()),
                            std::iter::empty(),
                        )
                    }),
                )),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    for (property, getter, storage, receiver) in candidates {
        if let Some(DelegateMethodValue { value, line }) = references.package_method(property) {
            let method = add_delegate_method(
                ir,
                DelegateMethod {
                    name: format!("{}$delegate", ir.functions[getter as usize].name),
                    dispatch_receiver: None,
                    receivers: receiver.into_iter().collect(),
                    value: MethodValue::Reflected(value),
                    line,
                    source_order_of: getter,
                },
            );
            ir.record_jvm_package_delegate_method(property, method, getter);
            continue;
        }
        let Some(storage) = storage else {
            continue;
        };
        let Some(delegate) = ir.statics[storage as usize].init else {
            continue;
        };
        let Some(kind) = in_place_delegate(ir, realizations, DelegateScope::Package, delegate)
        else {
            continue;
        };
        let storage_ty = ir.statics[storage as usize].ty;
        replace_operations(
            ir,
            |expression| matches!(expression, IrExpr::GetStatic(index) if *index == storage),
            delegate,
        );
        if kind == InPlaceDelegate::Constant {
            ir.statics[storage as usize].init = None;
        }
        ir.retire_jvm_delegate_static(storage);
        if let Some(IrLocalPropertyLayout::TopLevelAccessor { delegate, .. }) =
            ir.local_property_layouts.get_mut(&property)
        {
            *delegate = None;
        }
        let line = accessor_line(ir, getter);
        let value = MethodValue::InPlace {
            delegate,
            storage_ty,
        };
        let method = add_delegate_method(
            ir,
            DelegateMethod {
                name: format!("{}$delegate", ir.functions[getter as usize].name),
                dispatch_receiver: None,
                receivers: receiver.into_iter().collect(),
                value,
                line,
                source_order_of: getter,
            },
        );
        ir.record_jvm_package_delegate_method(property, method, getter);
    }
}

fn realize_member_delegates(
    ir: &mut IrFile,
    references: &PropertyReferenceDelegates,
    realizations: &PropertyRealizations,
) {
    let mut removed = HashMap::<ClassId, HashSet<u32>>::default();
    for class in 0..ir.classes.len() {
        let class = class as ClassId;
        let owner = ir.classes[class as usize].fq_name;
        let owner_receiver = approximate_owner_receiver(ir, owner);
        let owner_type_parameters = owner_type_parameter_chain(ir, owner)
            .into_iter()
            .map(|parameter| parameter.semantic_name.clone())
            .chain(
                ir.classes[class as usize]
                    .captured_type_params
                    .iter()
                    .cloned(),
            )
            .collect::<Vec<_>>();
        let mut candidates = ir.classes[class as usize]
            .properties
            .iter()
            .enumerate()
            .filter(|(_, declaration)| declaration.context_params.is_empty())
            .filter_map(|(property, declaration)| {
                Some(MemberDelegateCandidate {
                    declaration: MemberDelegateDeclaration::Property(property as u32),
                    field: declaration.delegate_field,
                    getter: declaration.getter?,
                    last_accessor: declaration.setter.unwrap_or(declaration.getter?),
                    annotation_marker: ir
                        .property_annotation_markers
                        .get(&(owner, declaration.source_order))
                        .copied(),
                    dispatch_receiver: None,
                    receivers: vec![owner_receiver],
                })
            })
            .collect::<Vec<_>>();
        candidates.extend(
            ir.member_ext_props
                .get(&owner)
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(property, declaration)| {
                    let receiver = approximate_delegate_receiver(
                        declaration.receiver,
                        declaration
                            .type_params
                            .iter()
                            .map(|parameter| parameter.semantic_name.as_str()),
                        owner_type_parameters.iter().map(String::as_str),
                    );
                    // A value-class-bearing extension delegate method remains a private instance
                    // member in kotlinc. Its owner is the dispatch receiver, not an explicit first
                    // parameter, so value-class ABI mangling sees only the extension receiver.
                    let dispatch_receiver =
                        extension_receiver_names_value_class(ir, declaration.receiver)
                            .then_some(owner);
                    let receivers = dispatch_receiver
                        .map_or_else(|| vec![owner_receiver, receiver], |_| vec![receiver]);
                    MemberDelegateCandidate {
                        declaration: MemberDelegateDeclaration::Extension(property as u32),
                        field: declaration.delegate_field,
                        getter: declaration.getter,
                        last_accessor: declaration.setter.unwrap_or(declaration.getter),
                        annotation_marker: ir
                            .property_annotation_markers
                            .get(&(owner, declaration.source_order))
                            .copied(),
                        dispatch_receiver,
                        receivers,
                    }
                }),
        );
        for candidate in candidates {
            let MemberDelegateCandidate {
                declaration,
                field,
                getter,
                last_accessor,
                annotation_marker,
                dispatch_receiver,
                receivers,
            } = candidate;
            let lowered = match declaration {
                MemberDelegateDeclaration::Property(property) => {
                    references.member_method(class, property)
                }
                MemberDelegateDeclaration::Extension(property) => {
                    references.member_extension_method(class, property)
                }
            };
            let (value, line) = match lowered {
                Some(DelegateMethodValue { value, line }) => (MethodValue::Reflected(value), line),
                None => {
                    let Some(field) = field else {
                        continue;
                    };
                    let Some((store, delegate)) = delegate_store(ir, class, field) else {
                        continue;
                    };
                    let Some(kind) =
                        in_place_delegate(ir, realizations, DelegateScope::Member, delegate)
                    else {
                        continue;
                    };
                    let stored = &ir.classes[class as usize].fields[field as usize];
                    // kotlinc evaluates the delegate, and builds its method, at the delegate
                    // expression's own offsets.
                    let (storage_ty, line) = (
                        stored.ty,
                        ir.source_line(delegate)
                            .unwrap_or(stored.constructor_store_line),
                    );
                    replace_operations(
                        ir,
                        |expression| {
                            matches!(expression, IrExpr::GetField { class: owner_class, index, .. }
                            if *owner_class == class && *index == field)
                        },
                        delegate,
                    );
                    retire_store(ir, store, delegate, kind, line);
                    drop_stores(ir, &copied_stores(ir, class, field, store));
                    match declaration {
                        MemberDelegateDeclaration::Property(property) => {
                            ir.classes[class as usize].properties[property as usize]
                                .delegate_field = None;
                        }
                        MemberDelegateDeclaration::Extension(property) => {
                            ir.member_ext_props
                                .get_mut(&owner)
                                .expect("a collected member extension keeps its owner")
                                [property as usize]
                                .delegate_field = None;
                        }
                    }
                    removed.entry(class).or_default().insert(field);
                    (
                        MethodValue::InPlace {
                            delegate,
                            storage_ty,
                        },
                        line,
                    )
                }
            };
            let method = add_delegate_method(
                ir,
                DelegateMethod {
                    name: format!("{}$delegate", ir.functions[getter as usize].name),
                    dispatch_receiver,
                    receivers,
                    value,
                    line,
                    source_order_of: getter,
                },
            );
            ir.rearrange_class_methods(class, |methods| {
                let position = methods
                    .iter()
                    .position(|&function| function == last_accessor)
                    .map_or(methods.len(), |index| index + 1);
                // Accessor renaming can leave the already-recorded property marker away from its
                // getter. The delegate method follows both the property's accessors and that exact
                // marker, irrespective of their current adjacency.
                let position = annotation_marker
                    .and_then(|marker| methods.iter().position(|&method| method == marker))
                    .map_or(position, |marker| position.max(marker + 1));
                methods.insert(position, method);
            });
            match declaration {
                MemberDelegateDeclaration::Property(property) => {
                    ir.record_jvm_member_delegate_method(class, property, method, getter);
                }
                MemberDelegateDeclaration::Extension(property) => {
                    ir.record_jvm_member_extension_delegate_method(class, property, method, getter);
                }
            }
        }
    }
    crate::field_compaction::remove_fields(ir, &removed);
}

/// A generated delegate method is not itself generic. Replace only the property's own type
/// parameters by their bounds: the surrounding receiver remains available to generic-signature
/// emission (`List<T>` becomes `List<Any>`, not raw `List`) and a concrete nullable value class
/// remains boxed when value-class lowering selects its physical slot.
fn approximate_delegate_receiver<'a>(
    receiver: Ty,
    own_type_parameters: impl Iterator<Item = &'a str>,
    enclosing_type_parameters: impl Iterator<Item = &'a str>,
) -> Ty {
    let parameters = own_type_parameters
        .chain(enclosing_type_parameters)
        .map(str::to_owned)
        .collect::<HashSet<_>>();
    approximate_type_parameters(receiver, &parameters, &mut HashSet::default())
}

/// Whether the extension receiver's erased upper bound is a value class. This declaration fact is
/// already carried by common IR; representation and hashing remain in value-class lowering.
fn extension_receiver_names_value_class(ir: &IrFile, receiver: Ty) -> bool {
    let mut current = receiver.non_null();
    let mut seen = HashSet::default();
    loop {
        match current.kind() {
            TyKind::Obj(classifier, _) => return ir.is_value_class_name(classifier),
            TyKind::TyParam(name, bound) if seen.insert(name.to_owned()) => {
                current = bound.non_null();
            }
            _ => return false,
        }
    }
}

/// Type parameters declared across the JVM owner application, outermost first. A non-static inner
/// classifier's application includes each enclosing inner-chain declaration; a static nested class
/// ends that chain.
fn owner_type_parameter_chain(
    ir: &IrFile,
    owner: krusty::types::TypeName,
) -> Vec<&krusty::ir::IrTypeParameter> {
    let mut current = owner;
    let mut chain = Vec::new();
    while let Some(class) = ir
        .classes
        .iter()
        .find(|candidate| candidate.fq_name == current)
    {
        if let Some(signature) = ir.class_signature_name(current) {
            chain.push(signature.type_params.as_slice());
        }
        if !class.is_inner_class {
            break;
        }
        let Some(outer) = current.nested_owner() else {
            break;
        };
        current = outer;
    }
    chain.into_iter().rev().flatten().collect::<Vec<_>>()
}

/// The dispatch receiver of a static delegate method cannot refer to its owner chain's class type
/// parameters. Keep the applied owner shape, substituting every argument with its declared primary
/// bound, so `Outer<A>.Inner<B : A>` becomes `Outer<Any>.Inner<Any>` rather than a partial or raw
/// application in the method Signature. A local owner's captured parameters are not arguments of
/// that application, but its declared bounds may refer to them; approximate those references too.
fn approximate_owner_receiver(ir: &IrFile, owner: krusty::types::TypeName) -> Ty {
    let declarations = owner_type_parameter_chain(ir, owner);
    if declarations.is_empty() {
        return Ty::obj_name(owner);
    }
    let mut parameters = declarations
        .iter()
        .map(|parameter| parameter.semantic_name.clone())
        .collect::<HashSet<_>>();
    if let Some(class) = ir.classes.iter().find(|class| class.fq_name == owner) {
        parameters.extend(class.captured_type_params.iter().cloned());
    }
    let arguments = declarations
        .iter()
        .map(|parameter| {
            let bound = crate::generic_erasure::declared_primary_bound(parameter)
                .unwrap_or_else(|| Ty::obj_name(krusty::types::wk::any()));
            // `bound` is already the first substitution for this declaration's parameter. Mark
            // that parameter active so an F-bound such as `T : Comparable<T>` exposes its nested
            // occurrence as `*`, rather than expanding the bound a second time.
            let mut visiting = HashSet::default();
            visiting.insert(parameter.semantic_name.clone());
            approximate_type_parameters(bound, &parameters, &mut visiting).non_null()
        })
        .collect::<Vec<_>>();
    Ty::obj_args_name(owner, &arguments)
}

fn approximate_type_parameters(
    ty: Ty,
    parameters: &HashSet<String>,
    visiting: &mut HashSet<String>,
) -> Ty {
    match ty.kind() {
        TyKind::TyParam(name, bound) if parameters.contains(name.as_str()) => {
            if !visiting.insert(name.to_owned().to_string()) {
                // A repeated parameter is the recursive position of an F-bound. The generated
                // method does not declare that parameter, so kotlinc exposes the position as `*`.
                return Ty::star_projection(Ty::nullable(Ty::obj_name(krusty::types::wk::any())));
            }
            // A bare type parameter carries nullability in its bound. Keep that wrapper so
            // `T : Int?` and `T : Value?` remain boxed delegate-method receivers.
            let approximated = approximate_type_parameters(bound, parameters, visiting);
            visiting.remove(name.as_str());
            approximated
        }
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| approximate_type_parameters(*parameter, parameters, visiting))
                .collect(),
            approximate_type_parameters(signature.ret, parameters, visiting),
        ),
        TyKind::Nullable(inner) => {
            approximate_type_parameter_wrapper(inner, parameters, visiting, Ty::nullable)
        }
        TyKind::PlatformNullable(inner) => {
            approximate_type_parameter_wrapper(inner, parameters, visiting, Ty::platform_nullable)
        }
        TyKind::MutabilityFlexible(inner) => {
            approximate_type_parameter_wrapper(inner, parameters, visiting, Ty::mutability_flexible)
        }
        TyKind::InProjection(inner) => {
            approximate_type_parameter_wrapper(inner, parameters, visiting, Ty::in_projection)
        }
        TyKind::OutProjection(inner) => {
            approximate_type_parameter_wrapper(inner, parameters, visiting, Ty::out_projection)
        }
        TyKind::StarProjection(inner) => {
            approximate_type_parameter_wrapper(inner, parameters, visiting, Ty::star_projection)
        }
        TyKind::DefinitelyNotNull(inner) => {
            approximate_type_parameter_wrapper(inner, parameters, visiting, Ty::non_null)
        }
        TyKind::Obj(classifier, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            classifier,
            &arguments
                .iter()
                .map(|argument| approximate_type_parameters(*argument, parameters, visiting))
                .collect::<Vec<_>>(),
        ),
        TyKind::Intersection(parts) => Ty::intersection(
            &parts
                .iter()
                .map(|part| approximate_type_parameters(*part, parameters, visiting))
                .collect::<Vec<_>>(),
        ),
        _ => ty,
    }
}

fn approximate_type_parameter_wrapper(
    inner: Ty,
    parameters: &HashSet<String>,
    visiting: &mut HashSet<String>,
    wrap: fn(Ty) -> Ty,
) -> Ty {
    let approximated = approximate_type_parameters(inner, parameters, visiting);
    if approximated.is_star_projection() {
        // A star is already the complete replacement for this recursive type argument. Retaining
        // a nullable, projection, or definitely-not-null wrapper would produce an invalid `*?`,
        // `out *`, or `* & Any` signature instead of kotlinc's `*`.
        approximated
    } else {
        wrap(approximated)
    }
}

#[derive(Clone, Copy)]
enum MemberDelegateDeclaration {
    Property(u32),
    Extension(u32),
}

struct MemberDelegateCandidate {
    declaration: MemberDelegateDeclaration,
    /// The `x$delegate` field; `None` once a property-reference delegate needs no storage.
    field: Option<u32>,
    getter: FunId,
    last_accessor: FunId,
    annotation_marker: Option<FunId>,
    /// The declaring class when a value-class-bearing extension keeps an instance delegate method.
    dispatch_receiver: Option<TypeName>,
    /// Dispatch receiver followed by the extension receiver, when present.
    receivers: Vec<Ty>,
}

/// The declaration store that initializes `class`'s delegate `field`, and the delegate it stores.
fn delegate_store(ir: &IrFile, class: ClassId, field: u32) -> Option<(ExprId, ExprId)> {
    ir.property_initializer_stores
        .iter()
        .copied()
        .find_map(|store| match ir.expr(store) {
            IrExpr::SetField {
                class: stored_class,
                index,
                value,
                ..
            } if *stored_class == class && *index == field => Some((store, *value)),
            _ => None,
        })
}

/// Rewrite every expression `retired` matches into its own copy of the delegate. Each read keeps
/// its identity and debug facts; a delegate that reads its class's instance receiver reads it as
/// the accessor's own value 0.
fn replace_operations(ir: &mut IrFile, retired: impl Fn(&IrExpr) -> bool, delegate: ExprId) {
    let reads = (0..ir.exprs.len() as ExprId)
        .filter(|&expression| retired(ir.expr(expression)))
        .collect::<Vec<_>>();
    for read in reads {
        let (copy, _) = krusty::ir::clone_expression_dag(ir, delegate);
        ir.exprs[read as usize] = ir.expr(copy).clone();
    }
}

/// The delegate field's declaration store becomes the singleton's own evaluation at the same line,
/// or disappears for a constant.
fn retire_store(
    ir: &mut IrFile,
    store: ExprId,
    delegate: ExprId,
    kind: InPlaceDelegate,
    line: u32,
) {
    ir.property_initializer_stores.remove(&store);
    // The store node no longer writes the field, whether or not a statement still reaches it.
    ir.exprs[store as usize] = ir.expr(delegate).clone();
    match kind {
        InPlaceDelegate::Singleton => {
            ir.record_jvm_delegate_evaluation(store);
            if line != 0 {
                ir.set_source_line(store, line);
            }
        }
        InPlaceDelegate::Constant => {
            for expression in &mut ir.exprs {
                if let IrExpr::Block { stmts, .. } = expression {
                    stmts.retain(|&statement| statement != store);
                }
            }
        }
    }
}

/// The source line a generated getter's value is stated on: its property's declaration line.
fn accessor_line(ir: &IrFile, getter: u32) -> u32 {
    let Some(body) = ir.functions[getter as usize].body else {
        return 0;
    };
    match ir.expr(body) {
        IrExpr::Block { stmts, .. } => stmts
            .iter()
            .find_map(|&statement| ir.source_line(statement))
            .unwrap_or(0),
        _ => 0,
    }
}

struct DelegateMethod {
    name: String,
    dispatch_receiver: Option<TypeName>,
    /// The owner (a member property) or extension receiver the method takes as `<this>`.
    receivers: Vec<Ty>,
    value: MethodValue,
    line: u32,
    /// The accessor whose source position the method shares; it follows that property's accessors.
    source_order_of: u32,
}

/// What a delegate method returns.
enum MethodValue {
    /// A copy of the in-place delegate, built with the method at its offsets. Its instance
    /// receiver is the method's first parameter, value 0.
    InPlace { delegate: ExprId, storage_ty: Ty },
    /// The reflective reference a property-reference delegate lowered to, at the reference's own
    /// offsets.
    Reflected(ExprId),
}

/// `private [static] Object get<X>$delegate([<this>])`, returning the delegate.
fn add_delegate_method(ir: &mut IrFile, method: DelegateMethod) -> u32 {
    let result = Ty::nullable(Ty::obj("kotlin/Any"));
    let first_built = ir.exprs.len();
    let value = match method.value {
        MethodValue::InPlace {
            delegate,
            storage_ty,
        } => {
            let (value, _) = krusty::ir::clone_expression_dag(ir, delegate);
            ir.set_logical_type(value, storage_ty);
            if storage_ty.is_jvm_scalar() {
                ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, result))
            } else {
                value
            }
        }
        MethodValue::Reflected(value) => value,
    };
    let returned = ir.add_expr(IrExpr::Return(Some(value)));
    if method.line != 0 {
        // kotlinc builds the method at the property's offsets: the line opens the method on the
        // delegate's first instruction, not on the `areturn`.
        ir.settle_positions(
            first_built..ir.exprs.len(),
            krusty::ir::IrNodePosition {
                start_line: Some(method.line),
                source_line: Some(method.line),
                end_line: Some(method.line),
                statement_line: None,
                factory_line: None,
                start_offset: None,
                selector_offset: None,
            },
        );
    }
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![returned],
        value: None,
    });
    let params = method.receivers;
    let parameter_count = params.len();
    let function = ir.add_fun(IrFunction {
        name: method.name,
        params,
        ret: result,
        body: Some(body),
        is_static: method.dispatch_receiver.is_none(),
        dispatch_receiver: method.dispatch_receiver,
        param_checks: Vec::new(),
    });
    ir.facts_mut(function).params = Some(FnParamInfo::identities(
        (0..parameter_count)
            .map(|_| {
                IrParameterIdentity::generated(
                    IrGeneratedParameterRole::DelegateMethodReceiver,
                    None,
                )
            })
            .collect(),
    ));
    // Its `<this>` parameter is a debug local, as in any generated accessor.
    ir.facts_mut(function).debug_locals = true;
    ir.method_visibilities.insert(function, Visibility::Private);
    // kotlinc writes it `private static`, without `final`.
    ir.open_methods.insert(function);
    if let Some(order) = ir
        .facts(method.source_order_of)
        .source_order
        .as_ref()
        .copied()
    {
        ir.facts_mut(function).source_order = Some(order);
    }
    function
}
