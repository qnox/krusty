//! Backend-neutral synthesis of Kotlin data-class declarations.
//!
//! This consumes stable declaration/property identities and common-IR storage selected earlier in
//! the FIR sink. It never reads source syntax or performs member lookup.

use crate::fir::{DeclarationFlags, DeclarationId, DeclarationKind, ResolvedModuleIndex};
use crate::ir::{
    ClassId, ExprId, FnParamInfo, IrBinOp, IrDataClassMemberRole, IrExpr, IrFile, IrTypeOp,
};
use crate::types::Ty;

use super::equals_guards::{identity_and_type_guards, return_guard};
use super::FirFileLoweringFailure;

pub(super) fn finalize_data_classes(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let mut classifiers = ir
        .checked_classifier_classes
        .keys()
        .copied()
        .collect::<Vec<_>>();
    classifiers.sort_by_key(|declaration| declaration.raw());
    for declaration in classifiers {
        let Some(anchor) = index.declaration_anchor(declaration) else {
            continue;
        };
        let Some(header) = index.declaration_header(declaration) else {
            continue;
        };
        // An abstract or sealed value class publishes `FULL_VALUE` but has no constructor
        // properties and no generated trio. Only a final one, like a data class, synthesizes
        // `equals`/`hashCode`/`toString`.
        let structural = header.flags.has(DeclarationFlags::DATA)
            || ((header.flags.has(DeclarationFlags::FULL_VALUE)
                || header.flags.has(DeclarationFlags::VALUE))
                && header.flags.has(DeclarationFlags::FINAL));
        if anchor.kind != DeclarationKind::Classifier || !structural {
            continue;
        }
        let Some(class) = ir.checked_classifier_classes.get(&declaration).copied() else {
            continue;
        };
        // kotlinc reads the properties through their getters when the class is not final, which
        // only a compiler plugin (all-open) makes a data class, and from their fields otherwise.
        let through_getters = !header.flags.has(DeclarationFlags::FINAL);
        let fields = data_property_fields(index, declaration, class, through_getters, ir)?;
        if header.flags.has(DeclarationFlags::DATA)
            && !header.flags.has(DeclarationFlags::SINGLETON)
        {
            synthesize_components_and_copy(index, declaration, class, &fields, ir)?;
        }
        synthesize_to_string(index, declaration, class, &fields, ir)?;
        synthesize_hash_code(index, declaration, class, &fields, ir)?;
        let value_class = header.flags.has(DeclarationFlags::VALUE)
            || header.flags.has(DeclarationFlags::FULL_VALUE);
        synthesize_equals(index, declaration, class, &fields, value_class, ir)?;
    }
    Ok(())
}

fn data_property_fields(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    class: ClassId,
    through_getters: bool,
    ir: &IrFile,
) -> Result<Vec<DataField>, FirFileLoweringFailure> {
    let mut properties =
        ir.checked_properties
            .values()
            .filter(|property| {
                property.class == Some(class)
                    && property.flags.has(DeclarationFlags::PROPERTY_PARAMETER)
            })
            .filter_map(|property| {
                let anchor = index.declaration_anchor(property.declaration)?;
                let declared = ir.classes[class as usize]
                    .properties
                    .iter()
                    .find(|candidate| candidate.name == property.name)?;
                let field_index = declared.backing_field?;
                let field = &ir.classes[class as usize].fields[field_index as usize];
                Some((
                    anchor.sibling,
                    DataField {
                        index: field_index,
                        name: property.name.clone(),
                        ty: field.ty,
                        nullable_parameter: !is_definitely_non_null_parameter(declared.ty)
                            && field.type_param.as_deref().is_some_and(|parameter| {
                                parameter_admits_null(ir, class, parameter)
                            }),
                        getter: through_getters.then_some(declared.ty),
                    },
                ))
            })
            .collect::<Vec<_>>();
    let expected = ir
        .checked_properties
        .values()
        .filter(|property| {
            property.class == Some(class)
                && property.flags.has(DeclarationFlags::PROPERTY_PARAMETER)
        })
        .count();
    if properties.len() != expected {
        return Err(FirFileLoweringFailure::MissingClassifier(declaration));
    }
    properties.sort_by_key(|(ordinal, _)| *ordinal);
    Ok(properties.into_iter().map(|(_, field)| field).collect())
}

