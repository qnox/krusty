//! Republish annotation-constructor defaults once their checked bodies exist.
//!
//! Pass 1 first records only literals and object singletons. Enum entries, class literals, arrays,
//! and nested annotation instances become closed values here, after every file's default fragment
//! has been checked and before a later file's construction is lowered.

use crate::fx_hash::{HashMap, HashSet};
use crate::types::TyKind;

use crate::fir::{
    CallableId, DefaultArgumentStore, FirBody, FirCallArgument, FirConstant, FirConstructorTarget,
    FirConversion, FirConversionKind, FirExprId, FirExprKind, ResolvedModuleIndex, ResolvedTy,
};
use crate::libraries::DefaultValue;

pub(crate) fn publish_checked_annotation_defaults(
    index: &mut ResolvedModuleIndex,
    store: &DefaultArgumentStore,
) {
    publish_empty_parameterless_defaults(index);
    let callables = index.annotation_constructor_callables();
    let mut folder = Folder {
        index,
        store,
        memo: HashMap::default(),
        visiting: HashSet::default(),
    };
    let folded = callables
        .iter()
        .copied()
        .map(|callable| (callable, folder.defaults(callable)))
        .collect::<Vec<_>>();
    for (callable, defaults) in folded {
        index.replace_annotation_constructor_defaults(callable, defaults);
    }
}

/// A retained expect annotation may share its classifier identity with its actual. Its own
/// zero-parameter constructor still owns an empty defaults record.
fn publish_empty_parameterless_defaults(index: &mut ResolvedModuleIndex) {
    use crate::fir::{DeclarationFlags, DeclarationKind};

    let missing = index
        .callable_headers()
        .filter(|callable| {
            index.annotation_constructor_defaults(callable.id).is_none()
                && index
                    .declaration_header(callable.declaration)
                    .is_some_and(|header| header.kind == DeclarationKind::Constructor)
                && index
                    .signature(callable.declaration)
                    .is_some_and(|signature| signature.parameters.is_empty())
                && index
                    .declaration_anchor(callable.declaration)
                    .and_then(|anchor| anchor.owner)
                    .and_then(|owner| index.declaration_header(owner))
                    .is_some_and(|owner| owner.flags.has(DeclarationFlags::ANNOTATION_CLASS))
        })
        .map(|callable| callable.id)
        .collect::<Vec<_>>();
    for callable in missing {
        index.publish_annotation_constructor_defaults(callable, []);
    }
}

struct Folder<'a> {
    index: &'a ResolvedModuleIndex,
    store: &'a DefaultArgumentStore,
    memo: HashMap<CallableId, Vec<Option<DefaultValue>>>,
    visiting: HashSet<CallableId>,
}

