//! The classes of a KLIB's ordinary IR component: each class declaration with its constructors,
//! properties and member functions, laid out as Kotlin's IR serializer writes them.
//!
//! A class is written only when every member is: its primary and secondary constructors with the
//! delegation each makes, the properties its primary constructor declares with their backing
//! fields and default accessors (a parameter that declares none is only a constructor parameter),
//! and member functions whose bodies the body writer translates.
//! Any other class keeps the file's ordinary IR unwritten, since that component lists every
//! declaration of the file or none.

use super::body_encoding::BodyEncoder;
use super::body_tree::{
    constructor_body, enum_constructor_body, enum_entry_initializer, expression_body,
    function_body, property_accessor, supported_type, BodyExprId, BodyScope, CallTarget,
    FunctionBody, ModuleFunctions,
};
use super::enum_special_members::PreparedEnumMembers;
use super::inline_ir::{
    prepared_function, BodyFacts, Component, DeclarationSignatures, FileWriter, ParameterDefault,
    PreparedFunction, PreparedTypeParameter,
};
use super::ir_tables::{
    lattice, symbol, ANONYMOUS_INITIALIZER_SYMBOL, CLASS_SYMBOL, CONSTRUCTOR_SYMBOL,
    RECEIVER_PARAMETER_SYMBOL, TYPE_PARAMETER_SYMBOL, VALUE_PARAMETER_SYMBOL,
};
use super::property_ir::{
    default_property, delegated_property, getter_only_property, write_property,
    ClassInitializerScope, DefaultAccessors, DelegatedProperty, FieldInitializer, PreparedProperty,
};
use crate::fir::ResolvedPropertyOverrideTarget;
use crate::ir::{
    CtorDelegateTarget, IrClass, IrDataClassMemberRole, IrExpr, IrFile, IrLocalPropertyLayout,
    IrProperty,
};
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::protobuf::Pb;
use crate::types::{Ty, TyKind, Visibility};

/// Kotlin IR's flag for a primary constructor, beside the function flags a constructor takes.
const PRIMARY_CONSTRUCTOR: u64 = 1 << 15;

pub(super) struct PreparedClass {
    signature: KlibPublicIdSignature,
    source_order: u32,
    name: String,
    flags: u64,
    self_type: Ty,
    /// The type parameters the class declares.
    type_parameters: Vec<PreparedTypeParameter>,
    supertypes: Vec<Ty>,
    members: Vec<PreparedMember>,
    /// A value class's underlying property, by name and type.
    value_representation: Option<(String, Ty)>,
    /// The applications of annotations the class's declaration states.
    annotations: Vec<super::annotation_ir::PreparedAnnotation>,
}

enum PreparedMember {
    Constructor(PreparedConstructor),
    Property(Box<PreparedProperty>),
    Function(PreparedFunction),
    /// An `init { … }` block's statements, which run in the primary constructor with `this`
    /// and the primary constructor's parameters in scope.
    Initializer(FunctionBody),
    /// A class declared in this class's body, written among its declarations.
    Class(Box<PreparedClass>),
    /// A constant of an enum class.
    EnumEntry(PreparedEnumEntry),
    /// The members the compiler gives an enum class: `values`, `valueOf` and `entries`.
    EnumMembers(PreparedEnumMembers),
}

/// A constant of an enum class: its name and its call of the enum's constructor.
struct PreparedEnumEntry {
    classifier: crate::types::TypeName,
    name: String,
    initializer: FunctionBody,
    call: BodyExprId,
}

struct PreparedConstructor {
    signature: KlibPublicIdSignature,
    flags: u64,
    parameters: Vec<(String, Ty)>,
    /// The position and element type of the `vararg` parameter, whose type in `parameters` is the
    /// array Kotlin declares it as.
    vararg: Option<(usize, Ty)>,
    /// Each parameter's default value, parallel to `parameters`.
    defaults: Vec<Option<ParameterDefault>>,
    /// The applications of annotations each parameter's declaration states, parallel to
    /// `parameters`.
    parameter_annotations: Vec<Vec<super::annotation_ir::PreparedAnnotation>>,
    /// Whether this is the primary constructor, whose parameters the properties' backing fields
    /// are initialized from.
    primary: bool,
    body: FunctionBody,
}

/// Every class of `classes`, or `None` when one has a declaration or a body this writer does not
/// write yet.
pub(super) fn collect(
    ir: &IrFile,
    file_name: &str,
    classes: &[&IrClass],
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
) -> Option<Vec<PreparedClass>> {
    let mut count = 0;
    let top_level = classes
        .iter()
        .filter(|class| {
            matches!(
                class.declaration_context,
                Some(crate::ir::IrClassDeclarationContext::TopLevel)
            )
        })
        .map(|class| {
            prepared_class(
                ir,
                file_name,
                class,
                classes,
                declarations,
                facts,
                &mut count,
            )
        })
        .collect::<Option<Vec<_>>>()?;
    // A class whose enclosing class is not among `classes` would be dropped without a word.
    (count == classes.len()).then_some(top_level)
}

/// The name of the first top-level class of `classes` this writer declines, for the diagnostic that
/// names what a library cannot be written for. `None` when each is written.
pub(super) fn declined_class(
    ir: &IrFile,
    file_name: &str,
    classes: &[&IrClass],
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
) -> Option<String> {
    let mut count = 0;
    classes
        .iter()
        .filter(|class| {
            matches!(
                class.declaration_context,
                Some(crate::ir::IrClassDeclarationContext::TopLevel)
            )
        })
        .find(|class| {
            prepared_class(
                ir,
                file_name,
                class,
                classes,
                declarations,
                facts,
                &mut count,
            )
            .is_none()
        })
        .map(|class| class_name(class).unwrap_or_else(|| "an unnamed class".to_owned()))
}