/// Whether the property is typed by a type parameter at a bound that excludes `null`, as
/// `T & Any` is.
fn is_definitely_non_null_parameter(ty: Ty) -> bool {
    ty.is_ty_param() && !ty.upper_bound_admits_null()
}

/// Whether a class type parameter admits `null`: when any of its bounds does (`T : Any?`), or it
/// has none and is bounded by `Any?`. `T : Any` and `T : Box<J>` exclude it.
fn parameter_admits_null(ir: &IrFile, class: ClassId, parameter: &str) -> bool {
    let mut bounds = ir.classes[class as usize]
        .type_param_bounds
        .iter()
        .filter(|(name, _)| name == parameter)
        .map(|(_, bound)| bound)
        .peekable();
    bounds.peek().is_none() || bounds.any(|bound| bound.upper_bound_admits_null())
}

#[derive(Clone)]
struct DataField {
    index: u32,
    name: String,
    ty: Ty,
    /// The property is typed by a class type parameter that admits `null` (see
    /// [`parameter_admits_null`]), so its generated members guard the value.
    nullable_parameter: bool,
    /// The property's type when generated members read it through its getter rather than its
    /// field.
    getter: Option<Ty>,
}

impl DataField {
    /// Read this property of `receiver`, an instance of `class`.
    fn read(&self, ir: &mut IrFile, class: ClassId, receiver: ExprId) -> ExprId {
        let read = match self.getter {
            Some(ty) => {
                let owner = ir.classes[class as usize].fq_name_id();
                ir.add_expr(IrExpr::PropertyRead {
                    receiver: Some(receiver),
                    owner,
                    name: self.name.clone(),
                    ty,
                    interface: false,
                    operation: None,
                    declaration: None,
                })
            }
            None => ir.add_expr(IrExpr::GetField {
                receiver,
                class,
                index: self.index,
            }),
        };
        // Generated members have no source FIR expression whose finalization can attach this
        // fact. Equality, hashing, and rendering still operate on the declared Kotlin field type,
        // independently of the backend carrier or getter realization.
        ir.set_logical_type(read, self.ty);
        read
    }
}

enum GeneratedMethod {
    Present(u32),
    Suppressed,
}

fn generated_method(
    index: &ResolvedModuleIndex,
    owner: DeclarationId,
    name: &str,
    ir: &IrFile,
) -> Option<GeneratedMethod> {
    let declaration = generated_declaration(index, owner, name)?;
    if index.is_suppressed_generated_callable(declaration) {
        return Some(GeneratedMethod::Suppressed);
    }
    index
        .callable_for_declaration(declaration)
        .and_then(|callable| ir.checked_callable_functions.get(&callable.id).copied())
        .map(GeneratedMethod::Present)
}

/// The class's anchored compiler-generated function declaration of that name.
fn generated_declaration(
    index: &ResolvedModuleIndex,
    owner: DeclarationId,
    name: &str,
) -> Option<DeclarationId> {
    index
        .owned_declarations(owner)
        .iter()
        .copied()
        .find(|&declaration| {
            index.declaration_header(declaration).is_some_and(|header| {
                header.kind == DeclarationKind::Function
                    && header.flags.has(DeclarationFlags::COMPILER_GENERATED)
            }) && index.declaration_anchor(declaration).is_some()
                && index.declaration_name(declaration) == Some(name)
        })
}

/// The equality bound signature collection published on the class's generated `equals`.
fn generated_equality_bound(
    index: &ResolvedModuleIndex,
    owner: DeclarationId,
) -> Option<crate::types::Ty> {
    let declaration = generated_declaration(index, owner, "equals")?;
    let callable = index.callable_for_declaration(declaration)?;
    index
        .callable_equality_bound(callable.id)
        .map(|bound| bound.get())
}

