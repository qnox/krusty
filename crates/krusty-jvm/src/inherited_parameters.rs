//! The parameters of a generic member as the class a call dispatches on inherits them.
//!
//! A class that extends `Base<V>` has every member of `Base` with the type arguments applied:
//! `f(t: T)` is `f(t: V)` in `class D : Base<V>()`. kotlinc adapts the arguments of a call through
//! `D` to that signature, while the function called is still `Base.f`, whose slot has the erased
//! type of `T`. For a value class `V` whose carrier has the slot's own type (`Object`, or the
//! bound of `T`), the call then passes the carrier where the function reads the box
//! ([`Quirk::JvmInheritedGenericParameterTakesObjectCarrier`]). Fixed, the call passes the box, as
//! a call through `Base<V>` does.

use krusty::backend::{BackendClassifierSource, CheckedBackendCallables};
use krusty::fx_hash::HashMap;
use krusty::ir::{Callee, ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::jvm::jvm_class_map::type_names_map_to_same_jvm_internal;
use krusty::kotlin_version::Quirk;
use krusty::types::{ty_subst_applied_arguments, Ty, TypeName};

/// A classifier's own type parameters and the supertypes it applies in terms of them.
struct Hierarchy {
    parameters: Vec<Box<str>>,
    supertypes: Vec<Ty>,
}

struct Inheritance<'a> {
    ir: &'a IrFile,
    classifiers: &'a dyn BackendClassifierSource,
}

impl Inheritance<'_> {
    /// The published facts of `class`, or its declaration in this file for a local class.
    fn hierarchy(&self, class: TypeName) -> Option<Hierarchy> {
        if let Some(fact) = self.classifiers.classifier(class) {
            return Some(Hierarchy {
                parameters: fact.own_type_parameter_keys.to_vec(),
                supertypes: fact.supertype_templates.to_vec(),
            });
        }
        let class = self
            .ir
            .classes
            .iter()
            .find(|candidate| candidate.fq_name_id() == class)?;
        Some(Hierarchy {
            parameters: class
                .type_params
                .iter()
                .map(|parameter| Box::from(parameter.as_str()))
                .collect(),
            supertypes: class.supertypes.clone(),
        })
    }

    /// `owner` as the declaration of `class` inherits it, with the names of `owner`'s own type
    /// parameters: `Base<V>` for `class D : Base<V>()`. `None` for `owner` itself.
    fn application(&self, class: TypeName, owner: TypeName) -> Option<(Vec<Box<str>>, Ty)> {
        if type_names_map_to_same_jvm_internal(class, owner) {
            return None;
        }
        let mut pending = self.hierarchy(class)?.supertypes;
        pending.reverse();
        let mut seen = Vec::new();
        while let Some(applied) = pending.pop() {
            let applied = applied.non_null();
            let Some(name) = applied.obj_internal() else {
                continue;
            };
            if seen.contains(&name) {
                continue;
            }
            seen.push(name);
            let Some(hierarchy) = self.hierarchy(name) else {
                continue;
            };
            if type_names_map_to_same_jvm_internal(name, owner) {
                return Some((hierarchy.parameters, applied));
            }
            let arguments = hierarchy
                .parameters
                .iter()
                .map(|parameter| parameter.to_string())
                .zip(applied.type_args().iter().copied())
                .collect::<HashMap<_, _>>();
            pending.extend(
                hierarchy
                    .supertypes
                    .iter()
                    .rev()
                    .map(|&template| ty_subst_applied_arguments(template, &arguments)),
            );
        }
        None
    }
}

/// The argument `applied` gives the type parameter `name` of its classifier.
fn argument_of(parameters: &[Box<str>], applied: Ty, name: &str) -> Option<Ty> {
    let position = parameters
        .iter()
        .position(|parameter| &**parameter == name)?;
    applied.type_args().get(position).copied()
}

/// One value passed to a member of `owner` through `class`, declared as `parameter`.
struct Passed {
    value: ExprId,
    parameter: Ty,
    class: TypeName,
    owner: TypeName,
}

