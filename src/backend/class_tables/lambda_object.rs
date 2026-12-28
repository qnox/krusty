//! The interface table of an object a lambda becomes when it is converted to a `fun interface`
//! of the module, read from the checked conversion and the module's interface numbers alone.
//!
//! The checker freezes the conversion's plan on [`IrSamTarget`]: every declaration the lambda
//! answers (the converted member's override family) and the inherited default each other member
//! takes. A target only places that plan: each number the interface implements holds the lambda
//! where the plan's converted member stands there, or the default the plan names. A number the
//! plan does not name (a property accessor, or a private member nothing overrides) holds the body
//! every implementor of the interface inherits, by the one rule interface tables use. Nothing reads
//! the interface's class table, so the object is built the same way whichever file of the module
//! declares the interface.

use crate::fir::{CallableId, PropertyId};
use crate::fx_hash::HashSet;
use crate::ir::{IrFile, IrSamMethod, IrSamTarget};
use crate::types::TypeName;

use super::module_interfaces::ModuleInterfaces;
use super::module_slots::PlanKey;
use super::planned_itable::{supplied, InterfaceEntry};
use super::{Slot, Unsupported};

/// What one number of the object holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LambdaEntry {
    /// The converted member, which the lambda answers with the member's own carriers.
    Lambda,
    /// A declaration the converted member overrides at other carriers (a generic parent's erased
    /// member), which the lambda answers at that declaration's carriers.
    LambdaAt(CallableId),
    /// A default body of this file, or a bridge to one.
    Body(Slot),
    /// A default body another file of the module declares, which that file defines under the
    /// member's module symbol.
    ModuleFunction(CallableId),
    /// A property accessor default another file of the module declares, which that file defines
    /// under the accessor's module symbol.
    ModuleAccessor { property: PropertyId, setter: bool },
}

/// An object a lambda becomes.
#[derive(Clone, Debug)]
pub struct LambdaObject {
    /// Every number the interface implements, ascending, with what it holds.
    pub entries: Vec<(u32, LambdaEntry)>,
    /// The module interfaces the object implements: the interface, then those it extends.
    pub interfaces: Vec<TypeName>,
    /// The converted member, or `None` for the `invoke` of a function type the interface extends.
    pub method: Option<CallableId>,
    /// The fixed class slot of `kotlin.Any`'s member the converted member redeclares.
    pub any_slot: Option<u32>,
    /// The object is also a function type's instance, called through the invoke slot every
    /// function value declares.
    pub function_invoke: bool,
    /// The function types whose `invoke` a default of this module answers, each as its arity
    /// (a suspend one's continuation included) and the default.
    pub function_defaults: Vec<(usize, CallableId)>,
}