fn synthesize_components_and_copy(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    class: ClassId,
    fields: &[DataField],
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    for (ordinal, field) in fields.iter().enumerate() {
        let name = format!("component{}", ordinal + 1);
        let function = match generated_method(index, declaration, &name, ir) {
            Some(GeneratedMethod::Present(function)) => function,
            Some(GeneratedMethod::Suppressed) | None => {
                return Err(FirFileLoweringFailure::MissingCallable(declaration));
            }
        };
        let owner = ir.classes[class as usize].fq_name_id();
        ir.record_data_class_member(
            owner,
            IrDataClassMemberRole::Component(ordinal as u32),
            function,
        );
        let this = ir.add_expr(IrExpr::GetValue(0));
        let value = field.read(ir, class, this);
        let returned = ir.add_expr(IrExpr::Return(Some(value)));
        ir.functions[function as usize].body = Some(ir.add_expr(IrExpr::Block {
            stmts: vec![returned],
            value: None,
        }));
    }

    let copy = match generated_method(index, declaration, "copy", ir) {
        Some(GeneratedMethod::Present(function)) => function,
        Some(GeneratedMethod::Suppressed) | None => {
            return Err(FirFileLoweringFailure::MissingCallable(declaration));
        }
    };
    let owner = ir.classes[class as usize].fq_name_id();
    ir.record_data_class_member(owner, IrDataClassMemberRole::Copy, copy);
    // Constructor parameters and copy parameters use the same checked backing fields. A
    // constructor can have synthetic leading arguments that have no corresponding copy slot.
    let constructor = &ir.classes[class as usize];
    if !constructor.ctor_param_annotations.is_empty() {
        let annotations = fields
            .iter()
            .map(|field| {
                constructor
                    .ctor_args
                    .iter()
                    .position(|argument| argument.field_index == Some(field.index))
                    .and_then(|parameter| constructor.ctor_param_annotations.get(parameter))
                    .cloned()
                    .unwrap_or_default()
            })
            .collect();
        ir.declared_parameters_mut(copy).annotations = annotations;
    }
    let capture_count = ir.classes[class as usize].constructor_prefix_count;
    let mut args = Vec::with_capacity(capture_count as usize + fields.len());
    for field in 0..capture_count {
        let this = ir.add_expr(IrExpr::GetValue(0));
        args.push(ir.add_expr(IrExpr::GetField {
            receiver: this,
            class,
            index: field,
        }));
    }
    args.extend((0..fields.len()).map(|ordinal| ir.add_expr(IrExpr::GetValue(ordinal as u32 + 1))));
    let constructed = ir.add_expr(IrExpr::New {
        internal: ir.classes[class as usize].fq_name_id(),
        args,
        ctor_params: None,
        declared_params: None,
        ctor_desc: None,
        external_target: None,
        defaults: Box::new([]),
        default_prefix_count: 0,
    });
    // `copy` calls the primary constructor; record that selection like a source construction's.
    let target = super::constructors::primary_constructor_declaration(index, declaration)
        .and_then(|primary| super::constructors::module_constructor_target(index, primary))
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    ir.construction_targets.insert(constructed, target);
    // The construction is part of the class's own body, so a private primary stays a direct call.
    ir.expression_owners.insert(constructed, owner);
    let returned = ir.add_expr(IrExpr::Return(Some(constructed)));
    ir.functions[copy as usize].body = Some(ir.add_expr(IrExpr::Block {
        stmts: vec![returned],
        value: None,
    }));
    let defaults = fields
        .iter()
        .map(|field| {
            let this = ir.add_expr(IrExpr::GetValue(0));
            Some(field.read(ir, class, this))
        })
        .collect();
    ir.facts_mut(copy).params = Some(FnParamInfo::source_defaults(
        fields.iter().map(|field| field.name.clone()).collect(),
        defaults,
    ));
    if !ir.method_visibility(copy).is_private() {
        ir.functions[copy as usize].param_checks = fields
            .iter()
            .map(|field| {
                (field.ty.is_reference()
                    && !field.ty.upper_bound_admits_null()
                    && !field.nullable_parameter)
                    .then_some(crate::ir::IrParameterCheck::NonNull)
            })
            .collect();
    }
    Ok(())
}