impl Folder<'_> {
    fn defaults(&mut self, callable: CallableId) -> Vec<Option<DefaultValue>> {
        if let Some(done) = self.memo.get(&callable) {
            return done.clone();
        }
        let published = self
            .index
            .annotation_constructor_defaults(callable)
            .map(<[Option<DefaultValue>]>::to_vec)
            .unwrap_or_default();
        if !self.visiting.insert(callable) {
            return published;
        }
        let mut values = published;
        let bodies = self.store.bodies(callable).cloned().collect::<Vec<_>>();
        for body in &bodies {
            for default in body.default_values() {
                let Some(folded) = self.expression(body, default.value) else {
                    continue;
                };
                let Some(slot) = usize::try_from(default.parameter)
                    .ok()
                    .and_then(|parameter| values.get_mut(parameter))
                else {
                    continue;
                };
                *slot = Some(folded);
            }
        }
        self.visiting.remove(&callable);
        self.memo.insert(callable, values.clone());
        values
    }

    fn expression(&mut self, body: &FirBody, id: FirExprId) -> Option<DefaultValue> {
        let expression = body.expr(id)?.clone();
        match expression.kind {
            FirExprKind::Constant(constant) => Some(constant_value(constant)),
            FirExprKind::EnumEntry {
                classifier, name, ..
            } => Some(DefaultValue::EnumEntry {
                classifier,
                name: name.into_string(),
            }),
            FirExprKind::SingletonValue { classifier } => Some(DefaultValue::Object(classifier)),
            FirExprKind::ClassLiteral {
                classifier: Some(classifier),
                value: None,
            } => class_literal(classifier),
            FirExprKind::ArrayLiteral {
                array_type,
                elements,
                ..
            } => self.array(body, array_type, &elements),
            FirExprKind::AnnotationArray(elements) => {
                self.array_elements(body, expression.ty, &elements, &[])
            }
            FirExprKind::ImplicitConversion { value, conversion } => {
                if !keeps_closed_value(Some(conversion)) {
                    return None;
                }
                self.expression(body, value)
            }
            FirExprKind::ConstructorCall(call) => self.annotation_call(body, expression.ty, &call),
            _ => None,
        }
    }

    fn array(
        &mut self,
        body: &FirBody,
        array_type: ResolvedTy,
        elements: &[crate::fir::FirArrayElement],
    ) -> Option<DefaultValue> {
        if elements.iter().any(|element| element.spread) {
            return None;
        }
        let conversions = elements
            .iter()
            .map(|element| element.conversion)
            .collect::<Vec<_>>();
        let ids = elements
            .iter()
            .map(|element| element.value)
            .collect::<Vec<_>>();
        self.array_elements(body, array_type, &ids, &conversions)
    }

    fn array_elements(
        &mut self,
        body: &FirBody,
        array_type: ResolvedTy,
        elements: &[FirExprId],
        conversions: &[Option<FirConversion>],
    ) -> Option<DefaultValue> {
        if !conversions.is_empty() && conversions.len() != elements.len() {
            return None;
        }
        let mut folded = Vec::with_capacity(elements.len());
        for (index, element) in elements.iter().copied().enumerate() {
            let conversion = conversions.get(index).copied().flatten();
            if !keeps_closed_value(conversion) {
                return None;
            }
            folded.push(self.expression(body, element)?);
        }
        Some(DefaultValue::Array {
            array_type: array_type.get(),
            elements: folded,
        })
    }

    fn annotation_call(
        &mut self,
        body: &FirBody,
        ty: ResolvedTy,
        call: &crate::fir::FirConstructorCall,
    ) -> Option<DefaultValue> {
        if call.context_parameter_count != 0
            || call.outer_receiver.is_some()
            || call.external_capture_arguments.is_some()
        {
            return None;
        }
        let FirConstructorTarget::Module {
            declaration,
            annotation: Some(plan),
        } = &call.target
        else {
            return None;
        };
        let constructor = self.index.callable(*declaration)?.declaration;
        if plan.members.len() != plan.defaults.len() {
            return None;
        }
        let TyKind::Obj(classifier, _) = ty.get().kind() else {
            return None;
        };
        let seeded = self.defaults(*declaration);
        if seeded.len() != plan.members.len() {
            return None;
        }
        let defaults = seeded.clone();
        let mut values = seeded;
        for argument in call.arguments.iter() {
            match argument {
                FirCallArgument::Default { .. } => {}
                FirCallArgument::Expression {
                    parameter,
                    value,
                    conversion,
                } => {
                    if !keeps_closed_value(*conversion) {
                        return None;
                    }
                    let folded = self.expression(body, *value)?;
                    let slot = parameter_slot(&mut values, *parameter)?;
                    *slot = Some(folded);
                }
                FirCallArgument::Vararg {
                    parameter,
                    elements,
                    ..
                } => {
                    if elements
                        .iter()
                        .any(|element| element.spread || !keeps_closed_value(element.conversion))
                    {
                        return None;
                    }
                    let array_type = call.parameter_types.get(*parameter as usize)?.get();
                    let mut folded = Vec::with_capacity(elements.len());
                    for element in elements.iter() {
                        folded.push(self.expression(body, element.value)?);
                    }
                    let slot = parameter_slot(&mut values, *parameter)?;
                    *slot = Some(DefaultValue::Array {
                        array_type,
                        elements: folded,
                    });
                }
            }
        }
        let values = values.into_iter().collect::<Option<Vec<_>>>()?;
        let members = plan
            .members
            .iter()
            .map(|(name, ty)| (name.to_string(), ty.get()))
            .collect();
        Some(DefaultValue::Annotation {
            constructor: Some(constructor),
            classifier,
            members,
            values,
            defaults,
            arguments: plan.arguments.clone(),
        })
    }
}