/// Place the checked plan of `target` in the module's interface numbers, as file `ir` names
/// bodies.
pub fn lambda_object(
    ir: &IrFile,
    numbers: &ModuleInterfaces,
    target: &IrSamTarget,
) -> Result<LambdaObject, Unsupported> {
    let classifier = target.classifier;
    let qualified = || classifier.render().replace('/', ".");
    let interfaces = match numbers.interface(classifier) {
        Some(Ok(numbered)) => numbered.closure().to_vec(),
        Some(Err(reason)) => return Err(reason.to_owned()),
        None => {
            return Err(format!(
                "a functional interface declared outside this module (`{}`)",
                qualified()
            ))
        }
    };
    let method = match target.method_target {
        IrSamMethod::Module(callable) => Some(callable),
        IrSamMethod::FunctionTypeInvoke => None,
        IrSamMethod::External(_) => {
            return Err(format!(
                "a functional interface method declared outside this module (`{}`)",
                qualified()
            ))
        }
    };
    let module_callables = |frames: &[crate::ir::IrSamMethodFrame]| {
        frames
            .iter()
            .filter_map(|frame| match frame.method {
                Some(IrSamMethod::Module(callable)) => Some(callable),
                _ => None,
            })
            .collect::<HashSet<_>>()
    };
    let answered = module_callables(&target.dispatch_methods);
    let defaults = module_callables(&target.default_methods);
    let function_invoke = method.is_none()
        || target
            .dispatch_methods
            .iter()
            .any(|frame| frame.method == Some(IrSamMethod::FunctionTypeInvoke));
    let any_slot = method.and_then(|callable| numbers.fixed_slot(callable));
    let closure = interfaces.iter().copied().collect::<HashSet<_>>();
    let mut entries = Vec::new();
    for number in numbers.numbers_of(&closure) {
        // The plan's declarations standing at this number through the interfaces the object
        // implements, each as it stands there.
        let mut planned: Vec<(CallableId, Option<PlanKey>)> = Vec::new();
        for declaration in &numbers.member(number).declarations {
            let PlanKey::Callable(callable) = declaration.member else {
                continue;
            };
            let place = (callable, declaration.bridged_from);
            if closure.contains(&declaration.interface)
                && (answered.contains(&callable) || defaults.contains(&callable))
                && !planned.contains(&place)
            {
                planned.push(place);
            }
        }
        // The converted member's family is one member: where the converted member itself stands
        // as it is, the lambda answers. Otherwise the number holds the plan's default.
        let lambda = method.is_some_and(|method| planned.contains(&(method, None)));
        // Where the converted member stands only through a bridge from a declaration it
        // overrides, the lambda answers at that declaration's carriers.
        let lambda_at = method.and_then(|method| {
            planned
                .iter()
                .find_map(|&(callable, bridged)| match bridged {
                    Some(PlanKey::Callable(declared)) if callable == method => Some(declared),
                    _ => None,
                })
        });
        let outside_plan = planned.is_empty();
        planned.retain(|(callable, _)| defaults.contains(callable));
        let entry = match planned.as_slice() {
            _ if lambda => LambdaEntry::Lambda,
            [] if let Some(declared) = lambda_at => LambdaEntry::LambdaAt(declared),
            // A member the conversion's contract does not name, a property accessor or a member
            // no implementor overrides (a private one): the object inherits its body as every
            // implementor of the interface does.
            [] if outside_plan => match supplied(ir, numbers, &interfaces, number, false, true)? {
                InterfaceEntry::Slot(Slot::Abstract) => {
                    return Err(format!(
                        "a functional interface member with no body the object can name \
                         (number {number} of `{}`)",
                        qualified()
                    ))
                }
                InterfaceEntry::Slot(slot) => LambdaEntry::Body(slot),
                InterfaceEntry::ModuleFunction(callable) => LambdaEntry::ModuleFunction(callable),
                InterfaceEntry::ModuleAccessor { property, setter } => {
                    LambdaEntry::ModuleAccessor { property, setter }
                }
                InterfaceEntry::Inherited => {
                    unreachable!("an interface's own table inherits no class's")
                }
            },
            [(callable, None)] => match ir.checked_callable_functions.get(callable) {
                Some(&function) => LambdaEntry::Body(Slot::Function(function)),
                None => LambdaEntry::ModuleFunction(*callable),
            },
            [(callable, Some(PlanKey::Callable(declared)))] => {
                let (Some(&target), Some(&declared)) = (
                    ir.checked_callable_functions.get(callable),
                    ir.checked_callable_functions.get(declared),
                ) else {
                    return Err(format!(
                        "a functional interface default reached through a bridge, declared in \
                         another file (number {number} of `{}`)",
                        qualified()
                    ));
                };
                LambdaEntry::Body(Slot::Bridge {
                    declared,
                    target_slot: None,
                    target,
                })
            }
            [(_, Some(_))] => unreachable!("a function is bridged from a function"),
            [] => {
                return Err(format!(
                    "a functional interface member the lambda answers only through a bridge \
                     (number {number} of `{}`)",
                    qualified()
                ))
            }
            _ => {
                return Err(format!(
                    "a functional interface number the checked conversion fills twice (number \
                     {number} of `{}`)",
                    qualified()
                ))
            }
        };
        entries.push((number, entry));
    }
    if method.is_some()
        && any_slot.is_none()
        && !entries
            .iter()
            .any(|(_, entry)| *entry == LambdaEntry::Lambda)
    {
        return Err(format!(
            "a functional interface method with no interface number (`{}`)",
            qualified()
        ));
    }
    Ok(LambdaObject {
        entries,
        interfaces,
        method,
        any_slot,
        function_invoke,
        function_defaults: target
            .default_methods
            .iter()
            .filter(|frame| frame.answers_function_invoke)
            .filter_map(|frame| match frame.method {
                Some(IrSamMethod::Module(callable)) => Some((
                    frame.parameters.len() + usize::from(target.suspend),
                    callable,
                )),
                _ => None,
            })
            .collect(),
    })
}

/// One default of a dependency's interface the object a lambda becomes inherits: its checked
/// declaration, and the identity its module published it under.
pub struct InheritedDependencyDefault<'a> {
    /// The checked declaration the default is.
    pub declaration: crate::fir::ExternalCallableId,
    /// The frozen header of the declaration.
    pub fact: &'a super::super::BackendCallableFact,
    /// The declaration's published identity, which a target names its body by.
    pub identity: Vec<u8>,
}

/// The defaults of dependency interfaces `target` inherits, each with the identity its module
/// published, for a target that gives the converted object the body each module exported.
///
/// Every backend realizes these the same way, so what is decided here — that each default is a
/// dependency declaration with a frozen header and a published identity — is decided once.
pub fn inherited_dependency_defaults<'a>(
    callables: &'a super::super::CheckedBackendCallables,
    target: &IrSamTarget,
) -> Result<Vec<InheritedDependencyDefault<'a>>, Unsupported> {
    let mut defaults = Vec::new();
    for frame in &target.default_methods {
        let declaration = match frame.method {
            Some(IrSamMethod::External(declaration)) => declaration,
            // The module's own defaults are placed at the module's interface numbers.
            Some(IrSamMethod::Module(_)) => continue,
            Some(IrSamMethod::FunctionTypeInvoke) | None => {
                return Err("a functional interface default of no known declaration".into())
            }
        };
        let fact = callables
            .sam_declaration(declaration)
            .ok_or("a SAM default without its checked declaration")?;
        let identity = fact
            .member_slot_identity()
            .ok_or("a dependency's interface default with no member identity")?;
        defaults.push(InheritedDependencyDefault {
            declaration,
            fact,
            identity,
        });
    }
    Ok(defaults)
}