fn intrinsic(
    ir: &mut IrFile,
    operation: crate::ir::IrIntrinsic,
    args: Vec<ExprId>,
    ret: Ty,
) -> ExprId {
    ir.add_expr(IrExpr::Call {
        callee: Box::new(crate::ir::Callee::Intrinsic { operation, ret }),
        dispatch_receiver: None,
        args,
    })
}

fn synthesize_to_string(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    class: ClassId,
    fields: &[DataField],
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let function = match generated_method(index, declaration, "toString", ir) {
        Some(GeneratedMethod::Present(function)) => function,
        Some(GeneratedMethod::Suppressed) => return Ok(()),
        None if has_method(ir, class, "toString", 0) => return Ok(()),
        None => return Err(FirFileLoweringFailure::MissingCallable(declaration)),
    };
    let owner = ir.classes[class as usize].fq_name_id();
    ir.record_data_class_member(owner, IrDataClassMemberRole::ToString, function);
    // kotlinc names the class by its own declared name: a nested `C.IC1` prints `IC1(…)`, and a
    // backticked `Cash$Tag` keeps its `$`, which no segment of a member's binary name preserves.
    // A local class has no lexical declaration name; the last segment of its naming provenance is
    // the name it was declared with, whatever identity its executable scope gives it.
    let simple = match index.local_class_name_provenance(declaration) {
        Some(provenance) => provenance.segments.last().map(String::as_str),
        None => ir.classes[class as usize]
            .declaration_name
            .as_ref()
            .map(|name| name.name()),
    }
    .ok_or(FirFileLoweringFailure::MissingClassSourceQualifiedName(
        declaration,
    ))?
    .to_owned();
    let simple = simple.as_str();
    let singleton = ir.classes[class as usize].is_singleton();
    if singleton {
        let value = ir.add_expr(IrExpr::Const(crate::ir::IrConst::String(
            simple.to_owned().into(),
        )));
        let returned = ir.add_expr(IrExpr::Return(Some(value)));
        ir.functions[function as usize].body = Some(ir.add_expr(IrExpr::Block {
            stmts: vec![returned],
            value: None,
        }));
        ir.open_methods.insert(function);
        return Ok(());
    }
    let mut parts = Vec::new();
    let mut prefix = format!("{simple}(");
    for (ordinal, field) in fields.iter().enumerate() {
        if ordinal == 0 {
            prefix.push_str(&field.name);
            prefix.push('=');
            parts.push(ir.add_expr(IrExpr::Const(crate::ir::IrConst::String(
                prefix.clone().into(),
            ))));
        } else {
            parts.push(ir.add_expr(IrExpr::Const(crate::ir::IrConst::String(
                format!(", {}=", field.name).into(),
            ))));
        }
        let this = ir.add_expr(IrExpr::GetValue(0));
        let mut value = field.read(ir, class, this);
        // A NULLABLE array field renders its contents too — `A(x=[0, 1])` for an `Array<Int>?`
        // holding one, `A(x=null)` for one holding null. Asking `is_array` of the declared type
        // answers `false` for `Array<Int>?`, so the nullable field used to render by identity.
        // An unsigned array is a value class, rendered through its own `toString`.
        if field.ty.renders_array_contents() {
            value = intrinsic(
                ir,
                crate::ir::IrIntrinsic::GeneratedPropertyArrayToString { ty: field.ty },
                vec![value],
                Ty::String,
            );
        }
        parts.push(value);
    }
    if fields.is_empty() {
        parts.push(ir.add_expr(IrExpr::Const(crate::ir::IrConst::String(prefix.into()))));
    }
    parts.push(ir.add_expr(IrExpr::Const(crate::ir::IrConst::String(")".into()))));
    let value = ir.add_expr(IrExpr::StringConcat(
        parts,
        crate::ir::IrConcatForm::Template,
    ));
    let returned = ir.add_expr(IrExpr::Return(Some(value)));
    ir.functions[function as usize].body = Some(ir.add_expr(IrExpr::Block {
        stmts: vec![returned],
        value: None,
    }));
    ir.open_methods.insert(function);
    Ok(())
}