fn prepared_class(
    ir: &IrFile,
    file_name: &str,
    class: &IrClass,
    classes: &[&IrClass],
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
    count: &mut usize,
) -> Option<PreparedClass> {
    if !ordinary_class(class) {
        return None;
    }
    *count += 1;
    let class_id = ir.class_id_by_name(class.fq_name)?;
    let signature = facts.exports.classifier(class_id)?.signature.clone();
    let record = ir.class_declarations.get(&class.fq_name_id())?.as_ref()?;
    let class_parameters = record.declared_type_parameters();
    if class_parameters.len() != class.type_params.len() {
        return None;
    }
    let self_type = if class_parameters.is_empty() {
        Ty::obj_name(class.fq_name)
    } else {
        Ty::obj_args_name(
            class.fq_name,
            &class_parameters
                .iter()
                .map(crate::ir::IrTypeParameter::ty)
                .collect::<Vec<_>>(),
        )
    };

    // The primary constructor and the properties its parameters declare come first, then the
    // body's members in source order.
    let mut members = Vec::new();
    let primary_parameters = class
        .ctor_args
        .iter()
        .map(|argument| {
            let ty = if argument.is_vararg {
                argument.ty.declared_vararg()?
            } else {
                argument.ty
            };
            Some((argument.name.clone()?, ty))
        })
        .collect::<Option<Vec<_>>>()?;
    let primary_vararg = match class
        .ctor_args
        .iter()
        .enumerate()
        .filter(|(_, argument)| argument.is_vararg)
        .map(|(at, argument)| Some((at, vararg_element(argument.ty)?)))
        .collect::<Option<Vec<_>>>()?
        .as_slice()
    {
        [] => None,
        [vararg] => Some(*vararg),
        _ => return None,
    };
    if !primary_parameters
        .iter()
        .all(|(_, ty)| supported_type(*ty, class_parameters))
    {
        return None;
    }
    // Property initializers and `init` blocks see `this` and the primary constructor's
    // parameters, as the primary constructor's own body does.
    let slots = std::iter::once(self_type)
        .chain(primary_parameters.iter().map(|(_, ty)| *ty))
        .collect::<Vec<_>>();
    let scope = body_scope(ir, declarations, facts, &slots, class_parameters);
    if class.is_interface {
        if !primary_parameters.is_empty() || !class.secondary_ctors.is_empty() {
            return None;
        }
    } else {
        // An enum's constructor delegates to `kotlin.Enum`'s, which names the enum itself.
        let body_target = if class.is_enum {
            CallTarget::Public(enum_constructor())
        } else {
            superclass_constructor(&scope, class)?
        };
        // An object's constructor is private, so no other module names it; it is nullary.
        let signature = if class.is_object {
            nullary_constructor(&signature)
        } else {
            public(super::body_tree::constructor_target(
                &scope,
                class.fq_name,
                crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
            )?)?
        };
        members.push(PreparedMember::Constructor(PreparedConstructor {
            signature,
            flags: (record.primary_constructor_flags() & VISIBILITY_BITS) | PRIMARY_CONSTRUCTOR,
            defaults: parameter_defaults(
                &scope,
                ir.class_ctor_defaults_name(class.fq_name_id())
                    .map(Vec::as_slice),
                primary_parameters.len(),
                class.is_annotation,
            )?,
            parameter_annotations: parameter_annotations(
                &class.ctor_param_annotations,
                primary_parameters.len(),
                facts,
            )?,
            parameters: primary_parameters.clone(),
            vararg: primary_vararg,
            primary: true,
            body: if class.is_enum {
                enum_constructor_body(body_target, self_type, class.fq_name)
            } else {
                constructor_body(
                    &scope,
                    body_target,
                    superclass_arguments(class, class_parameters)?,
                    &class.super_args,
                    Some(class.fq_name),
                )?
            },
        }));
    }
    let mut body_members = Vec::new();
    if class.is_enum {
        // A constant's arguments see no `this` and no parameter.
        let entry_scope = body_scope(ir, declarations, facts, &[], class_parameters);
        for entry in &class.enum_entries {
            // A constant with a body of its own, one that leaves a parameter to its default, or
            // one that evaluates something before the call is written by no case yet.
            if entry.subclass.is_some()
                || !entry.default_parameters.is_empty()
                || !entry.argument_prelude.is_empty()
                || entry.args.len() != entry.constructor_parameter_types.len()
            {
                return None;
            }
            let constructor = super::body_tree::constructor_target(
                &entry_scope,
                class.fq_name,
                entry.constructor,
            )?;
            let (initializer, call) =
                enum_entry_initializer(&entry_scope, constructor, self_type, &entry.args)?;
            body_members.push((
                Some(entry.source_order),
                None,
                PreparedMember::EnumEntry(PreparedEnumEntry {
                    classifier: class.fq_name_id(),
                    name: entry.name.clone(),
                    initializer,
                    call,
                }),
            ));
        }
    }
    let mut underlying = None;
    for (index, property) in class.properties.iter().enumerate() {
        let prepared = prepared_property(ir, file_name, class, index, property, &scope, facts)?;
        let parameter = prepared.initializing_parameter();
        if class.is_value {
            underlying = Some((
                prepared.signature().clone(),
                prepared.name().to_owned(),
                prepared.ty(),
            ));
        }
        body_members.push((
            parameter.is_none().then_some(prepared.source_order()),
            parameter,
            PreparedMember::Property(Box::new(prepared)),
        ));
    }
    for (order, body) in initializers(ir, class, &scope)? {
        body_members.push((Some(order), None, PreparedMember::Initializer(body)));
    }
    for (ordinal, constructor) in class.secondary_ctors.iter().enumerate() {
        if !constructor.prefix_params.is_empty()
            || !constructor.delegate_prelude.is_empty()
            || !constructor.default_parameters.is_empty()
            || constructor.vararg_index.is_some()
            || constructor.synthetic
            || constructor.vc_params
            || constructor
                .body
                .is_some_and(|body| !matches!(ir.expr(body), crate::ir::IrExpr::Block { stmts, value: None } if stmts.is_empty()))
        {
            return None;
        }
        let parameters = constructor.named_params.clone();
        if parameters.len() != constructor.params.len()
            || !parameters
                .iter()
                .all(|(_, ty)| supported_type(*ty, class_parameters))
        {
            return None;
        }
        let slots = std::iter::once(self_type)
            .chain(parameters.iter().map(|(_, ty)| *ty))
            .collect::<Vec<_>>();
        let scope = body_scope(ir, declarations, facts, &slots, class_parameters);
        let target = match &constructor.delegate {
            CtorDelegateTarget::This {
                target,
                default_masks,
                ..
            } if default_masks.is_empty() => {
                super::body_tree::constructor_target(&scope, class.fq_name, *target)?
            }
            CtorDelegateTarget::Super { default_masks, .. } if default_masks.is_empty() => {
                superclass_constructor(&scope, class)?
            }
            _ => return None,
        };
        let flags = record.secondary_constructor_flags(ordinal)? & VISIBILITY_BITS;
        let initialized = matches!(constructor.delegate, CtorDelegateTarget::Super { .. })
            .then_some(class.fq_name);
        let prepared = PreparedConstructor {
            signature: public(super::body_tree::constructor_target(
                &scope,
                class.fq_name,
                crate::ir::IrConstructorTarget {
                    ordinal: u32::try_from(ordinal + 1).ok()?,
                    access: crate::ir::IrConstructorAccess::Unrestricted,
                },
            )?)?,
            flags,
            defaults: parameter_defaults(
                &scope,
                Some(&constructor.defaults),
                parameters.len(),
                false,
            )?,
            parameter_annotations: parameter_annotations(
                &constructor.parameter_annotations,
                parameters.len(),
                facts,
            )?,
            parameters,
            vararg: None,
            primary: false,
            body: constructor_body(
                &scope,
                target,
                match constructor.delegate {
                    CtorDelegateTarget::This { .. } => class_parameters
                        .iter()
                        .map(crate::ir::IrTypeParameter::ty)
                        .collect(),
                    _ => superclass_arguments(class, class_parameters)?,
                },
                &constructor.delegate_args,
                initialized,
            )?,
        };
        body_members.push((
            Some(constructor.source_order),
            None,
            PreparedMember::Constructor(prepared),
        ));
    }
    for nested in classes.iter().filter(|nested| {
        matches!(
            nested.declaration_name.as_ref(),
            Some(crate::types::ClassifierDeclarationName::Nested { owner, .. }) if *owner == class.fq_name
        )
    }) {
        let nested_id = ir.class_id_by_name(nested.fq_name)?;
        let prepared = prepared_class(ir, file_name, nested, classes, declarations, facts, count)?;
        body_members.push((
            Some(ir.class_source_order(nested_id)?),
            None,
            PreparedMember::Class(Box::new(prepared)),
        ));
    }
    // The getter of a property without storage is written with its property.
    let property_accessors: Vec<_> = class
        .properties
        .iter()
        .filter(|property| property.backing_field.is_none())
        .flat_map(|property| property.getter.into_iter().chain(property.setter))
        .collect();
    for &function in class
        .methods
        .iter()
        .filter(|function| !property_accessors.contains(function))
        .filter(|function| !ir.is_data_class_member(class.fq_name, **function))
        // A lambda or reference implementation is a method of the class only in common IR. A body
        // that holds one writes it where it is used, as kotlinc does, so it is not a member.
        .filter(|function| {
            ir.facts(**function).source_order.is_some()
                || !ir.lambda_own_params_from.contains_key(*function)
        })
    {
        let prepared = prepared_function(
            ir,
            file_name,
            declarations,
            facts,
            function,
            ir.inline_fns.contains(&function),
            class_parameters,
        )?;
        body_members.push((
            Some(*ir.facts(function).source_order.as_ref()?),
            None,
            PreparedMember::Function(prepared),
        ));
    }
    // Constructor-declared properties keep their parameter order ahead of the body's members.
    body_members.sort_by_key(|(order, parameter, _)| (order.is_some(), *parameter, *order));
    members.extend(body_members.into_iter().map(|(_, _, member)| member));
    if class.is_enum {
        members.push(PreparedMember::EnumMembers(PreparedEnumMembers::new(
            self_type,
            facts.exports.enum_members(class_id)?,
        )));
    }
    let name = class_name(class)?;
    let value_representation = match underlying {
        Some((property, property_name, property_type)) if class.is_value => {
            // The one backing field is the only state: the generated members read it.
            if class.properties.len() != 1 || primary_parameters.len() != 1 {
                return None;
            }
            let generated = super::body_tree::generated_members(
                facts.builtins,
                &super::body_tree::ValueClass {
                    signature: &signature,
                    name: &name,
                    file_name,
                    self_type,
                    property: &property,
                    property_name: &property_name,
                    property_type,
                    underlying: property_type
                        .non_null()
                        .obj_internal()
                        .and_then(|name| super::body_tree::ClassPath::of(ir, facts.exports, name)),
                    generates: super::body_tree::GeneratedMembers {
                        to_string: ir
                            .data_class_member(class.fq_name, IrDataClassMemberRole::ToString)
                            .is_some(),
                        hash_code: ir
                            .data_class_member(class.fq_name, IrDataClassMemberRole::HashCode)
                            .is_some(),
                        equals: ir
                            .data_class_member(class.fq_name, IrDataClassMemberRole::Equals)
                            .is_some(),
                    },
                },
            )?;
            members.extend(generated.into_iter().map(PreparedMember::Function));
            Some((property_name, property_type))
        }
        _ if class.is_value => return None,
        _ => None,
    };
    Some(PreparedClass {
        signature,
        source_order: ir.class_source_order(class_id)?,
        name,
        flags: crate::metadata::declaration_flags::class_flags(ir, class),
        self_type,
        type_parameters: class_parameters
            .iter()
            .map(PreparedTypeParameter::of)
            .collect(),
        supertypes: supertypes(ir, class)?,
        members,
        value_representation,
        annotations: super::annotation_ir::prepare(&class.applied_annotations, facts)?,
    })
}

