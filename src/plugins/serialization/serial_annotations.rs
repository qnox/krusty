//! The annotation instances a serial descriptor records: kotlinc constructs one for each
//! serial-info annotation on a serialized property and class and pushes it onto the descriptor.

use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{
    AnnoValue, AppliedAnnotation, ExprId, IrAnnotationConstruction, IrConst, IrConstructorTarget,
    IrExpr, IrFile,
};
use crate::libraries::AnnotationArgumentProvenance;
use crate::types::{AnnotationClassOrigin, AnnotationClassShape, AnnotationValue, Ty, TypeName};

use crate::plugins::PluginContext;

/// What an element an application leaves out takes.
enum ElementDefault {
    /// The checked default expression of an annotation class this file declares.
    Checked(ExprId),
    /// The value a dependency's declaration records.
    Recorded(AnnotationValue),
}

/// The constructor a construction of an annotation class selects.
#[derive(Clone, Copy)]
enum Constructor {
    /// The primary constructor of a class this file declares.
    Declared,
    /// A dependency's, under the identity its provider published.
    Dependency(Option<u32>),
}

struct Shape {
    members: Vec<(String, Ty)>,
    defaults: Vec<Option<ElementDefault>>,
    constructor: Constructor,
}

/// The shape of `annotation`: of this file's declaration, or as its provider recorded it.
fn shape_of(ir: &IrFile, ctx: &PluginContext, annotation: TypeName) -> Option<Shape> {
    if let Some(class) = ir
        .classes
        .iter()
        .find(|class| class.fq_name_id() == annotation)
    {
        let members = class
            .fields
            .iter()
            .map(|field| (field.name.clone(), field.ty))
            .collect::<Vec<_>>();
        let checked = ir.class_ctor_defaults_name(annotation);
        let defaults = (0..members.len())
            .map(|member| {
                checked
                    .and_then(|defaults| defaults.get(member).copied().flatten())
                    .map(ElementDefault::Checked)
            })
            .collect();
        return Some(Shape {
            members,
            defaults,
            constructor: Constructor::Declared,
        });
    }
    let shape = ctx.external_annotation_shape(annotation)?;
    Some(Shape {
        members: shape.members.clone(),
        defaults: shape
            .defaults
            .iter()
            .map(|default| default.clone().map(ElementDefault::Recorded))
            .collect(),
        constructor: match shape.origin {
            AnnotationClassOrigin::Module => Constructor::Declared,
            AnnotationClassOrigin::Dependency(identity) => Constructor::Dependency(identity),
        },
    })
}

/// The shapes of the annotation classes constructing `applied` can need and `ir` does not declare:
/// the applied ones and those their elements hold, transitively, through the classes `ir` declares
/// as well.
pub(crate) fn external_shapes(
    ir: &IrFile,
    applied: impl Iterator<Item = TypeName>,
    classifiers: &dyn crate::types::ClassifierFactSource,
) -> HashMap<TypeName, AnnotationClassShape> {
    let held = |ty: Ty| {
        let ty = ty.non_null();
        ty.array_read_elem().unwrap_or(ty).kotlin_class_internal()
    };
    let mut shapes = HashMap::default();
    let mut visited = HashSet::default();
    let mut pending = applied.collect::<Vec<_>>();
    while let Some(annotation) = pending.pop() {
        if !visited.insert(annotation) {
            continue;
        }
        if let Some(class) = ir
            .classes
            .iter()
            .find(|class| class.fq_name_id() == annotation)
        {
            if class.is_annotation {
                pending.extend(class.fields.iter().filter_map(|field| held(field.ty)));
            }
        } else if let Some(shape) = classifiers.annotation_class_shape(annotation) {
            pending.extend(shape.members.iter().filter_map(|&(_, ty)| held(ty)));
            shapes.insert(annotation, shape);
        }
    }
    shapes
}