/// The inherited type of each value a call passes to a type parameter of the class that declares the
/// member. The value-class pass, the next to run, adapts the value to it.
#[derive(Default)]
pub(super) struct InheritedParameters(HashMap<ExprId, Ty>);

impl InheritedParameters {
    pub(super) fn of(&self, value: ExprId) -> Option<Ty> {
        self.0.get(&value).copied()
    }
}

pub(super) fn plan(
    ir: &IrFile,
    classifiers: &dyn BackendClassifierSource,
    callables: &CheckedBackendCallables,
) -> InheritedParameters {
    if !ir
        .reference
        .has(Quirk::JvmInheritedGenericParameterTakesObjectCarrier)
    {
        return InheritedParameters::default();
    }
    let inheritance = Inheritance { ir, classifiers };
    let mut applications = HashMap::default();
    let mut planned = InheritedParameters::default();
    for passed in passed_values(ir, callables) {
        let Some(name) = passed.parameter.non_null().ty_param_name() else {
            continue;
        };
        let application = applications
            .entry((passed.class, passed.owner))
            .or_insert_with(|| inheritance.application(passed.class, passed.owner));
        let Some(argument) = application
            .as_ref()
            .and_then(|(parameters, applied)| argument_of(parameters, *applied, name))
        else {
            continue;
        };
        let inherited = if passed.parameter.is_nullable() {
            Ty::nullable(argument)
        } else {
            argument
        };
        let mut value = passed.value;
        planned.0.insert(value, inherited);
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = ir.expr(value)
        {
            value = *arg;
            planned.0.insert(value, inherited);
        }
    }
    planned
}

/// The arguments of every member call, and the value of every property write, that dispatches on a
/// class other than the member's own. An inline member has no slot: kotlinc copies its body, whose
/// parameter holds the box.
fn passed_values(ir: &IrFile, callables: &CheckedBackendCallables) -> Vec<Passed> {
    let mut passed = Vec::new();
    for (index, expression) in ir.exprs.iter().enumerate() {
        let id = index as ExprId;
        if ir.inline_call_sites.contains(&id)
            || ir.module_inline_calls.contains(&id)
            || ir.compiled_inline_call(id).is_some()
        {
            continue;
        }
        match expression {
            IrExpr::Call { callee, args, .. } => {
                let Callee::Virtual {
                    target: Some(target),
                    ..
                } = &**callee
                else {
                    continue;
                };
                let (Some(&class), Some(parameters), Some(owner)) = (
                    ir.dispatch_classes.get(&id),
                    ir.call_declared_params.get(&id),
                    crate::overridden_calls::virtual_target_declared_owner(ir, callables, target),
                ) else {
                    continue;
                };
                passed.extend(
                    args.iter()
                        .zip(parameters)
                        .map(|(&value, &parameter)| Passed {
                            value,
                            parameter,
                            class,
                            owner,
                        }),
                );
            }
            IrExpr::MethodCall {
                class: declaring,
                index,
                args,
                ..
            } => {
                let declaring = &ir.classes[*declaring as usize];
                let (Some(&class), Some(&function), Some(args)) = (
                    ir.dispatch_classes.get(&id),
                    declaring.methods.get(*index as usize),
                    args.iter().copied().collect::<Option<Vec<_>>>(),
                ) else {
                    continue;
                };
                let parameters = &ir.functions[function as usize].params;
                passed.extend(
                    args.into_iter()
                        .zip(parameters)
                        .map(|(value, &parameter)| Passed {
                            value,
                            parameter,
                            class,
                            owner: declaring.fq_name_id(),
                        }),
                );
            }
            IrExpr::PropertyWrite {
                owner,
                value,
                ty,
                operation,
                ..
            } => {
                let class = operation
                    .and_then(|operation| ir.dispatch_classes.get(&operation))
                    .or_else(|| ir.dispatch_classes.get(&id));
                if let Some(&class) = class {
                    passed.push(Passed {
                        value: *value,
                        parameter: *ty,
                        class,
                        owner: *owner,
                    });
                }
            }
            _ => {}
        }
    }
    passed
}