const VISIBILITY_BITS: u64 = 0b1110;

/// The element type of a reference `vararg` parameter whose recorded type is the array `ty`.
fn vararg_element(ty: Ty) -> Option<Ty> {
    ty.is_reference_array().then(|| ty.array_elem()).flatten()
}

/// The default values of a constructor's `count` parameters, which `defaults` lists parallel to
/// them when any is declared, translated in the constructor's `scope`.
fn parameter_defaults(
    scope: &BodyScope<'_>,
    defaults: Option<&[Option<crate::ir::ExprId>]>,
    count: usize,
    annotation_class: bool,
) -> Option<Vec<Option<ParameterDefault>>> {
    let Some(defaults) = defaults else {
        return Some(vec![None; count]);
    };
    if defaults.len() != count {
        return None;
    }
    defaults
        .iter()
        .map(|default| match default {
            None => Some(None),
            Some(default) if annotation_class => {
                ParameterDefault::of_annotation_element(scope, *default).map(Some)
            }
            Some(default) => ParameterDefault::of(scope, *default).map(Some),
        })
        .collect()
}

/// The applications of annotations a constructor's `count` parameters state, which `declared` lists
/// parallel to them when any parameter declares one.
fn parameter_annotations(
    declared: &[crate::ir::DeclarationAnnotations],
    count: usize,
    facts: &BodyFacts<'_>,
) -> Option<Vec<Vec<super::annotation_ir::PreparedAnnotation>>> {
    if !declared.is_empty() && declared.len() != count {
        return None;
    }
    (0..count)
        .map(|index| match declared.get(index) {
            Some(annotations) => super::annotation_ir::prepare(annotations, facts),
            None => Some(Vec::new()),
        })
        .collect()
}

fn body_scope<'a>(
    ir: &'a IrFile,
    declarations: &'a DeclarationSignatures,
    facts: &BodyFacts<'a>,
    parameters: &'a [Ty],
    type_parameters: &'a [crate::ir::IrTypeParameter],
) -> BodyScope<'a> {
    BodyScope {
        ir,
        declarations,
        callables: facts.callables,
        builtins: facts.builtins,
        exports: facts.exports,
        inline_file: facts.inline_file,
        dependency_inline_bodies: facts.dependency_inline_bodies,
        parameters,
        type_parameters,
    }
}

/// A source class, top-level or a member of another class, with no enum-entry body, data, value, inner or other special kind.
fn ordinary_class(class: &IrClass) -> bool {
    class.is_source_declared
        && !class.is_compiler_generated
        && matches!(
            class.declaration_context,
            Some(
                crate::ir::IrClassDeclarationContext::TopLevel
                    | crate::ir::IrClassDeclarationContext::Member
            )
        )
        && !(class.is_enum_entry
            || class.is_data
            || class.is_full_value
            || class.is_inner_class
            || class.is_local_class
            || class.is_anonymous_object
            || class.is_script)
        && class.captured_type_params.is_empty()
        && class.published_nested_classifiers.is_empty()
        && !class.explicit_param_stores
        && class.pre_super_param_fields.is_empty()
        && class.super_arg_prelude.is_empty()
        && class.constructor_prefix_count == 0
        && (class.has_primary_ctor || class.is_interface)
        && class.bridges.is_empty()
        && class.installed_interface_overrides.is_empty()
        && class.lambda.is_none()
        && class.sam_wrapper.is_none()
        && class.func_ref.is_none()
        && class.prop_ref.is_none()
        && class
            .ctor_args
            .iter()
            .all(|argument| argument.capture.is_none())
        // Every field backs a property: a property that stores nothing has none.
        && class.fields.len()
            == class
                .properties
                .iter()
                .filter(|property| {
                    property.backing_field.is_some() || property.delegate_field.is_some()
                })
                .count()
}