/// Construct the annotation `application` states, in the code of `scope`. `None` when the
/// annotation class's shape, or an omitted element's default of a class this file declares, is not
/// known to this compilation.
pub(super) fn instance(
    ir: &mut IrFile,
    ctx: &PluginContext,
    application: &AppliedAnnotation,
    scope: TypeName,
) -> Option<ExprId> {
    let shape = shape_of(ir, ctx, application.internal)?;
    let mut stated = Vec::new();
    for (ordinal, (name, ty)) in shape.members.iter().enumerate() {
        if let Some((_, value)) = application.values.iter().find(|(given, _)| given == name) {
            stated.push((ordinal, expression(ir, ctx, value, *ty, scope)?));
        }
    }
    let instance = assemble(ir, ctx, application.internal, shape, stated, scope)?;
    // kotlinc attributes a construction to the line its application is written on.
    if application.source_line != 0 {
        ir.set_source_line(instance, application.source_line);
    }
    Some(instance)
}

/// The construction of `annotation` that supplies the `stated` elements, in member order, and
/// omits the rest.
fn assemble(
    ir: &mut IrFile,
    ctx: &PluginContext,
    annotation: TypeName,
    shape: Shape,
    stated: Vec<(usize, ExprId)>,
    scope: TypeName,
) -> Option<ExprId> {
    let (written, args): (Vec<usize>, Vec<ExprId>) = stated.into_iter().unzip();
    let omitted = (0..shape.members.len())
        .filter(|ordinal| !written.contains(ordinal))
        .collect::<Vec<_>>();
    let mut defaults = Vec::with_capacity(shape.defaults.len());
    for (ordinal, (default, (_, ty))) in shape.defaults.iter().zip(&shape.members).enumerate() {
        defaults.push(match default {
            Some(ElementDefault::Checked(expression)) => Some(*expression),
            Some(ElementDefault::Recorded(value)) => {
                let expression = recorded(ir, ctx, value, *ty, scope)?;
                let line = ir
                    .module_constructions
                    .copied_annotation_default_lines
                    .get(&annotation)
                    .and_then(|lines| lines.get(ordinal).copied().flatten());
                if let Some(line) = line {
                    ir.set_source_line(expression, line);
                }
                Some(expression)
            }
            None => None,
        });
    }
    // A dependency's constructor evaluates its own defaults, so their values need not be known
    // here; a construction of this module's class evaluates the declared one.
    if matches!(shape.constructor, Constructor::Declared)
        && omitted
            .iter()
            .any(|&ordinal| defaults.get(ordinal).is_none_or(Option::is_none))
    {
        return None;
    }
    let arguments =
        AnnotationArgumentProvenance::from_selected(shape.members.len(), &written, &omitted)?;
    Some(construction(
        ir,
        args,
        IrAnnotationConstruction {
            interface: annotation,
            members: shape.members,
            arguments,
            defaults,
            scopes: vec![Some(scope)],
            external: matches!(shape.constructor, Constructor::Dependency(_)),
        },
        shape.constructor,
    ))
}

/// Allocate the construction `shape` describes over the stated `args`, targeting `constructor` as
/// a source construction of the class would.
fn construction(
    ir: &mut IrFile,
    args: Vec<ExprId>,
    shape: IrAnnotationConstruction,
    constructor: Constructor,
) -> ExprId {
    let omitted = (0..shape.members.len() as u32)
        .filter(|&member| shape.arguments.omits(member))
        .collect::<Vec<_>>();
    let expression = ir.add_expr(IrExpr::New {
        internal: shape.interface,
        args,
        ctor_params: Some(shape.members.iter().map(|(_, ty)| *ty).collect()),
        declared_params: None,
        ctor_desc: None,
        external_target: None,
        defaults: omitted.into_boxed_slice(),
        default_prefix_count: 0,
    });
    match constructor {
        Constructor::Declared => {
            ir.construction_targets
                .insert(expression, IrConstructorTarget::UNRESTRICTED_PRIMARY);
            select_module_constructor(ir, expression, shape.interface);
        }
        Constructor::Dependency(Some(identity)) => {
            ir.target_dependency_constructor(expression, identity);
        }
        Constructor::Dependency(None) => {}
    }
    ir.annotation_constructions.insert(expression, shape);
    expression
}

/// Record the constructor a construction of another file's class selects, as a source
/// construction of it does.
fn select_module_constructor(ir: &mut IrFile, site: ExprId, annotation: TypeName) {
    let constructor = ir
        .module_constructions
        .records
        .iter()
        .find(|(_, record)| record.owner == annotation)
        .map(|(&constructor, _)| constructor);
    if let Some(constructor) = constructor {
        if ir.class_id_by_name(annotation).is_none() {
            ir.module_constructions.selected.insert(site, constructor);
        }
    }
}