fn synthesize_hash_code(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    class: ClassId,
    fields: &[DataField],
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let function = match generated_method(index, declaration, "hashCode", ir) {
        Some(GeneratedMethod::Present(function)) => function,
        Some(GeneratedMethod::Suppressed) => return Ok(()),
        None if has_method(ir, class, "hashCode", 0) => return Ok(()),
        None => return Err(FirFileLoweringFailure::MissingCallable(declaration)),
    };
    let owner = ir.classes[class as usize].fq_name_id();
    ir.record_data_class_member(owner, IrDataClassMemberRole::HashCode, function);
    let hashes = fields
        .iter()
        .map(|field| field_hash(class, field, ir))
        .collect::<Vec<_>>();
    let mut statements = Vec::new();
    let value = match hashes.as_slice() {
        // A `data object` has no properties to fold, and kotlinc does not return 0 for it — every
        // data object would then hash alike. It returns the hash of the object's SOURCE qualified
        // name (`Origin.Owned`, dots for nesting) as a compile-time constant, which distinguishes
        // two singletons without giving either identity-dependent behaviour.
        // A `value object` is not data: like any full value class without properties it hashes to 0.
        [] if !ir.classes[class as usize].is_data => {
            ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(0)))
        }
        [] => {
            let source_name = ir.class_source_qualified_name(class).ok_or(
                FirFileLoweringFailure::MissingClassSourceQualifiedName(declaration),
            )?;
            let source_name = source_name.as_str().ok_or(
                FirFileLoweringFailure::MissingClassSourceQualifiedName(declaration),
            )?;
            let constant = java_string_hash(source_name);
            ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(constant)))
        }
        [hash] => *hash,
        [first, rest @ ..] => {
            const RESULT: u32 = 1;
            let result = ir.add_expr(IrExpr::Variable {
                index: RESULT,
                ty: Ty::Int,
                init: Some(*first),
                named: true,
            });
            ir.value_names.insert(result, "result".to_owned());
            statements.push(result);
            for hash in rest {
                let previous = ir.add_expr(IrExpr::GetValue(RESULT));
                let factor = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(31)));
                let multiplied = ir.add_arithmetic(IrBinOp::Mul, previous, factor, Ty::Int);
                let value = ir.add_arithmetic(IrBinOp::Add, multiplied, *hash, Ty::Int);
                statements.push(ir.add_expr(IrExpr::SetValue { var: RESULT, value }));
            }
            ir.add_expr(IrExpr::GetValue(RESULT))
        }
    };
    let returned = ir.add_expr(IrExpr::Return(Some(value)));
    statements.push(returned);
    ir.functions[function as usize].body = Some(ir.add_expr(IrExpr::Block {
        stmts: statements,
        value: None,
    }));
    ir.open_methods.insert(function);
    Ok(())
}

/// `java.lang.String.hashCode`, which is what a `data object`'s constant hash is computed with.
/// Specified (JLS 3.10.5 via `String`), so reproducing it is stable rather than a guess at a
/// particular JDK's behaviour.
fn java_string_hash(text: &str) -> i32 {
    text.chars()
        .flat_map(|character| {
            let mut units = [0u16; 2];
            character.encode_utf16(&mut units).to_vec()
        })
        .fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        })
}