/// The `init { … }` blocks of `class` with their source order, once each statement of its
/// initialization is either a body property's initializer or one of those blocks. `None` for any
/// other statement.
fn initializers(
    ir: &IrFile,
    class: &IrClass,
    scope: &BodyScope<'_>,
) -> Option<Vec<(u32, FunctionBody)>> {
    let Some(body) = class.init_body else {
        return class
            .properties
            .iter()
            .all(|property| property.initializer.is_none() && !property.modifiers.delegated)
            .then(Vec::new);
    };
    let IrExpr::Block { stmts, value: None } = ir.expr(body) else {
        return None;
    };
    let class_id = ir.class_id_by_name(class.fq_name)?;
    let mut blocks = Vec::new();
    let mut initialized = 0;
    for &statement in stmts {
        let initializes_property = match ir.expr(statement) {
            IrExpr::SetField {
                receiver,
                class: owner,
                index,
                value,
            } => {
                *owner == class_id
                    && matches!(ir.expr(*receiver), IrExpr::GetValue(0))
                    && class.properties.iter().any(|property| {
                        (property.initializer == Some(*value)
                            && property.backing_field == Some(*index))
                            || (property.modifiers.delegated
                                && property.delegate_field == Some(*index))
                    })
            }
            _ => false,
        };
        if initializes_property {
            initialized += 1;
            continue;
        }
        let initializer = ir
            .checked_class_initializers
            .iter()
            .find(|initializer| initializer.class == class_id && initializer.body == statement)?;
        blocks.push((initializer.source_order, function_body(scope, statement)?));
    }
    let declared = class
        .properties
        .iter()
        .filter(|property| property.initializer.is_some() || property.modifiers.delegated)
        .count();
    (initialized == declared).then_some(blocks)
}

fn class_name(class: &IrClass) -> Option<String> {
    match class.declaration_name.as_ref()? {
        crate::types::ClassifierDeclarationName::TopLevel { name, .. }
        | crate::types::ClassifierDeclarationName::Nested { name, .. } => Some(name.to_string()),
    }
}

/// The direct supertype `name` of `class` as the class applies it: `Crate<String>` for a class
/// extending `Crate<String>`. The implicit `kotlin.Any` superclass has no entry and takes no
/// arguments; any other supertype the class does not record is declined, since writing its bare
/// name would erase its type arguments.
fn applied_supertype(class: &IrClass, name: crate::types::TypeName) -> Option<Ty> {
    class
        .supertypes
        .iter()
        .copied()
        .find(|supertype| matches!(supertype.kind(), TyKind::Obj(applied, _) if applied == name))
        .or_else(|| name.matches("kotlin/Any").then(|| Ty::obj_name(name)))
}

/// The class type arguments the superclass constructor call of `class` passes, `None` when one
/// is a type this writer does not write.
fn superclass_arguments(
    class: &IrClass,
    class_parameters: &[crate::ir::IrTypeParameter],
) -> Option<Vec<Ty>> {
    let TyKind::Obj(_, arguments) = applied_supertype(class, class.superclass)?.kind() else {
        return None;
    };
    arguments
        .iter()
        .all(|argument| supported_type(*argument, class_parameters))
        .then(|| arguments.to_vec())
}

/// The supertypes Kotlin records, in source order: the interfaces the class names with its
/// superclass where the source wrote it, or `kotlin.Any` when it names none.
fn supertypes(ir: &IrFile, class: &IrClass) -> Option<Vec<Ty>> {
    let mut supertypes: Vec<Ty> = class
        .interfaces
        .iter()
        .map(|interface| applied_supertype(class, interface))
        .collect::<Option<_>>()?;
    let written = ir.class_superclass_positions.get(&class.fq_name_id());
    if !class.superclass.matches("kotlin/Any") || written.is_some() || supertypes.is_empty() {
        let position = written.map_or(0, |position| *position as usize);
        supertypes.insert(
            position.min(supertypes.len()),
            applied_supertype(class, class.superclass)?,
        );
    }
    Some(supertypes)
}

/// The superclass constructor a constructor of `class` delegates to.
fn superclass_constructor(scope: &BodyScope<'_>, class: &IrClass) -> Option<CallTarget> {
    if class.superclass.matches("kotlin/Any") {
        if !class.super_args.is_empty() {
            return None;
        }
        return Some(CallTarget::Public(any_constructor()));
    }
    // A superclass of another module names its constructor by an identity common IR does not
    // carry on the class yet.
    super::body_tree::constructor_target(scope, class.superclass, class.super_ctor)
}

fn any_constructor() -> KlibPublicIdSignature {
    nullary_constructor(&KlibPublicIdSignature::classifier("kotlin/Any".into()))
}

/// The constructor of `kotlin.Enum`, whose `name` and `ordinal` an enum's constants leave to the
/// target.
fn enum_constructor() -> KlibPublicIdSignature {
    use crate::metadata::semantic::KotlinType;
    constructor_signature(
        &KlibPublicIdSignature::classifier(crate::types::wk::kotlin_enum()),
        &[
            KotlinType::class("kotlin/String"),
            KotlinType::class("kotlin/Int"),
        ],
    )
}

/// The nullary constructor of the non-generic class `class`, whose enclosing classes are
/// non-generic too.
fn nullary_constructor(class: &KlibPublicIdSignature) -> KlibPublicIdSignature {
    constructor_signature(class, &[])
}

/// The constructor of the class `class` taking `parameters`, whose enclosing classes are
/// non-generic, and which is not generic itself.
fn constructor_signature(
    class: &KlibPublicIdSignature,
    parameters: &[crate::metadata::semantic::KotlinType],
) -> KlibPublicIdSignature {
    constructor_signature_with_vararg(class, parameters, None)
}