fn array(ir: &mut IrFile, array_type: Ty, elements: Vec<ExprId>) -> ExprId {
    let spreads = vec![false; elements.len()];
    ir.add_expr(IrExpr::Vararg {
        array_type,
        spreads,
        elements,
        spreads_read_when_filled: Default::default(),
    })
}

/// A value an application states, as the expression that evaluates it.
fn expression(
    ir: &mut IrFile,
    ctx: &PluginContext,
    value: &AnnoValue,
    ty: Ty,
    scope: TypeName,
) -> Option<ExprId> {
    Some(match value {
        AnnoValue::Const(constant) => ir.add_expr(IrExpr::Const(constant.clone())),
        AnnoValue::Enum {
            classifier, name, ..
        } => ir.add_expr(IrExpr::EnumEntry {
            classifier: *classifier,
            name: name.as_str().into(),
            self_receiver: None,
        }),
        AnnoValue::Class(literal) => class_literal(ir, *literal)?,
        AnnoValue::Annotation(nested) => instance(ir, ctx, nested, scope)?,
        AnnoValue::Array(values) => {
            let element = ty.non_null().array_read_elem()?;
            let elements = values
                .iter()
                .map(|value| expression(ir, ctx, value, element, scope))
                .collect::<Option<Vec<_>>>()?;
            array(ir, ty, elements)
        }
    })
}

/// A dependency declaration's recorded default, as the expression that evaluates it.
fn recorded(
    ir: &mut IrFile,
    ctx: &PluginContext,
    value: &AnnotationValue,
    ty: Ty,
    scope: TypeName,
) -> Option<ExprId> {
    let constant = match value {
        AnnotationValue::Int(value) => IrConst::Int(*value),
        AnnotationValue::Byte(value) => IrConst::Int((*value).into()),
        AnnotationValue::Short(value) => IrConst::Int((*value).into()),
        AnnotationValue::Long(value) => IrConst::Long(*value),
        AnnotationValue::UByte(value) => IrConst::Int((*value).into()),
        AnnotationValue::UShort(value) => IrConst::Int((*value).into()),
        AnnotationValue::UInt(value) => IrConst::Int(*value as i32),
        AnnotationValue::ULong(value) => IrConst::Long(*value as i64),
        AnnotationValue::Float(value) => IrConst::Float(*value),
        AnnotationValue::Double(value) => IrConst::Double(*value),
        AnnotationValue::Boolean(value) => IrConst::Boolean(*value),
        AnnotationValue::Char(value) => IrConst::Char(*value),
        AnnotationValue::String(value) => IrConst::String(value.clone()),
        AnnotationValue::Enum(classifier, name) => {
            return Some(ir.add_expr(IrExpr::EnumEntry {
                classifier: *classifier,
                name: name.as_str().into(),
                self_receiver: None,
            }))
        }
        AnnotationValue::Class(literal) => return class_literal(ir, *literal),
        AnnotationValue::Array(values) => {
            let element = ty.non_null().array_read_elem()?;
            let elements = values
                .iter()
                .map(|value| recorded(ir, ctx, value, element, scope))
                .collect::<Option<Vec<_>>>()?;
            return Some(array(ir, ty, elements));
        }
        AnnotationValue::Annotation {
            internal, values, ..
        } => {
            let shape = shape_of(ir, ctx, *internal)?;
            let mut stated = Vec::new();
            for (ordinal, (name, ty)) in shape.members.iter().enumerate() {
                if let Some((_, value)) = values.iter().find(|(given, _)| given == name) {
                    stated.push((ordinal, recorded(ir, ctx, value, *ty, scope)?));
                }
            }
            return assemble(ir, ctx, *internal, shape, stated, scope);
        }
    };
    Some(ir.add_expr(IrExpr::Const(constant)))
}

fn class_literal(ir: &mut IrFile, literal: Ty) -> Option<ExprId> {
    literal.kotlin_class_internal()?;
    let expression = ir.add_expr(IrExpr::KClassLiteral {
        classifier: Some(literal),
        value: None,
        type_argument: literal.ty_param_name().is_some(),
    });
    ir.set_logical_type(
        expression,
        Ty::obj_args("kotlin/reflect/KClass", &[literal]),
    );
    Some(expression)
}