fn field_hash(class: ClassId, field: &DataField, ir: &mut IrFile) -> ExprId {
    let read = |ir: &mut IrFile| {
        let this = ir.add_expr(IrExpr::GetValue(0));
        field.read(ir, class, this)
    };
    let value = read(ir);
    if !field.ty.is_nullable() && !field.nullable_parameter {
        return intrinsic(
            ir,
            crate::ir::IrIntrinsic::GeneratedPropertyHash { ty: field.ty },
            vec![value],
            Ty::Int,
        );
    }
    let null = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
    let is_null = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::RefEq, value, null));
    let zero = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(0)));
    let non_null = read(ir);
    let hash = intrinsic(
        ir,
        crate::ir::IrIntrinsic::GeneratedPropertyHash { ty: field.ty },
        vec![non_null],
        Ty::Int,
    );
    let combined = ir.add_expr(IrExpr::When {
        branches: vec![(Some(is_null), zero), (None, hash)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    ir.set_logical_type(combined, Ty::Int);
    combined
}

fn synthesize_equals(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    class: ClassId,
    fields: &[DataField],
    value_class: bool,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let function = match generated_method(index, declaration, "equals", ir) {
        Some(GeneratedMethod::Present(function)) => function,
        Some(GeneratedMethod::Suppressed) => return Ok(()),
        None if has_method(ir, class, "equals", 1) => return Ok(()),
        None => return Err(FirFileLoweringFailure::MissingCallable(declaration)),
    };
    let owner = ir.classes[class as usize].fq_name_id();
    ir.record_data_class_member(owner, IrDataClassMemberRole::Equals, function);
    // Under `StrictEquals` the generated `equals` carries its class as the equality bound, and
    // `@Metadata` records it so a consuming module narrows by it too.
    if let Some(bound) = generated_equality_bound(index, declaration) {
        ir.declared_parameters_mut(function).equality_bound =
            Some(crate::ir::IrEqualityBoundParameter { index: 0, bound });
    }
    let classifier = ir.classes[class as usize].fq_name_id();
    let mut statements = Vec::new();

    statements.extend(identity_and_type_guards(
        ir,
        0,
        1,
        Ty::obj_name(classifier),
        // A value class, inline or boxed, has no identity to compare: kotlinc's generated `equals`
        // starts at the type test.
        !value_class,
    ));

    const OTHER: u32 = 2;
    let other_value = ir.add_expr(IrExpr::GetValue(1));
    let cast = ir.add_expr(IrExpr::type_op(
        IrTypeOp::Cast,
        other_value,
        Ty::obj_name(classifier),
    ));
    if fields.is_empty() {
        // A `data object` has no property to compare, so nothing reads the narrowed value. kotlinc
        // still emits the `checkcast` -- it is the type test's own result -- and DISCARDS it rather
        // than binding a local no one loads.
        statements.push(cast);
    } else {
        statements.push(ir.add_expr(IrExpr::Variable {
            index: OTHER,
            ty: Ty::obj_name(classifier),
            init: Some(cast),
            named: false,
        }));
    }

    for field in fields {
        let this_value = ir.add_expr(IrExpr::GetValue(0));
        let left = field.read(ir, class, this_value);
        let other_value = ir.add_expr(IrExpr::GetValue(OTHER));
        let right = field.read(ir, class, other_value);
        let equal = if matches!(
            field.ty,
            Ty::Int | Ty::Short | Ty::Byte | Ty::Char | Ty::Boolean | Ty::Long
        ) {
            ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, left, right))
        } else {
            intrinsic(
                ir,
                crate::ir::IrIntrinsic::GeneratedPropertyEquals { ty: field.ty },
                vec![left, right],
                Ty::Boolean,
            )
        };
        // kotlinc's `irNotEquals`: the negation of the field equality.
        let different = ir.add_negation(equal);
        statements.push(return_guard(ir, different, false));
    }

    let result = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Boolean(true)));
    statements.push(ir.add_expr(IrExpr::Return(Some(result))));
    ir.functions[function as usize].body = Some(ir.add_expr(IrExpr::Block {
        stmts: statements,
        value: None,
    }));
    ir.open_methods.insert(function);
    Ok(())
}

fn has_method(ir: &IrFile, class: ClassId, name: &str, parameter_count: usize) -> bool {
    ir.classes[class as usize].methods.iter().any(|function| {
        let function = &ir.functions[*function as usize];
        function.name == name && function.params.len() == parameter_count
    })
}