/// [`constructor_signature`] of a constructor whose parameter `vararg` is a `vararg`.
pub(super) fn constructor_signature_with_vararg(
    class: &KlibPublicIdSignature,
    parameters: &[crate::metadata::semantic::KotlinType],
    vararg: Option<usize>,
) -> KlibPublicIdSignature {
    use crate::metadata::id_signature::{
        callable_signature, CallableShape, ClassScope, DeclarationContainer, Placement,
    };
    use crate::metadata::semantic::KotlinType;

    let classes = class
        .declaration()
        .segments()
        .iter()
        .map(|name| ClassScope::<KotlinType> {
            name,
            type_parameters: Vec::new(),
            expect: false,
        })
        .collect::<Vec<_>>();
    callable_signature(
        DeclarationContainer {
            package: class.package().segments(),
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape::<KotlinType> {
            name: "<init>",
            contexts: Vec::new(),
            receiver: None,
            params: parameters.iter().collect(),
            vararg,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .expect("a constructor of a non-generic class is signable")
}

fn public(target: CallTarget) -> Option<KlibPublicIdSignature> {
    match target {
        CallTarget::Public(signature) => Some(signature),
        CallTarget::Accessor(_)
        | CallTarget::FilePrivate(_)
        | CallTarget::Module { .. }
        | CallTarget::ModuleConstructor { .. } => None,
    }
}

/// Prepare a stored class property with default accessors or a getter-only class property.
fn prepared_property(
    ir: &IrFile,
    file_name: &str,
    class: &IrClass,
    index: usize,
    property: &IrProperty,
    scope: &BodyScope<'_>,
    facts: &BodyFacts<'_>,
) -> Option<PreparedProperty> {
    let modifiers = &property.modifiers;
    if modifiers.delegated {
        return prepared_delegated_property(ir, file_name, class, index, property, scope, facts);
    }
    if property.backing_field.is_none() {
        return prepared_getter_only_property(ir, file_name, class, index, property, scope, facts);
    }
    if modifiers.declared_getter
        || modifiers.declared_setter
        || modifiers.delegated
        || modifiers.lateinit
        || property.getter.is_some()
        || property.setter.is_some()
        || property.storage_ty.is_some()
        || property.delegate_field.is_some()
        || !property.context_params.is_empty()
        || !property.type_params.is_empty()
        || property.needs_access_bridge
        || !matches!(
            property.visibility,
            Visibility::Public | Visibility::Private
        )
        || property.setter_visibility != property.visibility
        || !matches!(property.origin, crate::ir::IrPropertyOrigin::Declaration)
    {
        return None;
    }
    let field = property.backing_field?;
    let parameter = class
        .ctor_args
        .iter()
        .position(|argument| argument.field_index == Some(field));
    let initializer = match (parameter, property.initializer) {
        (Some(parameter), None) => FieldInitializer::Parameter(parameter),
        (None, Some(initializer)) => {
            let (body, expression) = expression_body(scope, initializer)?;
            FieldInitializer::Expression(body, expression)
        }
        _ => return None,
    };
    let id = ir
        .local_property_layouts
        .iter()
        .find_map(|(id, layout)| match layout {
            IrLocalPropertyLayout::Member {
                owner,
                property: at,
                ..
            } if *owner == class.fq_name && *at as usize == index => Some(*id),
            _ => None,
        })?;
    let exports = facts.exports;
    let accessor = |setter: bool| -> Option<KlibAccessorIdSignature> {
        let operation = if setter {
            crate::backend::ExportedPropertyAccessor::Setter(id)
        } else {
            crate::backend::ExportedPropertyAccessor::Getter(id)
        };
        let Some((_, identity)) = exports
            .property_accessors()
            .iter()
            .find(|(exported, _)| *exported == operation)
        else {
            // A private property's accessor is declared by this file and exported by none.
            return scope.declarations.private_accessor(operation).cloned();
        };
        match &identity.declaration {
            KlibDeclarationSignature::Accessor(signature) => Some(signature.clone()),
            _ => None,
        }
    };
    let getter_signature = accessor(false)?;
    // A property a `vararg` parameter declares has the array type that parameter has.
    let ty = match parameter {
        Some(parameter) if class.ctor_args[parameter].is_vararg => property.ty.declared_vararg()?,
        _ => property.ty,
    };
    if !supported_type(ty, scope.type_parameters) {
        return None;
    }
    let (overridden_getters, overridden_setters) =
        overridden_accessors(ir, class, id, scope.declarations, facts)?;
    let modality = match modifiers.modality {
        crate::ir::IrPropertyModality::Final => 0,
        crate::ir::IrPropertyModality::Open => 1,
        _ => return None,
    };
    let setter = if property.is_var {
        Some(accessor(true)?)
    } else {
        None
    };
    let annotations = member_annotations(ir, class, property, id, parameter, true, facts)?;
    let field_annotations = super::annotation_ir::prepare_field(
        class
            .field_annotations
            .iter()
            .find(|annotations| annotations.field == property.name)
            .map(|field| &field.annotations),
        facts,
    )?;
    let accessor_annotations = super::annotation_ir::prepare_accessors(
        ir.accessor_annotations.get(&id),
        property.is_var,
        facts,
    )?;
    let mut prepared = default_property(
        DefaultAccessors {
            file_name,
            owner: Some(scope.parameters.first().copied()?),
            name: &property.name,
            ty,
            visibility: property.visibility,
            modality,
            getter: getter_signature,
            setter,
            overridden_getters,
            overridden_setters,
        },
        initializer,
        property.source_order,
    );
    prepared.annotations = annotations;
    prepared.set_field_annotations(field_annotations);
    prepared.set_accessor_annotations(accessor_annotations);
    Some(prepared)
}

/// The applications of annotations a member property's own declaration states. One that landed on
/// its field is written there when the property stores one (`field_written`), and otherwise keeps
/// the property from being written.
fn member_annotations(
    ir: &IrFile,
    class: &IrClass,
    property: &IrProperty,
    id: crate::fir::PropertyId,
    // The primary-constructor parameter that declares the property.
    parameter: Option<usize>,
    field_written: bool,
    facts: &BodyFacts<'_>,
) -> Option<Vec<super::annotation_ir::PreparedAnnotation>> {
    let own = class.property_annotations.iter().find(|annotations| {
        annotations.source_order == property.source_order && annotations.property == property.name
    });
    let field = class
        .field_annotations
        .iter()
        .find(|annotations| annotations.field == property.name);
    super::annotation_ir::prepare_property(
        &property.annotations,
        own.map(|own| &own.annotations),
        &[field
            .filter(|_| !field_written)
            .map(|field| &field.annotations)],
        ir.accessor_annotations.get(&id).map_or(0, |accessors| {
            accessors.getter.declared_applications().len()
                + accessors.setter.declared_applications().len()
                + accessors.setter_parameter.declared_applications().len()
        }) + field
            .filter(|_| field_written)
            .map_or(0, |field| field.annotations.declared_applications().len())
            // Those that landed on the constructor parameter are written there.
            + parameter
                .and_then(|parameter| class.ctor_param_annotations.get(parameter))
                .map_or(0, |annotations| annotations.declared_applications().len()),
        facts,
    )
}

/// A member `val` that stores nothing: one a getter body computes, or an abstract one (an
/// interface's, or an abstract class's) a subclass implements.
fn prepared_getter_only_property(
    ir: &IrFile,
    file_name: &str,
    class: &IrClass,
    index: usize,
    property: &IrProperty,
    scope: &BodyScope<'_>,
    facts: &BodyFacts<'_>,
) -> Option<PreparedProperty> {
    let modifiers = &property.modifiers;
    if modifiers.declared_setter
        || modifiers.delegated
        || modifiers.lateinit
        || modifiers.getter_inline
        || property.is_var
        || property.setter.is_some()
        || property.storage_ty.is_some()
        || property.delegate_field.is_some()
        || property.has_constant_initializer
        || property.initializer.is_some()
        || !property.context_params.is_empty()
        || !property.type_params.is_empty()
        || property.needs_access_bridge
        || property.visibility != Visibility::Public
        || property.setter_visibility != property.visibility
        || !matches!(property.origin, crate::ir::IrPropertyOrigin::Declaration)
    {
        return None;
    }
    let modality = match modifiers.modality {
        crate::ir::IrPropertyModality::Final => 0,
        crate::ir::IrPropertyModality::Open => 1,
        crate::ir::IrPropertyModality::Abstract => 2,
    };
    let id = ir
        .local_property_layouts
        .iter()
        .find_map(|(id, layout)| match layout {
            IrLocalPropertyLayout::Member {
                owner,
                property: at,
                ..
            } if *owner == class.fq_name && *at as usize == index => Some(*id),
            _ => None,
        })?;
    let ty = property.ty;
    if !supported_type(ty, scope.type_parameters) {
        return None;
    }
    let self_type = scope.parameters.first().copied()?;
    let exports = facts.exports;
    // A written getter is exported as the function its body was checked as; an abstract one has
    // no function, and its identity is the property's own.
    let written = property.getter.filter(|getter| {
        ir.functions
            .get(*getter as usize)
            .is_some_and(|f| f.body.is_some())
    });
    let signature = match written {
        Some(_) => super::body_tree::property_accessor(ir, exports, scope.declarations, id, false)?,
        None => match &exports.property_declaration(id)?.declaration {
            KlibDeclarationSignature::Accessor(signature) => {
                CallTarget::Accessor(signature.clone())
            }
            _ => return None,
        },
    };
    let CallTarget::Accessor(getter_signature) = &signature else {
        return None;
    };
    let property_signature = getter_signature.property().clone();
    let body = match written {
        Some(getter) => {
            let slots = [self_type];
            let scope = body_scope(ir, scope.declarations, facts, &slots, scope.type_parameters);
            Some(super::body_tree::function_body(
                &scope,
                ir.functions.get(getter as usize)?.body?,
            )?)
        }
        None => None,
    };
    let (overridden_getters, _) = overridden_accessors(ir, class, id, scope.declarations, facts)?;
    let visibility =
        crate::metadata::declaration_flags::declaration_visibility_bits(property.visibility) << 1;
    let getter = PreparedFunction {
        signature,
        name: format!("<get-{}>", property.name),
        // kotlinc marks an accessor without a written body as the compiler-supplied default one.
        origin: if written.is_some() {
            "DEFINED"
        } else {
            "DEFAULT_PROPERTY_ACCESSOR"
        },
        file_name: file_name.to_owned(),
        flags: visibility | (modality << 4),
        inline_only: false,
        prepared: None,
        dispatch_receiver: Some(self_type),
        parameters: Vec::new(),
        context_count: 0,
        extension_parameter: None,
        result: ty,
        type_parameters: Vec::new(),
        overridden: overridden_getters,
        source_order: None,
        annotations: Vec::new(),
        body,
    };
    // A declared getter owns its applications as a function; a default one, or one without a body,
    // states them as its property's accessor site. The setter sites cannot land on a getter-only
    // property.
    let accessors = ir.accessor_annotations.get(&id);
    if accessors.is_some_and(|accessors| {
        accessors.setter.declares_annotations() || accessors.setter_parameter.declares_annotations()
    }) {
        return None;
    }
    let getter_site = match written {
        Some(getter) => ir.function_annotations.get(&getter),
        None => accessors.map(|accessors| &accessors.getter),
    };
    let mut getter = getter;
    if let Some(site) = getter_site {
        getter.annotations = super::annotation_ir::prepare(site, facts)?;
    }
    let annotations = member_annotations(ir, class, property, id, None, false, facts)?;
    let mut prepared = getter_only_property(
        property_signature,
        &property.name,
        property.visibility,
        modality,
        ty,
        getter,
        property.source_order,
    );
    prepared.annotations = annotations;
    Some(prepared)
}

/// A member `val` delegated to a value its initializer computes, read through the getter that asks
/// the delegate for it.
fn prepared_delegated_property(
    ir: &IrFile,
    file_name: &str,
    class: &IrClass,
    index: usize,
    property: &IrProperty,
    scope: &BodyScope<'_>,
    facts: &BodyFacts<'_>,
) -> Option<PreparedProperty> {
    let modifiers = &property.modifiers;
    if modifiers.declared_setter
        || modifiers.lateinit
        || modifiers.getter_inline
        || property.is_var
        || property.setter.is_some()
        || property.backing_field.is_some()
        || property.storage_ty.is_some()
        || property.initializer.is_some()
        || !property.context_params.is_empty()
        || !property.type_params.is_empty()
        || property.needs_access_bridge
        || property.visibility != Visibility::Public
        || property.setter_visibility != property.visibility
        || !matches!(property.origin, crate::ir::IrPropertyOrigin::Declaration)
    {
        return None;
    }
    let modality = match modifiers.modality {
        crate::ir::IrPropertyModality::Final => 0,
        crate::ir::IrPropertyModality::Open => 1,
        crate::ir::IrPropertyModality::Abstract => return None,
    };
    let field = property.delegate_field?;
    let delegate = class.fields.get(field as usize)?.ty;
    let id = ir
        .local_property_layouts
        .iter()
        .find_map(|(id, layout)| match layout {
            IrLocalPropertyLayout::Member {
                owner,
                property: at,
                ..
            } if *owner == class.fq_name && *at as usize == index => Some(*id),
            _ => None,
        })?;
    let ty = property.ty;
    if !supported_type(ty, scope.type_parameters)
        || !supported_type(delegate, scope.type_parameters)
    {
        return None;
    }
    let self_type = scope.parameters.first().copied()?;
    // The delegate is the value the class's initialization stores in the `$delegate` field.
    let class_id = ir.class_id_by_name(class.fq_name)?;
    let init_body = class.init_body?;
    let IrExpr::Block { stmts, .. } = ir.expr(init_body) else {
        return None;
    };
    let initializer = stmts
        .iter()
        .find_map(|statement| match ir.expr(*statement) {
            IrExpr::SetField {
                receiver,
                class: owner,
                index: stored,
                value,
            } if *owner == class_id
                && *stored == field
                && matches!(ir.expr(*receiver), IrExpr::GetValue(0)) =>
            {
                Some(*value)
            }
            _ => None,
        })?;
    let (initializer_body, initializer) = expression_body(scope, initializer)?;
    let getter_function = ir.functions.get(property.getter? as usize)?;
    let signature =
        super::body_tree::property_accessor(ir, facts.exports, scope.declarations, id, false)?;
    let CallTarget::Accessor(getter_signature) = &signature else {
        return None;
    };
    let property_signature = getter_signature.property().clone();
    let slots = [self_type];
    let getter_scope = body_scope(ir, scope.declarations, facts, &slots, scope.type_parameters);
    let body = super::body_tree::function_body(&getter_scope, getter_function.body?)?;
    let (overridden_getters, _) = overridden_accessors(ir, class, id, scope.declarations, facts)?;
    let visibility =
        crate::metadata::declaration_flags::declaration_visibility_bits(property.visibility) << 1;
    let getter = PreparedFunction {
        signature,
        name: format!("<get-{}>", property.name),
        origin: "DELEGATED_PROPERTY_ACCESSOR",
        file_name: file_name.to_owned(),
        flags: visibility | (modality << 4),
        inline_only: false,
        prepared: None,
        dispatch_receiver: Some(self_type),
        parameters: Vec::new(),
        context_count: 0,
        extension_parameter: None,
        result: ty,
        type_parameters: Vec::new(),
        overridden: overridden_getters,
        source_order: None,
        annotations: Vec::new(),
        body: Some(body),
    };
    // A delegated property's own record lists none of the applications it states
    // (`IrProperty::annotations` is empty), so the count `member_annotations` checks cannot hold:
    // the applications on the property and its getter are each read from the site they landed on.
    // `@delegate:` is not a use-site the parser keeps yet.
    let annotations = class
        .property_annotations
        .iter()
        .find(|annotations| {
            annotations.source_order == property.source_order
                && annotations.property == property.name
        })
        .map_or_else(
            || Some(Vec::new()),
            |own| super::annotation_ir::prepare(&own.annotations, facts),
        )?;
    let mut prepared = delegated_property(DelegatedProperty {
        signature: property_signature,
        name: &property.name,
        visibility: property.visibility,
        modality,
        ty,
        delegate,
        initializer: FieldInitializer::Expression(initializer_body, initializer),
        getter,
        source_order: property.source_order,
    });
    let accessor_annotations =
        super::annotation_ir::prepare_accessors(ir.accessor_annotations.get(&id), false, facts)?;
    prepared.annotations = annotations;
    prepared.set_accessor_annotations(accessor_annotations);
    Some(prepared)
}

/// The accessors of the direct supertypes' properties that the getter and the setter of `property`
/// override, as kotlinc names them. A setter overrides only a `var`'s setter. `None` when an
/// overridden accessor has no identity this writer can name.
fn overridden_accessors(
    ir: &IrFile,
    class: &IrClass,
    property: crate::fir::PropertyId,
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
) -> Option<(Vec<CallTarget>, Vec<CallTarget>)> {
    let mut getters = Vec::new();
    let mut setters = Vec::new();
    let edges = ir.property_overrides.values().flatten().filter(|edge| {
        edge.implementation.checked() == Some(ResolvedPropertyOverrideTarget::Module(property))
    });
    for edge in edges {
        if edge.implementation_getter.is_some() || edge.implementation_setter.is_some() {
            return None;
        }
        let accessor = |setter: bool| -> Option<KlibAccessorIdSignature> {
            let target = match edge.overridden {
                ResolvedPropertyOverrideTarget::Module(overridden) => {
                    property_accessor(ir, facts.exports, declarations, overridden, setter)?
                }
                // An external edge names the overridden getter; its setter is not named yet.
                ResolvedPropertyOverrideTarget::External(getter) => {
                    if setter {
                        return None;
                    }
                    let accessor = getter;
                    match &facts
                        .callables
                        .callable(accessor)?
                        .dependency_callable
                        .as_ref()?
                        .declaration
                    {
                        KlibDeclarationSignature::Accessor(signature) => {
                            CallTarget::Accessor(signature.clone())
                        }
                        _ => return None,
                    }
                }
            };
            match target {
                CallTarget::Accessor(signature) => Some(signature),
                CallTarget::Public(_)
                | CallTarget::FilePrivate(_)
                | CallTarget::Module { .. }
                | CallTarget::ModuleConstructor { .. } => None,
            }
        };
        let names = super::inline_ir::inherited_names(ir, facts, class, edge.overridden_owner)?;
        let record = |signature: KlibAccessorIdSignature, into: &mut Vec<CallTarget>| {
            for name in &names {
                let named = CallTarget::Accessor(match name {
                    None => signature.clone(),
                    Some(supertype) => signature.as_member_of(supertype)?,
                });
                if !into.contains(&named) {
                    into.push(named);
                }
            }
            Some(())
        };
        record(accessor(false)?, &mut getters)?;
        if edge.overridden_setter_value.is_some() {
            record(accessor(true)?, &mut setters)?;
        }
    }
    Some((getters, setters))
}

impl PreparedClass {
    /// The class's place among its file's declarations, shared with functions.
    pub(super) fn source_order(&self) -> u32 {
        self.source_order
    }

    /// Whether the bodies of the class's members link to the module's other files.
    pub(super) fn links(&self, module: &ModuleFunctions) -> bool {
        super::annotation_ir::all_link(&self.annotations, module)
            && self.members.iter().all(|member| match member {
                PreparedMember::Constructor(constructor) => constructor.body.links(module),
                PreparedMember::Property(property) => property.links(module),
                PreparedMember::Function(function) => function.links(module),
                PreparedMember::Initializer(body) => body.links(module),
                PreparedMember::Class(nested) => nested.links(module),
                PreparedMember::EnumEntry(entry) => entry.initializer.links(module),
                PreparedMember::EnumMembers(_) => true,
            })
    }
}

/// Writes classes into one file's tables.
pub(super) struct ClassWriter<'w> {
    writer: &'w mut FileWriter,
}

impl<'w> ClassWriter<'w> {
    pub(super) fn new(writer: &'w mut FileWriter) -> Self {
        Self { writer }
    }

    /// The class's `IrDeclaration`, keyed by its signature's table index.
    pub(super) fn class(mut self, class: &PreparedClass) -> (u32, Vec<u8>) {
        let tables = &mut self.writer.tables;
        let signature = tables.public_signature(&class.signature);
        let type_parameters = (0..class.type_parameters.len())
            .map(|index| {
                let signature = tables.type_parameter_signature(signature, index);
                symbol(signature, TYPE_PARAMETER_SYMBOL)
            })
            .collect::<Vec<_>>();
        let scope = class
            .type_parameters
            .iter()
            .zip(&type_parameters)
            .map(|(parameter, symbol)| (parameter.ty, *symbol))
            .collect::<Vec<_>>();
        // The members' types name the class's type parameters beside their own.
        tables.class_parameters = scope.clone();
        let mut base = Pb::new();
        base.field_varint(1, symbol(signature, CLASS_SYMBOL));
        base.field_varint(2, u64::from(tables.string("DEFINED")));
        base.field_varint(4, class.flags);
        for annotation in &class.annotations {
            let encoded =
                BodyEncoder::new(tables, 0, &[], &[]).annotation(&annotation.body, annotation.call);
            base.repeated_message(5, &encoded);
        }
        let this_symbol = symbol(tables.local_signature(), RECEIVER_PARAMETER_SYMBOL);
        let this_receiver = self.parameter(
            "<this>",
            class.self_type,
            this_symbol,
            "INSTANCE_RECEIVER",
            &[],
        );
        let tables = &mut self.writer.tables;
        let name = tables.string(&class.name);
        let mut encoded = Pb::new();
        encoded.field_message(1, &base);
        encoded.field_varint(2, u64::from(name));
        encoded.field_message(3, &this_receiver);
        for (parameter, symbol) in class.type_parameters.iter().zip(&type_parameters) {
            let declaration = self.writer.type_parameter(parameter, *symbol, &scope);
            encoded.repeated_message(4, &declaration);
        }
        let mut primary_parameters = Vec::new();
        for member in &class.members {
            let member = match member {
                PreparedMember::Constructor(constructor) => self.constructor(
                    constructor,
                    class.self_type,
                    this_symbol,
                    &mut primary_parameters,
                ),
                PreparedMember::Property(property) => write_property(
                    self.writer,
                    property,
                    Some(&ClassInitializerScope {
                        this_symbol,
                        primary_parameters: &primary_parameters,
                    }),
                ),
                PreparedMember::Function(function) => {
                    let (_, declaration) = self.writer.function(function, Component::Main);
                    declaration
                }
                PreparedMember::Initializer(body) => {
                    self.initializer(body, this_symbol, &primary_parameters)
                }
                PreparedMember::EnumEntry(entry) => self.enum_entry(entry),
                PreparedMember::EnumMembers(members) => {
                    for declaration in members.declarations(self.writer) {
                        encoded.field_bytes(5, &declaration);
                    }
                    continue;
                }
                PreparedMember::Class(nested) => {
                    // The nested class sets its own member scope and clears it; this class's
                    // resumes for the members after it.
                    let (_, declaration) = ClassWriter::new(self.writer).class(nested);
                    self.writer.tables.class_parameters = scope.clone();
                    declaration
                }
            };
            encoded.field_bytes(5, &member);
        }
        let supertypes = class
            .supertypes
            .iter()
            .map(|ty| u64::from(self.writer.tables.ty(*ty, &[])))
            .collect::<Vec<_>>();
        encoded.field_packed_varints(6, &supertypes);
        if let Some((property, ty)) = &class.value_representation {
            let tables = &mut self.writer.tables;
            let mut representation = Pb::new();
            representation.field_varint(1, u64::from(tables.string(property)));
            representation.field_varint(2, u64::from(tables.ty(*ty, &[])));
            encoded.field_message(7, &representation);
        }
        self.writer.tables.class_parameters.clear();
        let mut declaration = Pb::new();
        declaration.field_message(2, &encoded);
        (signature, declaration.canonical().into_bytes())
    }

    fn parameter(
        &mut self,
        name: &str,
        ty: Ty,
        symbol: u64,
        origin: &str,
        annotations: &[super::annotation_ir::PreparedAnnotation],
    ) -> Pb {
        let mut base = Pb::new();
        base.field_varint(1, symbol);
        base.field_varint(2, u64::from(self.writer.tables.string(origin)));
        base.field_varint(4, 0);
        for annotation in annotations {
            let encoded = self.writer.annotation(annotation, symbol);
            base.repeated_message(5, &encoded);
        }
        let tables = &mut self.writer.tables;
        let ty = tables.ty(ty, &[]);
        let name = tables.string(name);
        let mut parameter = Pb::new();
        parameter.field_message(1, &base);
        parameter.field_varint(2, lattice(name, ty));
        parameter
    }

    fn constructor(
        &mut self,
        constructor: &PreparedConstructor,
        self_type: Ty,
        this_symbol: u64,
        primary_parameters: &mut Vec<(u64, Ty)>,
    ) -> Vec<u8> {
        let tables = &mut self.writer.tables;
        let signature = tables.public_signature(&constructor.signature);
        let declaration_symbol = symbol(signature, CONSTRUCTOR_SYMBOL);
        let mut base = Pb::new();
        base.field_varint(1, declaration_symbol);
        base.field_varint(2, u64::from(tables.string("DEFINED")));
        base.field_varint(4, constructor.flags);
        let name = tables.string("<init>");
        let result = tables.ty(self_type, &[]);
        let mut function_base = Pb::new();
        function_base.field_message(1, &base);
        function_base.field_varint(2, lattice(name, result));
        let mut slots = vec![this_symbol];
        for (_, ty) in &constructor.parameters {
            let parameter_symbol =
                symbol(self.writer.tables.local_signature(), VALUE_PARAMETER_SYMBOL);
            slots.push(parameter_symbol);
            if constructor.primary {
                primary_parameters.push((parameter_symbol, *ty));
            }
        }
        for (index, (name, ty)) in constructor.parameters.iter().enumerate() {
            let mut parameter = self.parameter(
                name,
                *ty,
                slots[index + 1],
                "DEFINED",
                &constructor.parameter_annotations[index],
            );
            if let Some((_, element)) = constructor.vararg.filter(|(at, _)| *at == index) {
                let element = self.writer.tables.ty(element, &[]);
                parameter.field_varint(3, u64::from(element));
            }
            if let Some(default) = &constructor.defaults[index] {
                let default =
                    self.writer
                        .parameter_default(default, declaration_symbol, &slots, &[]);
                parameter.field_varint(4, u64::from(default));
            }
            function_base.repeated_message(6, &parameter);
        }
        let body = BodyEncoder::new(&mut self.writer.tables, declaration_symbol, &slots, &[])
            .block_body(&constructor.body);
        function_base.field_varint(7, u64::from(body));
        let mut encoded = Pb::new();
        encoded.field_message(1, &function_base);
        let mut declaration = Pb::new();
        declaration.field_message(3, &encoded);
        declaration.canonical().into_bytes()
    }

    /// A constant of an enum class as an `IrEnumEntry`, initialized by its call of the enum's
    /// constructor.
    fn enum_entry(&mut self, entry: &PreparedEnumEntry) -> Vec<u8> {
        let tables = &mut self.writer.tables;
        let declared = tables.enum_entry_symbol(entry.classifier, &entry.name);
        let mut base = Pb::new();
        base.field_varint(1, declared);
        base.field_varint(2, u64::from(tables.string("DEFINED")));
        let name = tables.string(&entry.name);
        let initializer = BodyEncoder::new(tables, declared, &[], &[])
            .expression_body(&entry.initializer, entry.call);
        let mut encoded = Pb::new();
        encoded.field_message(1, &base);
        encoded.field_varint(2, u64::from(name));
        encoded.field_varint(3, u64::from(initializer));
        let mut declaration = Pb::new();
        declaration.field_message(4, &encoded);
        declaration.canonical().into_bytes()
    }

    /// An `init { … }` block as an `IrAnonymousInit`.
    fn initializer(
        &mut self,
        body: &FunctionBody,
        this_symbol: u64,
        primary_parameters: &[(u64, Ty)],
    ) -> Vec<u8> {
        let tables = &mut self.writer.tables;
        let declaration_symbol = symbol(tables.local_signature(), ANONYMOUS_INITIALIZER_SYMBOL);
        let mut base = Pb::new();
        base.field_varint(1, declaration_symbol);
        base.field_varint(2, u64::from(tables.string("DEFINED")));
        let slots = ClassInitializerScope {
            this_symbol,
            primary_parameters,
        }
        .slots();
        let body = BodyEncoder::new(tables, declaration_symbol, &slots, &[]).block_body(body);
        let mut encoded = Pb::new();
        encoded.field_message(1, &base);
        encoded.field_varint(2, u64::from(body));
        let mut declaration = Pb::new();
        declaration.field_message(1, &encoded);
        declaration.canonical().into_bytes()
    }
}