fn parameter_slot(
    values: &mut [Option<DefaultValue>],
    parameter: u32,
) -> Option<&mut Option<DefaultValue>> {
    values.get_mut(usize::try_from(parameter).ok()?)
}

fn class_literal(classifier: ResolvedTy) -> Option<DefaultValue> {
    Some(DefaultValue::KClass(classifier.get()))
}

fn constant_value(constant: FirConstant) -> DefaultValue {
    match constant {
        FirConstant::Int(value) | FirConstant::UInt(value) => DefaultValue::Int(value),
        FirConstant::Long(value) | FirConstant::ULong(value) => DefaultValue::Long(value),
        FirConstant::Double(value) => DefaultValue::Double(value),
        FirConstant::Float(value) => DefaultValue::Float(value),
        FirConstant::Boolean(value) => DefaultValue::Bool(value),
        FirConstant::String(value) => DefaultValue::Str(value),
        FirConstant::Char(value) => DefaultValue::Char(value),
        FirConstant::Null => DefaultValue::Null,
    }
}

fn keeps_closed_value(conversion: Option<FirConversion>) -> bool {
    match conversion.map(|conversion| conversion.kind) {
        None => true,
        Some(FirConversionKind::NullabilityWidening { .. }) => true,
        Some(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_annotation_call_preserves_declaration_defaults_for_default_stubs() {
        let source = r#"
            annotation class Leaf(val tag: String = "leaf")
            annotation class Branch(val leaf: Leaf = Leaf(), val count: Int = 7)
            annotation class Root(val branch: Branch = Branch(count = 9))
        "#;
        let inputs = [crate::source::SourceInput::kotlin(source).with_file_stem("NestedDefaults")];
        let mut diagnostics = crate::diag::DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
            &crate::features::Session::default(),
            &mut diagnostics,
        );
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
        let module = analysis.streamed.expect("streamed module").module;
        let index = module.index();
        let root_defaults = index
            .annotation_constructor_callables()
            .into_iter()
            .find(|&callable| {
                index.callable(callable).and_then(|header| {
                    index
                        .declaration_anchor(header.declaration)
                        .and_then(|anchor| anchor.owner)
                        .and_then(|owner| index.declaration_name(owner))
                }) == Some("Root")
            })
            .and_then(|callable| index.annotation_constructor_defaults(callable))
            .expect("Root defaults");
        let [Some(DefaultValue::Annotation {
            constructor: outer_ctor,
            values,
            defaults,
            ..
        })] = root_defaults
        else {
            panic!("expected Root default to fold to DefaultValue::Annotation: {root_defaults:?}");
        };
        assert!(outer_ctor.is_some());
        assert_eq!(values.len(), 2);
        assert!(matches!(
            values[0],
            DefaultValue::Annotation {
                constructor: Some(_),
                ..
            }
        ));
        assert_eq!(values[1], DefaultValue::Int(9));
        assert!(matches!(
            defaults[0],
            Some(DefaultValue::Annotation {
                constructor: Some(_),
                ..
            })
        ));
        assert_eq!(defaults[1], Some(DefaultValue::Int(7)));
    }
}
