//! Function values: lambdas, the objects that carry their captures, and calling one.
//!
//! A lambda is an object, and that is not an analogy — it is allocated by the same collector,
//! described by the same `KType`, and dispatched through the same vtable as any class here. Common
//! lowering has already done the hard half: the body is a synthesized top-level function
//! ([`IrExpr::Lambda::impl_fn`]) whose LEADING parameters are the captured values and whose
//! trailing ones are the lambda's own. So a function value is a small object holding the captures,
//! and calling it is a vtable dispatch to a thunk that unpacks them and calls that function.
//!
//! **The thunk's signature is Kotlin's own.** On the JVM a lambda is a `FunctionN` whose `invoke`
//! takes and returns `Object`; the IR says so where it describes [`IrExpr::InvokeFunction`]
//! ("arguments are boxed to `Object`; the `Object` result is cast/unboxed to `ret`"). The same
//! convention is what a native call site needs, and for the same reason: the site knows the
//! function's arity but not which lambda it holds, so every function value of a given arity must
//! be callable one way. The thunk converts at the boundary — unbox each argument to what the body
//! declares, box the result — and the body itself is compiled with its real types.
//!
//! **A captured `var` is a holder.** Common lowering boxes a mutable local a closure captures into
//! a [`IrExpr::RefNew`] holder and rewrites reads and writes as [`IrExpr::RefGet`]/[`IrExpr::RefSet`],
//! so that the closure and the enclosing frame share one cell rather than a copy. That is a
//! one-field object here, with the field traced when it holds a reference.

use super::super::super::captures::carried_parameters;
use super::super::ReferenceDeclaration;
use super::interface_records::SamDependencyMember;
use super::object_entries::BridgeTarget;
use super::*;
use crate::intrinsics::reflection_types;
use krusty::backend::class_tables::lambda_object::{lambda_object, LambdaEntry};
use krusty::backend::class_tables::module_slots::PlanKey;

/// A declaration marker is shared only within the scope that authenticates its identity.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum ReferenceIdentity {
    Local(String),
    Program(String),
}

/// A site that creates a function value. A lambda and a callable reference differ in how they are
/// written and in nothing else that matters here: each names a function holding the body and a list
/// of values to carry, and `obj::method`'s bound receiver is simply the first of those. Common
/// lowering has already synthesized the adapter that calls the referenced function, so a reference
/// is a lambda whose body someone else wrote.
pub(super) struct Site {
    impl_fn: u32,
    captures: Vec<u32>,
    /// The `fun interface` this lambda was converted to, when it was. A SAM conversion is still a
    /// function value carrying captures; what differs is the TYPE it wears, and therefore which
    /// vtable a caller dispatches through.
    sam: Option<krusty::ir::IrSamTarget>,
    /// Set for a CALLABLE REFERENCE: the declaration it names, which is what equality compares.
    /// A lambda leaves it unset and keeps identity equality, which is what Kotlin gives one.
    identity: Option<ReferenceIdentity>,
    /// Which capture holds the value EQUALITY reads — a reference's bound receiver, or the
    /// function a SAM delegate wraps — when one does. The descriptor records where it lands so
    /// the runtime does not have to guess it is the first reference-typed field: a reference to a
    /// local function carries that function's ordinary captures as reference fields too.
    receiver_capture: Option<usize>,
    /// How many of the leading captures are values bound for the declaration's context
    /// parameters; equality reads them as it reads the receiver.
    context_captures: usize,
}

impl Site {
    pub(super) fn captures(&self) -> &[u32] {
        &self.captures
    }

    pub(super) fn implementation(&self) -> u32 {
        self.impl_fn
    }
}

/// The site an expression creates, or `None` when it creates none.
pub(super) fn closure_site(
    file: &FileLowering<'_>,
    expr: &IrExpr,
) -> Option<Result<Site, Unsupported>> {
    match expr {
        // The declared arity is deliberately not read here: the implementation function's own
        // parameters are the source of truth, and a suspend lambda's body carries a continuation
        // the arity does not count.
        IrExpr::Lambda {
            impl_fn,
            captures,
            sam,
            ..
        } => Some(Ok(Site {
            impl_fn: *impl_fn,
            captures: captures.clone(),
            sam: sam.as_deref().cloned(),
            // A SAM delegate's identity depends on WHAT IT WRAPS, which needs the arena to see —
            // so it and the flag below are decided in `declare_lambdas` rather than here.
            identity: None,
            receiver_capture: None,
            context_captures: 0,
        })),
        // A suspend reference's adapter is a suspend function like a suspend lambda's body: its
        // frame ends in the continuation, which `declare_lambdas` authenticates the same way.
        IrExpr::CallableReference(reference) => Some((|| {
            Ok(Site {
                impl_fn: reference.adapter,
                // The adapter's frame is the referenced declaration's captures, then the bound
                // receiver, then the parameters the caller supplies — see
                // `fir_lower::local_callables`, which counts `own_start` in exactly that order.
                // A reference with no captures of its own is the only shape where the two orders
                // coincide, and it used to be the only shape emitted with this pair.
                captures: reference
                    .captures
                    .iter()
                    .copied()
                    .chain(reference.bound_receiver)
                    .collect(),
                // A callable reference converted to a `fun interface` arrives as a lambda with a
                // SAM target, not as a reference, so there is none to carry here.
                sam: None,
                identity: Some(reference_identity(file, reference)?),
                receiver_capture: reference
                    .bound_receiver
                    .is_some()
                    .then_some(reference.captures.len()),
                context_captures: reference.bound_context_slots().len(),
            })
        })()),
        _ => None,
    }
}

/// A callable reference's identity for EQUALITY: which declaration it names, and whether a
/// receiver is bound to it.
///
/// Two `Foo::bar` written in two places are different objects with different descriptors, and
/// Kotlin says they are equal — so this is the thing they must share. `foo::bar` gets a different
/// one from `Foo::bar` for the opposite reason: those must not be equal. Derived from the IR's
/// `target`, which is the declaration's own identity rather than anything about the site.
fn reference_identity(
    file: &FileLowering<'_>,
    reference: &krusty::ir::IrCallableReference,
) -> Result<ReferenceIdentity, Unsupported> {
    let identity = declaration_reference_identity(file, reference)?;
    // An adapted reference is not equal to a plain one to the same declaration, nor to one
    // adapted another way: kotlinc compares the arity and the flags of an adapted reference.
    let Some(shape) = reference.adaptation_identity() else {
        return Ok(identity);
    };
    Ok(match identity {
        ReferenceIdentity::Local(marker) => ReferenceIdentity::Local(format!("{marker}_{shape}")),
        ReferenceIdentity::Program(marker) => {
            ReferenceIdentity::Program(format!("{marker}_{shape}"))
        }
    })
}

fn declaration_reference_identity(
    file: &FileLowering<'_>,
    reference: &krusty::ir::IrCallableReference,
) -> Result<ReferenceIdentity, Unsupported> {
    use krusty::ir::{
        IrCallableReferenceTarget as Target, IrConstructorReferenceDeclaration as Constructor,
    };
    let bound = if reference.bound_receiver.is_some() {
        "b"
    } else {
        "u"
    };
    let named = match &reference.target {
        Target::Module(callable) => {
            let declaration = ReferenceDeclaration::source(file.module_name, *callable);
            return Ok(ReferenceIdentity::Program(
                declaration.marker(reference.bound_receiver.is_some()),
            ));
        }
        Target::Constructor {
            classifier,
            declaration,
        } => {
            let declaration = match declaration {
                Constructor::Module(declaration) => {
                    ReferenceDeclaration::constructor(file.module_name, *declaration)
                }
                Constructor::External(declaration) => {
                    dependency_reference_declaration(file, *declaration)?.ok_or(
                        "a constructor reference without its module-qualified dependency identity",
                    )?
                }
                // A constructor of a class private to its library is named by the interned class identity, never
                // its sanitized spelling, and the constructor it selects by place.
                Constructor::Local(target) => {
                    return Ok(ReferenceIdentity::Local(format!(
                        "kt_refid_{bound}_constructor_{}_{}",
                        classifier.name_id().index(),
                        target.ordinal,
                    )));
                }
            };
            return Ok(ReferenceIdentity::Program(
                declaration.marker(reference.bound_receiver.is_some()),
            ));
        }
        Target::Local {
            owner,
            name,
            function,
        } => format!(
            "l{}_{}_{}",
            super::super::super::symbols::c_identifier(
                &owner.map(|o| o.render()).unwrap_or_default()
            ),
            super::super::super::symbols::c_identifier(name),
            function,
        ),
        // The provider's own identity for the declaration, which is what two `Boolean::not`
        // written in two files share — and the only thing about it this side is entitled to read.
        Target::External { declaration, .. } => {
            if let Some(declaration) = dependency_reference_declaration(file, *declaration)? {
                return Ok(ReferenceIdentity::Program(
                    declaration.marker(reference.bound_receiver.is_some()),
                ));
            }
            format!("e{}", declaration.raw())
        }
        Target::FunctionValueConversion { ordinal } => format!("conversion_{ordinal}"),
        // A property read as a function value is the property reference, equal to every other
        // reference to the same property. A property another module may name is identified by
        // its getter's published identity, in its own module as in every other.
        Target::Property(property) => match property.referenced_property() {
            Some(krusty::ir::IrReferencedProperty::Module(property)) => {
                return Ok(file.module_property_reference_identity(
                    property,
                    reference.bound_receiver.is_some(),
                ));
            }
            // A dependency property is named by its getter's own provider identity, which every
            // file's reference to it shares, under the same rule as a dependency function's
            // reference: a getter its provider gives no such identity is identified per file.
            Some(krusty::ir::IrReferencedProperty::External(property)) => {
                let getter = file
                    .callables
                    .property(property)
                    .ok_or("a property reference without frozen declaration facts")?
                    .getter;
                // An exported property's module names it by its getter's published identity, so an
                // importer names it by that same identity rather than a source export's marker.
                let identity = file
                    .callables
                    .callable(getter)
                    .ok_or("a property reference without frozen getter facts")?
                    .dependency_callable
                    .as_ref();
                if let Some(identity) = identity {
                    return Ok(ReferenceIdentity::Program(
                        ReferenceDeclaration::dependency(identity)
                            .marker(reference.bound_receiver.is_some()),
                    ));
                }
                format!("property_e{}", property.raw())
            }
            None => {
                return Err(
                    "a property read as a function value without its property declaration".into(),
                );
            }
        },
        Target::FunctionInvoke => format!(
            "function_invoke_{}_{}",
            reference.declaration_parameters.len(),
            u8::from(reference.declaration_suspend)
        ),
        Target::Classifier {
            classifier,
            operation,
        } => format!(
            "classifier_{}_{}_{}",
            super::super::super::symbols::c_identifier(&classifier.render()),
            match operation {
                krusty::ir::IrClassifierCallable::EnumValueOf => "enum_value_of",
                krusty::ir::IrClassifierCallable::SamConstructor => "sam_constructor",
                krusty::ir::IrClassifierCallable::ArrayConstructor => "array_constructor",
            },
            // An array classifier's constructors are told apart by their signature, which is
            // what kotlinc's reference equality compares.
            super::super::super::symbols::c_identifier(&format!(
                "{:?}",
                (
                    &reference.declaration_parameters,
                    &reference.declaration_result
                )
            ))
        ),
    };
    Ok(ReferenceIdentity::Local(format!(
        "kt_refid_{bound}_{named}"
    )))
}

fn dependency_reference_declaration(
    file: &FileLowering<'_>,
    declaration: krusty::ir::ExternalCallableId,
) -> Result<Option<ReferenceDeclaration>, Unsupported> {
    let fact = file
        .callables
        .callable(declaration)
        .ok_or("a callable reference without frozen declaration facts")?;
    let Some(identity) = &fact.dependency_callable else {
        return Ok(None);
    };
    let declaration = match file.dependency_symbols.get(identity) {
        Some(export) => export
            .reference_declaration
            .clone()
            .ok_or("an emitted dependency reference without its declaration marker identity")?,
        // An authenticated KLIB declaration without a retained source export owns its exact
        // module-qualified serialized identity, including runtime declarations.
        None => ReferenceDeclaration::dependency(identity),
    };
    Ok(Some(declaration))
}

/// Physical fields of a closure. A reference's equality receiver is always a semantic object,
/// even when the adapter passes its unboxed primitive or value-class carrier to the target.
#[derive(Clone)]
struct CaptureStorage {
    stored_types: Vec<Ty>,
    offsets: Vec<u32>,
}

/// The emitted pieces of one lambda site.
pub(super) struct LambdaItems {
    descriptor: DataId,
    instance_size: u32,
    /// Byte offset of each capture, parallel to the site's `captures`.
    captures: CaptureStorage,
    /// A lambda that captures nothing is ONE object, not one per evaluation: `{}` has the same
    /// `hashCode` every time it is written, which a program can see. With no fields to hold there
    /// is nothing to allocate, so the instance is static storage — the collector never sees it,
    /// and a call site costs an address rather than a collection.
    singleton: Option<DataId>,
}

/// Lay out values after the object header, each aligned to its own size — the same rule the class
/// model applies to fields, for the same reason: the collector is told where the references are
/// and must be told the truth.
fn layout(
    values: &krusty::backend::value_classes::ValueClassInventory,
    types: &[Ty],
) -> (Vec<u32>, u32, Vec<u32>) {
    let mut offsets = Vec::with_capacity(types.len());
    let mut references = Vec::new();
    let mut end = model::HEADER_SIZE;
    for ty in types {
        let carried = machine_carrier(values.project(*ty));
        let size = carried.clif().map_or(8, |clif| clif.bytes());
        let offset = end.next_multiple_of(size);
        if carried == Carrier::Ref {
            references.push(offset);
        }
        offsets.push(offset);
        end = offset + size;
    }
    (offsets, end.next_multiple_of(8), references)
}

impl<'a> FileLowering<'a> {
    pub(super) fn scoped_reference_identity_marker(
        &mut self,
        identity: &ReferenceIdentity,
    ) -> Result<DataId, Unsupported> {
        if let Some(existing) = self.reference_identities.get(identity) {
            return Ok(*existing);
        }
        let (shared, local) = match identity {
            ReferenceIdentity::Local(name) => (None, name.as_str()),
            ReferenceIdentity::Program(name) => (Some(name.as_str()), name.as_str()),
        };
        let id = self.declare_reflection_object(shared, local)?;
        self.define_reflection_object(id, shared, vec![0u8; 1], &[])?;
        self.reference_identities.insert(identity.clone(), id);
        Ok(id)
    }

    /// Declare a type and a thunk for every lambda in the file, before any body is compiled.
    pub(super) fn declare_lambdas(&mut self) -> Result<(), Unsupported> {
        let emitted = self.reached_from_emitted_bodies();
        for index in 0..self.ir.exprs.len() {
            let Some(site) = closure_site(self, &self.ir.exprs[index]) else {
                continue;
            };
            // A function value of an inline-only implementation that no emitted body reaches is
            // part of a template, or left behind by an expansion: every caller runs it in place,
            // so it needs no thunk.
            if self
                .ir
                .inline_only_fns
                .contains(&site.as_ref().map_or(u32::MAX, |site| site.impl_fn))
                && !emitted.contains(&(index as u32))
            {
                continue;
            }
            let Site {
                impl_fn,
                captures,
                sam,
                identity,
                mut receiver_capture,
                context_captures,
            } = site?;
            let body = self
                .ir
                .functions
                .get(impl_fn as usize)
                .ok_or_else(|| "a function value with no body function".to_string())?;
            // A lambda the checked lowering spliced into an `inline` caller leaves its expression
            // node behind in the arena, orphaned, with the implementation it named already
            // cleared. Declaring a thunk for it would emit a call to a function nobody defines.
            // Nothing reaches the node, so nothing needs it. The same holds for a lambda an inline
            // function's body creates: the body is kept as the template every expansion splices,
            // and the implementation is inline-only, so no target creates the value. A node that
            // is evaluated anyway reaches `wrap_closure`, which says why it has no thunk.
            if body.body.is_none() || self.ir.inline_only_fns.contains(&impl_fn) {
                continue;
            }
            // What the body takes beyond the captures is the physical invoke frame. A suspend
            // lambda's frame includes its continuation; its source arity is one less and is
            // authenticated independently by `ir.suspend_funs` below.
            let Some(arity) = body.params.len().checked_sub(captures.len()) else {
                return Err(declined!(
                    "a function value whose body takes {} parameters for {} captures",
                    body.params.len(),
                    captures.len()
                ));
            };
            let suspend_source_arity = if self.ir.suspend_funs.contains(&impl_fn) {
                let Some((source_parameters, source_result)) =
                    self.ir.suspend_declared_sigs.get(&impl_fn)
                else {
                    return Err(declined!(
                        "a suspend function value without its checked source signature"
                    ));
                };
                let Some(source_arity) = source_parameters.len().checked_sub(captures.len()) else {
                    return Err(declined!(
                        "a suspend function value whose source signature has {} parameters for {} captures",
                        source_parameters.len(),
                        captures.len()
                    ));
                };
                let (continuation, erased_result) =
                    krusty::types::continuation_passing(*source_result);
                if body.params.len() != source_parameters.len() + 1
                    || body.params[..source_parameters.len()] != source_parameters[..]
                    || body.params.last() != Some(&continuation)
                    || body.ret != erased_result
                {
                    return Err(declined!(
                        "a suspend function value whose emitted frame does not match its checked continuation signature"
                    ));
                }
                Some(source_arity)
            } else {
                match self
                    .ir
                    .native_continuation_suspend_role(&body.params[captures.len()..])
                {
                    Some(krusty::ir::TypeCheckRole::SuspendFunctionOfArity(arity)) => {
                        Some(usize::from(arity))
                    }
                    _ => None,
                }
            };
            if let IrExpr::Lambda {
                arity: declared, ..
            } = &self.ir.exprs[index]
            {
                // The physical frame of a suspend implementation is the interface method's checked
                // parameters and then its continuation, whichever way the conversion was written;
                // the lambda node's own arity counts the continuation in some of those forms and
                // not in others.
                let expected = match sam.as_ref().filter(|target| target.suspend) {
                    Some(target) => target.parameters.len() + 1,
                    None => usize::from(*declared),
                };
                if expected != arity {
                    return Err(declined!(
                        "a lambda of arity {declared} whose body takes {} parameters for {} \
                         captures",
                        body.params.len(),
                        captures.len()
                    ));
                }
            }
            // A SAM conversion is a delegate that CAPTURES the function value it wraps (see
            // `fir_lower::sam_conversions`). Two of them are equal exactly when the same interface
            // wraps equal functions, and "equal functions" is the question the captured object
            // already answers for itself — so the identity is keyed on the interface, which is the
            // one thing two `id(::f)` written in two places share: neither the delegate nor its
            // thunk is.
            //
            // Only over a REFERENCE or an already-bound function VALUE. Kotlin says SAMs over
            // lambda EXPRESSIONS are never equal, and they would be here: `id { }` at one site
            // captures one non-capturing lambda, which is a singleton, so two conversions of it
            // would wrap the same object. A value read back from `val f = { }` is different:
            // both wrappers really do hold that same delegate, and their generated
            // `FunctionAdapter.equals` compares it. `simpleLambdas.kt` is the first case; the
            // repository's SAM-wrapper execution test pins the second.
            let sam_identity = {
                sam.as_ref().and_then(|target| {
                    target.compares_wrapped_value(captures.len()).then(|| {
                        let fused = self.fused_reference_conversion_is_distinct(target);
                        ReferenceIdentity::Local(format!(
                            "kt_refid_sam{}_{}",
                            if fused { "_fused" } else { "" },
                            super::super::super::symbols::c_identifier(&target.classifier.render())
                        ))
                    })
                })
            };
            if identity.is_none() && sam_identity.is_some() {
                // What the delegate WRAPS is the value its equality compares, and it is capture 0.
                receiver_capture = Some(0);
            }
            let identity = identity.or(sam_identity);
            let mut capture_types: Vec<Ty> =
                carried_parameters(self.ir, impl_fn)[..captures.len()].to_vec();
            if let Some(receiver) = receiver_capture {
                let stored = capture_types.get_mut(receiver).ok_or_else(|| {
                    Unsupported::from("a bound reference without its receiver capture")
                })?;
                // Runtime reference equality/hash reads this exact field as KRef. The semantic
                // box matters even for a value class whose unboxed machine carrier is Ref.
                *stored = any();
            }
            // The runtime compares the bound contexts as `KRef`s, so they are stored boxed, as the
            // receiver is.
            for stored in capture_types.iter_mut().take(context_captures) {
                *stored = any();
            }
            let (capture_offsets, instance_size, references) = layout(self.values, &capture_types);
            let storage = CaptureStorage {
                stored_types: capture_types,
                offsets: capture_offsets,
            };
            // Where the value equality reads lands, or 0 for a reference that binds nothing. No
            // field can sit at offset 0 — the header is there — so 0 says "none" unambiguously.
            let receiver_offset = receiver_capture
                .and_then(|capture| storage.offsets.get(capture).copied())
                .unwrap_or(0);
            let context_offsets: Vec<u32> = storage.offsets[..context_captures].to_vec();

            let base = format!("kt_fn_{index}");
            let descriptor = self.declare_local_data(&format!("kt_type_{base}"), false)?;
            let any_type = self.import_data("kt_type_any")?;
            match &sam {
                // Converted to a `fun interface`: the object wears that interface's type, so its
                // table has to be one a caller can dispatch through — full length, with the
                // interface's own member pointing at this lambda's body.
                Some(target) => {
                    let SamTables {
                        mut vtable,
                        itable,
                        function_invokes,
                        interfaces,
                        kotlin_name,
                    } = self.sam_table(target, &base, impl_fn, &storage)?;
                    let marker = match &identity {
                        Some(name) => {
                            let marker = self.scoped_reference_identity_marker(name)?;
                            vtable[0] = self.runtime_member_import("kt_reference_equals")?;
                            vtable[1] = self.reference_hash_member()?;
                            Some(super::objects::ReferenceTarget {
                                marker,
                                receiver_offset,
                                context_offsets: context_offsets.clone(),
                            })
                        }
                        None => None,
                    };
                    self.define_type_descriptor(
                        descriptor,
                        &base,
                        super::objects::DescriptorShape {
                            kotlin_name: &kotlin_name,
                            instance_size,
                            reference_offsets: &references,
                            vtable: &vtable,
                            vtable_symbol: None,
                            itable: &itable,
                            function_invokes: &function_invokes,
                            instantiable: true,
                            superclass: any_type,
                            interfaces: &interfaces,
                            reference_target: marker,
                            walk: super::objects::WalkMembers::default(),
                            qualified_name: None,
                            simple_name: None,
                            class_names: 0,
                        },
                    )?;
                    let dependency =
                        self.sam_dependency_implementations(target, &base, impl_fn, &storage)?;
                    self.write_dependency_implementations(descriptor, &base, &dependency)?;
                }
                None => {
                    let thunk = self.declare_local_function(
                        &format!("{base}_invoke"),
                        &vec![any(); arity + 1],
                        any(),
                    )?;
                    let mut vtable = self.any_vtable()?;
                    // A property reference used as a function prints the property it reads, as
                    // kotlinc-native's does.
                    if let Some(property) = self.property_function_reference_name(index as u32) {
                        let to_string = self.declare_local_function(
                            &format!("{base}_to_string"),
                            &[any()],
                            any(),
                        )?;
                        vtable[2] = to_string;
                        self.define_reference_to_string(to_string, &base, &property)?;
                    }
                    // A callable reference answers `equals`/`hashCode` by WHAT IT REFERS TO, not
                    // by identity — `Foo::bar == Foo::bar` though the two are different objects.
                    // The pair goes in the object's own table so that a comparison reaching it
                    // through `Any`, which is how two `Any` parameters are compared, gets the same
                    // answer as one through the reference's own type.
                    let marker = match &identity {
                        Some(name) => {
                            let marker = self.scoped_reference_identity_marker(name)?;
                            // `any_vtable` builds the three `kotlin.Any` slots in order, so these
                            // two are `equals` and `hashCode` (`KT_SLOT_*` in `krusty_rt.h`).
                            vtable[0] = self.runtime_member_import("kt_reference_equals")?;
                            vtable[1] = self.reference_hash_member()?;
                            Some(super::objects::ReferenceTarget {
                                marker,
                                receiver_offset,
                                context_offsets: context_offsets.clone(),
                            })
                        }
                        None => None,
                    };
                    // A REFERENCE answers `KCallable.name` too, and a program reaches it through
                    // a variable rather than through the written reference — so the answer is a
                    // member of the object rather than a constant folded at the site. It takes
                    // the same slot a property reference's does (`references::NAME`), which is
                    // what lets one read through `KCallable`, the type both wear, dispatch
                    // without knowing which of the two it has. The slot between is a property's
                    // `set`, which no type a function reference wears declares; it is filled
                    // rather than left short so the table has one shape.
                    let reference_name = self.reference_declaration_name(index as u32);
                    if let Some(declared) = &reference_name {
                        let name =
                            self.declare_local_function(&format!("{base}_name"), &[any()], any())?;
                        vtable.push(thunk);
                        vtable.push(thunk);
                        vtable.push(name);
                        self.define_reference_name(name, &base, declared)?;
                        let IrExpr::CallableReference(reference) = self.ir.expr(index as u32)
                        else {
                            return Err("a callable name without its checked reference".into());
                        };
                        let result = match &reference.target {
                            krusty::ir::IrCallableReferenceTarget::Module(callable) => {
                                self.ir
                                    .referenced_module_callables
                                    .get(callable)
                                    .ok_or("a callable return type without its module declaration")?
                                    .result
                            }
                            _ => reference.declaration_result,
                        };
                        vtable.push(self.reference_return_type(&base, result)?);
                    }
                    // `toString` on a function value prints this name, as `Function1` would on the
                    // JVM.
                    let kotlin_name = format!("kotlin.Function{arity}");
                    // What an `is` against a function type asks about. This object's own type is
                    // one of a kind — there is a descriptor per lambda — so the type written at a
                    // check site is never this one, and the markers are what the two have in
                    // common. The physical `FunctionN` arity and bare `Function` are named,
                    // because
                    // `KType.interfaces` is flattened and an interface's own bases are not walked.
                    // 22 is Kotlin's largest function arity, and the runtime declares exactly
                    // those; a wider one names nothing rather than a symbol that does not exist.
                    let mut markers = Vec::new();
                    if arity <= 22 {
                        markers.push(self.import_data(&format!("kt_type_function{arity}"))?);
                        markers.push(self.import_data("kt_type_function")?);
                    }
                    // The common publication identifies reflective functions, including
                    // contextual references with no numbered interface.
                    let reflective_classifiers = match &self.ir.exprs[index] {
                        IrExpr::CallableReference(reference) => {
                            reference.reflective_classifiers.clone()
                        }
                        _ => None,
                    };
                    if let Some(reflective_classifiers) = reflective_classifiers {
                        for marker in reflection_types::CALLABLE_REFERENCE_MARKERS {
                            markers.push(self.import_data(marker)?);
                        }
                        markers.push(self.import_data("kt_type_kfunction")?);
                        for identity in reflective_classifiers.iter().copied() {
                            if let Some(marker) = self.type_descriptor(Ty::obj_name(identity))? {
                                markers.push(marker);
                            }
                        }
                    }
                    if let Some(source_arity) = suspend_source_arity {
                        if source_arity <= 22 {
                            markers.push(
                                self.import_data(&format!(
                                    "kt_type_suspend_function{source_arity}"
                                ))?,
                            );
                        }
                    }
                    self.define_type_descriptor(
                        descriptor,
                        &base,
                        super::objects::DescriptorShape {
                            kotlin_name: &kotlin_name,
                            instance_size,
                            reference_offsets: &references,
                            vtable: &vtable,
                            vtable_symbol: None,
                            itable: &[],
                            function_invokes: &[(arity, thunk)],
                            instantiable: true,
                            superclass: any_type,
                            interfaces: &markers,
                            reference_target: marker,
                            walk: super::objects::WalkMembers::default(),
                            qualified_name: None,
                            simple_name: None,
                            class_names: 0,
                        },
                    )?;
                    self.define_thunk(thunk, &base, impl_fn, &storage, arity)?;
                }
            }
            let singleton = if captures.is_empty() {
                let instance = self.declare_local_data(&format!("{base}_instance"), false)?;
                let mut description = DataDescription::new();
                description.define(vec![0; model::HEADER_SIZE as usize].into_boxed_slice());
                description.set_align(8);
                let global = self
                    .module
                    .declare_data_in_data(descriptor, &mut description);
                description.write_data_addr(0, global, 0);
                self.module
                    .define_data(instance, &description)
                    .map_err(|error| format!("defining `{base}_instance` ({error})"))?;
                Some(instance)
            } else {
                None
            };
            self.lambdas.insert(
                index as u32,
                LambdaItems {
                    descriptor,
                    instance_size,
                    captures: storage,
                    singleton,
                },
            );
        }
        Ok(())
    }

    /// The tables, interface list and name of the object a lambda becomes when it is converted to
    /// a `fun interface`.
    ///
    /// A SAM conversion changes the TYPE a function value wears, and a type is a table here. The
    /// object holds its captures exactly as a lambda's does; what differs is that a caller reaches
    /// it through the interface member's module-wide number rather than through the single invoke
    /// slot, so the object's interface table is the one the interface itself supplies — its
    /// default bodies — with that one member filled. The rest is the abstract trap, and
    /// unreachable for the same reason it is in a class: nothing can name a member through a type
    /// this object does not have.
    fn sam_table(
        &mut self,
        target: &krusty::ir::IrSamTarget,
        base: &str,
        impl_fn: u32,
        captures: &CaptureStorage,
    ) -> Result<SamTables, Unsupported> {
        let numbers = self.model.numbers();
        // An interface a KLIB dependency declares has no number in this module; the dependency's
        // link records reach its members by their KLIB identities instead.
        if numbers.interface(target.classifier).is_none() {
            return self.dependency_sam_table(target);
        }
        let object =
            lambda_object(self.ir, numbers, target).map_err(|reason| declined!("{reason}"))?;
        // The thunk wears the converted member's own carriers, because that is what the call site
        // dispatches with — not the boxed one an ordinary function value's invoke slot uses.
        let (parameters, result) = match object.method {
            Some(callable) => numbers
                .function_carriers(PlanKey::Callable(callable))
                .map(|(parameters, result)| (parameters.to_vec(), result))
                .ok_or("a functional interface method with no module-wide carriers")?,
            None => {
                // The interface is itself a suspend function type: its one `invoke` takes the
                // caller's continuation after the declared parameters, as a suspend lambda's does.
                let mut parameters = target.declared_parameters.clone();
                if target.suspend {
                    parameters.push(any());
                }
                (parameters, target.declared_result)
            }
        };
        let mut signature = vec![any()];
        signature.extend(parameters.iter().copied());
        let thunk = self.declare_local_function(&format!("{base}_invoke"), &signature, result)?;
        self.define_sam_thunk(thunk, base, impl_fn, captures, &parameters, result)?;

        // The object extends `kotlin.Any`; a converted member redeclaring one of its members
        // answers at that member's slot.
        let any_slots = model::KOTLIN_ANY_SLOTS.map(model::Slot::Runtime);
        let mut vtable = self.table_functions(&any_slots, None)?;
        if let Some(slot) = object.any_slot {
            vtable[slot as usize] = thunk;
        }
        let mut itable_template = vec![
            model::Slot::Abstract;
            object
                .entries
                .last()
                .map_or(0, |(number, _)| *number as usize + 1)
        ];
        let mut lambda_numbers = Vec::new();
        let mut bridged_numbers = Vec::new();
        for (number, entry) in object.entries {
            itable_template[number as usize] = match entry {
                LambdaEntry::Lambda => {
                    lambda_numbers.push(number);
                    continue;
                }
                LambdaEntry::LambdaAt(declared) => {
                    bridged_numbers.push((number, declared));
                    continue;
                }
                LambdaEntry::Body(slot) => model::Slot::lambda_object_body(slot),
                LambdaEntry::ModuleFunction(callable) => model::Slot::ModuleFunction(callable),
                LambdaEntry::ModuleAccessor { property, setter } => {
                    model::Slot::ModuleAccessor { property, setter }
                }
            };
        }
        let mut itable = self.table_functions(&itable_template, None)?;
        for number in lambda_numbers {
            itable[number as usize] = thunk;
        }
        // A declaration the converted member overrides at other carriers (a generic parent's
        // erased member) gets an entry of its own over the same lambda body, at its carriers.
        let mut bridges: Vec<(_, FuncId)> = Vec::new();
        for (number, declared) in bridged_numbers {
            let bridge = match bridges.iter().find(|(known, _)| *known == declared) {
                Some(&(_, bridge)) => bridge,
                None => {
                    let (parameters, result) = self
                        .model
                        .numbers()
                        .function_carriers(PlanKey::Callable(declared))
                        .map(|(parameters, result)| (parameters.to_vec(), result))
                        .ok_or("an overridden functional interface member with no carriers")?;
                    let mut signature = vec![any()];
                    signature.extend(parameters.iter().copied());
                    let name = format!("{base}_invoke{}", bridges.len() + 1);
                    let bridge = self.declare_local_function(&name, &signature, result)?;
                    self.define_sam_thunk(bridge, &name, impl_fn, captures, &parameters, result)?;
                    bridges.push((declared, bridge));
                    bridge
                }
            };
            itable[number as usize] = bridge;
        }
        // A functional interface that is itself a function type (`fun interface F : (Int) -> String`)
        // is also called through the one invoke slot every function value declares, whose entry
        // takes and returns references. A converted member wears the interface's own signature, so
        // the slot gets an entry of its own over the same lambda body.
        let mut function_invokes = Vec::new();
        if object.function_invoke {
            if object.method.is_none() {
                function_invokes.push((parameters.len(), thunk));
            } else {
                let arity = parameters.len();
                let boxed = self.declare_local_function(
                    &format!("{base}_function_invoke"),
                    &vec![any(); arity + 1],
                    any(),
                )?;
                self.define_sam_thunk(
                    boxed,
                    &format!("{base}_function"),
                    impl_fn,
                    captures,
                    &vec![any(); arity],
                    any(),
                )?;
                function_invokes.push((arity, boxed));
            }
        }

        for (arity, callable) in object.function_defaults {
            let (parameters, result) = self
                .model
                .numbers()
                .function_carriers(PlanKey::Callable(callable))
                .map(|(parameters, result)| (parameters.to_vec(), result))
                .ok_or("a function type's default with no carriers")?;
            let body = match self.ir.checked_callable_functions.get(&callable) {
                Some(&function) => BridgeTarget::Function(function),
                None => BridgeTarget::Imported(
                    self.table_functions(&[model::Slot::ModuleFunction(callable)], None)?[0],
                ),
            };
            let name = format!("{base}_default_invoke{arity}");
            let bridge = self.declare_local_function(&name, &vec![any(); arity + 1], any())?;
            self.define_converting_bridge(
                (&vec![any(); arity], any()),
                (&parameters, result),
                body,
                &[],
                &name,
                bridge,
            )?;
            function_invokes.push((arity, bridge));
        }

        let mut interfaces: Vec<DataId> = Vec::new();
        for name in object.interfaces {
            let descriptor = self
                .type_descriptor(Ty::obj_name(name))?
                .ok_or("an interface of the module with no descriptor")?;
            if !interfaces.contains(&descriptor) {
                interfaces.push(descriptor);
            }
        }
        // A functional interface this file declares also implements the dependency interfaces its
        // declaration and its local supertypes name; one another file of the module declares
        // carries those memberships in that file's own descriptor.
        if let Some(interface) = self.ir.class_id_by_name(target.classifier) {
            let local_interfaces = self.model.interfaces[interface as usize].clone();
            for descriptor in self.dependency_interface_memberships(interface, &local_interfaces)? {
                if !interfaces.contains(&descriptor) {
                    interfaces.push(descriptor);
                }
            }
        }
        // `KType.interfaces` is flat, so an object that is itself a function value names the
        // markers an `is` against its function type asks about, as a plain lambda does: the
        // physical `FunctionN`, bare `Function`, and a suspend function's source arity.
        if object.function_invoke {
            let physical = parameters.len();
            if physical <= 22 {
                for marker in [
                    format!("kt_type_function{physical}"),
                    "kt_type_function".into(),
                ] {
                    let marker = self.import_data(&marker)?;
                    if !interfaces.contains(&marker) {
                        interfaces.push(marker);
                    }
                }
                if target.suspend && physical > 0 {
                    let marker =
                        self.import_data(&format!("kt_type_suspend_function{}", physical - 1))?;
                    if !interfaces.contains(&marker) {
                        interfaces.push(marker);
                    }
                }
            }
        }
        Ok(SamTables {
            vtable,
            itable,
            function_invokes,
            interfaces,
            kotlin_name: target.classifier.render().replace(['/', '$'], "."),
        })
    }

    /// The tables, interface list and name of the object a lambda becomes when it is converted to
    /// a `fun interface` a dependency declares.
    ///
    /// No table of this module numbers the dependency's members: every call through one, this
    /// module's and the dependency's alike, reaches the object through the link's record of the
    /// member's KLIB identity (`sam_dependency_implementations`). So the object's own tables are
    /// those of `kotlin.Any`, and its interfaces are the dependency interface and the interfaces
    /// it extends.
    fn dependency_sam_table(
        &mut self,
        target: &krusty::ir::IrSamTarget,
    ) -> Result<SamTables, Unsupported> {
        if target.requires_object_dispatch {
            return Err(
                "a dependency's functional interface whose method is a `kotlin.Any` member".into(),
            );
        }
        if !matches!(target.method_target, krusty::ir::IrSamMethod::External(_))
            || !target
                .dispatch_methods
                .iter()
                .any(|frame| frame.method == Some(target.method_target))
        {
            return Err(
                "a dependency's functional interface without its checked selected dispatch frame"
                    .into(),
            );
        }
        for frame in &target.dispatch_methods {
            let identity = match frame.method {
                Some(krusty::ir::IrSamMethod::External(method)) => self
                    .callables
                    .sam_declaration(method)
                    .and_then(|fact| fact.member_slot_identity()),
                _ => None,
            };
            if identity.is_none() {
                return Err(declined!(
                    "a dependency's functional interface member without its KLIB identity (`{}`)",
                    target.classifier.render()
                ));
            }
        }
        if target
            .dispatch_methods
            .iter()
            .any(|frame| frame.method == Some(krusty::ir::IrSamMethod::FunctionTypeInvoke))
        {
            return Err("a dependency's functional interface that is also a function type".into());
        }
        let vtable = self.any_vtable()?;
        let interfaces = self.dependency_interface_closure(vec![target.classifier])?;
        Ok(SamTables {
            vtable,
            itable: Vec::new(),
            function_invokes: Vec::new(),
            interfaces,
            kotlin_name: target.classifier.render().replace(['/', '$'], "."),
        })
    }

    /// What the object a lambda becomes when converted to the `fun interface` `target` implements
    /// each member of a dependency's interface with (`sam_dependency_members`): a thunk of the
    /// member's own declared signature for each.
    fn sam_dependency_implementations(
        &mut self,
        target: &krusty::ir::IrSamTarget,
        base: &str,
        impl_fn: u32,
        captures: &CaptureStorage,
    ) -> Result<Vec<(Vec<u8>, FuncId)>, Unsupported> {
        let mut implemented = Vec::new();
        for SamDependencyMember {
            identity,
            parameters,
            result,
        } in self.sam_dependency_members(target)?
        {
            let mut signature = vec![any()];
            signature.extend(parameters.iter().copied());
            let name = format!("{base}_dependency_{}", implemented.len());
            let thunk = self.declare_local_function(&name, &signature, result)?;
            self.define_sam_thunk(thunk, &name, impl_fn, captures, &parameters, result)?;
            implemented.push((identity, thunk));
        }
        // A default of a dependency's interface the object inherits is implemented by the body its
        // module exported, as it is for a class that inherits it.
        let inherited =
            krusty::backend::class_tables::lambda_object::inherited_dependency_defaults(
                self.callables,
                target,
            )?;
        if (!implemented.is_empty() || !inherited.is_empty())
            && target
                .default_methods
                .iter()
                .any(|frame| matches!(frame.method, Some(krusty::ir::IrSamMethod::Module(_))))
        {
            return Err(
                "a functional interface default of this module beside a dependency's converted \
                 member"
                    .into(),
            );
        }
        for default in inherited {
            let (fact, identity) = (default.fact, default.identity);
            if implemented.iter().any(|(known, _)| *known == identity) {
                continue;
            }
            let export = fact
                .dependency_callable
                .as_ref()
                .and_then(|member| self.dependency_symbols.get(member))
                .ok_or_else(|| {
                    declined!(
                        "a default a dependency's interface declares without a body to call \
                         (`{}`)",
                        target.classifier.render().replace('/', ".")
                    )
                })?;
            let (symbol, parameters, result) = (
                export.symbol.clone(),
                export.signature.parameters().to_vec(),
                export.signature.result(),
            );
            let function = self.import(&symbol, &parameters, result)?;
            implemented.push((identity, function));
        }
        Ok(implemented)
    }

    /// The expressions the bodies of the functions the unit emits reach.
    fn reached_from_emitted_bodies(&self) -> std::collections::HashSet<u32> {
        let mut seen = std::collections::HashSet::new();
        let mut pending = Vec::new();
        for (function, declaration) in self.ir.functions.iter().enumerate() {
            let templated = self
                .ir
                .inline_only_fns
                .contains(&(function as krusty::ir::FunId));
            if let (false, Some(body)) = (templated, declaration.body) {
                pending.push(body);
            }
        }
        while let Some(expression) = pending.pop() {
            if seen.insert(expression) {
                krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                    pending.push(child)
                });
            }
        }
        seen
    }

    /// Why a lambda's body function was not emitted, for a thunk that needs to call it.
    ///
    /// Three shapes reach `declare_functions`'s skip, and they are not one question: a body the
    /// checked lowering CLEARED after splicing it into an inline caller is an orphan nothing should
    /// have reached, while a body kept out because it returns NON-LOCALLY is live and deliberately
    /// unreachable by name. Naming which one it is turns a single unfollowable decline into a
    /// report that says what to look at.
    pub(super) fn missing_body_reason(&self, impl_fn: u32) -> String {
        if self.ir.functions[impl_fn as usize].body.is_none() {
            return "a lambda whose body was cleared after splicing".to_string();
        }
        if self
            .ir
            .inline_only_fns
            .contains(&(impl_fn as krusty::ir::FunId))
        {
            return "a lambda that returns non-locally, which only its caller can run".to_string();
        }
        "a lambda whose body has no code".to_string()
    }

    /// A SAM object's entry point: the captures it carries, then the interface method's own
    /// arguments converted to what the lambda body declares.
    fn define_sam_thunk(
        &mut self,
        thunk: FuncId,
        base: &str,
        impl_fn: u32,
        captures: &CaptureStorage,
        parameters: &[Ty],
        result: Ty,
    ) -> Result<(), Unsupported> {
        let body = &self.ir.functions[impl_fn as usize];
        let declared = carried_parameters(self.ir, impl_fn);
        let produced = body.ret;
        let target =
            self.functions[impl_fn as usize].ok_or_else(|| self.missing_body_reason(impl_fn))?;
        if declared.len() != captures.offsets.len() + parameters.len() {
            return Err("a functional interface method of a different arity".into());
        }
        let mut signature = vec![any()];
        signature.extend(parameters.iter().copied());
        let signature = self.signature_of(&signature, result)?;
        let captures = captures.clone();
        let incoming = parameters.to_vec();
        let name = format!("{base}_invoke");
        self.emit_function(thunk, signature, result, &name, &mut |body, params| {
            let mut arguments = Vec::with_capacity(declared.len());
            for ((offset, stored), passed) in captures
                .offsets
                .iter()
                .zip(&captures.stored_types)
                .zip(&declared)
            {
                let clif = body
                    .carrier(*stored)
                    .clif()
                    .expect("a capture is never `Unit`");
                let value = body
                    .builder
                    .ins()
                    .load(clif, trusted(), params[0], *offset as i32);
                arguments.push(
                    body.convert(value, Some(*stored), *passed)?
                        .ok_or_else(|| Unsupported::from("a `Unit` capture"))?,
                );
            }
            for (index, ty) in declared[captures.offsets.len()..].iter().enumerate() {
                // A `Unit` parameter is passed as the `Unit` instance, in a reference slot.
                // The checked SAM entry supplies its declared carrier, which can already be an
                // unboxed value-class payload. The erased FunctionN entry checks boxed arguments.
                let Some(value) = body.convert(
                    params[index + 1],
                    Some(parameter_slot(incoming[index])),
                    parameter_slot(*ty),
                )?
                else {
                    return Err("a `Unit` argument to a functional interface".into());
                };
                arguments.push(value);
            }
            let func_ref = body.func_ref(target);
            let call = body.emit_call(func_ref, &arguments)?;
            let returned = body.builder.inst_results(call).first().copied();
            match (returned, body.carrier(result)) {
                (_, Carrier::Void) => {}
                (Some(value), _) => {
                    let value = body
                        .convert(value, Some(produced), result)?
                        .expect("a non-void carrier");
                    body.builder.ins().return_(&[value]);
                    body.terminate();
                }
                // A `Unit` body answering an interface that declares a value: the runtime's
                // singleton is that value.
                (None, _) => {
                    let unit = body
                        .runtime_call("kt_unit", &[], any(), &[])?
                        .expect("`kt_unit` returns the singleton");
                    body.builder.ins().return_(&[unit]);
                    body.terminate();
                }
            }
            Ok(())
        })
    }

    /// The uniform entry point: unpack the captures this object carries, convert each argument
    /// from the reference the caller passed, call the body, and hand the result back as a
    /// reference.
    fn define_thunk(
        &mut self,
        thunk: FuncId,
        base: &str,
        impl_fn: u32,
        captures: &CaptureStorage,
        arity: usize,
    ) -> Result<(), Unsupported> {
        let body = &self.ir.functions[impl_fn as usize];
        let parameters = carried_parameters(self.ir, impl_fn);
        let ret = body.ret;
        let target =
            self.functions[impl_fn as usize].ok_or_else(|| self.missing_body_reason(impl_fn))?;
        let signature = self.signature_of(&vec![any(); arity + 1], any())?;
        let captures = captures.clone();
        let name = format!("{base}_invoke");

        self.emit_function(thunk, signature, any(), &name, &mut |body, params| {
            let mut arguments = Vec::with_capacity(parameters.len());
            for ((offset, stored), passed) in captures
                .offsets
                .iter()
                .zip(&captures.stored_types)
                .zip(&parameters)
            {
                let clif = body
                    .carrier(*stored)
                    .clif()
                    .expect("a capture is never `Unit`");
                let value = body
                    .builder
                    .ins()
                    .load(clif, trusted(), params[0], *offset as i32);
                arguments.push(
                    body.convert(value, Some(*stored), *passed)?
                        .ok_or_else(|| Unsupported::from("a `Unit` capture"))?,
                );
            }
            for (index, ty) in parameters[captures.offsets.len()..].iter().enumerate() {
                // A `Unit` parameter is passed as the `Unit` instance, in a reference slot.
                let mut value = params[index + 1];
                if let Some(&Some(tested)) = body
                    .file
                    .ir
                    .function_bridge_parameters(impl_fn)
                    .get(captures.offsets.len() + index)
                {
                    value = body.check_function_argument(value, tested)?;
                }
                let Some(value) = body.convert(value, Some(any()), parameter_slot(*ty))? else {
                    return Err("a `Unit` lambda parameter".into());
                };
                arguments.push(value);
            }
            let func_ref = body.func_ref(target);
            let call = body.emit_call(func_ref, &arguments)?;
            let result = body.builder.inst_results(call).first().copied();
            // A `Unit`-returning lambda still answers with a reference: the runtime's `Unit`.
            let result = match result {
                Some(value) => body
                    .convert(value, Some(ret), any())?
                    .expect("a reference carrier"),
                None => body
                    .runtime_call("kt_unit", &[], any(), &[])?
                    .expect("`kt_unit` returns the singleton"),
            };
            body.builder.ins().return_(&[result]);
            body.terminate();
            Ok(())
        })
    }

    /// The holder type for a captured `var` of the given carrier, declared on first use.
    pub(super) fn holder_type(&mut self, elem: Ty) -> Result<DataId, Unsupported> {
        let clif = self
            .carrier(elem)
            .clif()
            .ok_or_else(|| "a captured `Unit` variable".to_string())?;
        let (_, instance_size, references) = layout(self.values, &[elem]);
        // A `Long` and a reference share one machine type but not one cell: the collector traces
        // only what the cell's descriptor lists, so the two need descriptors of their own.
        let kind = if references.is_empty() {
            "scalar"
        } else {
            "reference"
        };
        let key = format!("{clif}_{kind}");
        if let Some(id) = self.holders.get(&key) {
            return Ok(*id);
        }
        let base = format!("kt_ref_{key}");
        let descriptor = self.declare_local_data(&format!("kt_type_{base}"), false)?;
        let vtable = self.any_vtable()?;
        let any_type = self.import_data("kt_type_any")?;
        self.define_type_descriptor(
            descriptor,
            &base,
            super::objects::DescriptorShape {
                kotlin_name: "krusty.native.internal.SharedCell",
                instance_size,
                reference_offsets: &references,
                vtable: &vtable,
                vtable_symbol: None,
                itable: &[],
                function_invokes: &[],
                instantiable: true,
                superclass: any_type,
                interfaces: &[],
                reference_target: None,
                walk: super::objects::WalkMembers::default(),
                qualified_name: None,
                simple_name: None,
                class_names: 0,
            },
        )?;
        self.holders.insert(key, descriptor);
        Ok(descriptor)
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Allocate a function value and fill in what it captured.
    pub(super) fn lambda(&mut self, site: u32) -> Result<Option<Value>, Unsupported> {
        let Site { captures, sam, .. } = closure_site(self.file, self.file.ir.expr(site))
            .expect("only a closure site reaches here")?;
        // Converting a NULLABLE function value to a `fun interface` yields null when the value is
        // null — `isNull(nullableFun(true))` must answer true, not call `invoke` on a wrapper
        // around nothing. The checked lowering expresses such a conversion as a lambda whose one
        // capture is the value being converted, so the null test is on that capture.
        if let Some(target) = sam.as_ref() {
            if let [operand] = captures.as_slice() {
                if target.wraps_function_value && target.nullable {
                    return self.nullable_sam(site, *operand);
                }
            }
        }
        self.wrap_closure(site)
    }

    /// Build the object a closure site makes: its captures, then the allocation that holds them.
    fn wrap_closure(&mut self, site: u32) -> Result<Option<Value>, Unsupported> {
        let Site {
            captures, impl_fn, ..
        } = closure_site(self.file, self.file.ir.expr(site))
            .expect("only a closure site reaches here")?;
        let Some(items) = self.file.lambdas.get(&site) else {
            return Err(self.file.missing_body_reason(impl_fn).into());
        };
        if let Some(instance) = items.singleton {
            return Ok(Some(self.data_address(instance)));
        }
        let (descriptor, instance_size, storage) = (
            items.descriptor,
            items.instance_size,
            items.captures.clone(),
        );

        // Captures first, then the allocation: a capture that allocates must not leave a
        // half-built object for a collection to find.
        let mut values = Vec::with_capacity(captures.len());
        for (capture, ty) in captures.iter().zip(&storage.stored_types) {
            let Some(value) = self.coerce(*capture, *ty)? else {
                return Err("a `Unit` capture".into());
            };
            if self.terminated {
                return Ok(None);
            }
            values.push(value);
        }
        let object = self.allocate(descriptor, instance_size)?;
        for (value, offset) in values.into_iter().zip(&storage.offsets) {
            self.builder
                .ins()
                .store(trusted(), value, object, *offset as i32);
        }
        Ok(Some(object))
    }

    /// Call a function value: box each argument, dispatch through the invoke slot, convert the
    /// result back. Kotlin's own calling convention for a `FunctionN`.
    pub(super) fn invoke_function(
        &mut self,
        func: u32,
        args: &[u32],
        params: &[Ty],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(function) = self.receiver(func)? else {
            return Ok(None);
        };
        let mut arguments = Vec::with_capacity(args.len());
        for (argument, ty) in args.iter().zip(params) {
            // A `Unit` argument is passed as the `Unit` instance, in a reference slot.
            let slot = parameter_slot(*ty);
            let value = self.coerce(*argument, slot)?;
            if self.terminated {
                return Ok(None);
            }
            let Some(value) = value else {
                return Err("a `Unit` argument to a function value".into());
            };
            let Some(value) = self.convert(value, Some(slot), any())? else {
                return Err("a `Unit` argument to a function value".into());
            };
            arguments.push(value);
        }
        let result = self.dispatch_through(
            function,
            model::Dispatch::Function(arguments.len()),
            &vec![any(); arguments.len()],
            any(),
            &arguments,
        )?;
        match result {
            Some(value) if self.carrier(ret) != Carrier::Void => {
                self.convert(value, Some(any()), ret)
            }
            _ => Ok(None),
        }
    }

    /// A SAM conversion whose operand may be null: null in, null out; anything else takes the
    /// ordinary path and is wrapped.
    fn nullable_sam(&mut self, site: u32, operand: u32) -> Result<Option<Value>, Unsupported> {
        let value = self.reference(operand)?;
        if self.terminated {
            return Ok(None);
        }
        let zero = self.builder.ins().iconst(types::I64, 0);
        let is_null = self.builder.ins().icmp(IntCC::Equal, value, zero);
        let merge = self.builder.create_block();
        self.builder.append_block_param(merge, types::I64);
        let wrap = self.builder.create_block();
        let empty = self.builder.create_block();
        self.builder.ins().brif(is_null, empty, &[], wrap, &[]);

        self.continue_in(empty);
        self.builder.seal_block(empty);
        let null = self.builder.ins().iconst(types::I64, 0);
        self.builder.ins().jump(merge, &[BlockArg::Value(null)]);

        self.continue_in(wrap);
        self.builder.seal_block(wrap);
        let Some(object) = self.wrap_closure(site)? else {
            return Ok(None);
        };
        self.builder.ins().jump(merge, &[BlockArg::Value(object)]);

        self.continue_in(merge);
        self.builder.seal_block(merge);
        Ok(Some(self.builder.block_params(merge)[0]))
    }

    /// Call a function value that is already a `Value`, with arguments that already are too:
    /// `invoke_function`'s other half, for a caller holding values rather than expressions.
    pub(super) fn invoke_value(
        &mut self,
        function: Value,
        arguments: &[Value],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let result = self.dispatch_through(
            function,
            model::Dispatch::Function(arguments.len()),
            &vec![any(); arguments.len()],
            any(),
            arguments,
        )?;
        match result {
            Some(value) if self.carrier(ret) != Carrier::Void => {
                self.convert(value, Some(any()), ret)
            }
            _ => Ok(None),
        }
    }

    /// The cell a captured `var` lives in, so the closure and the frame that made it share one.
    pub(super) fn ref_new(
        &mut self,
        elem: Ty,
        init: Option<u32>,
    ) -> Result<Option<Value>, Unsupported> {
        let descriptor = self.file.holder_type(elem)?;
        let (offsets, instance_size, _) = super::functions::layout(self.file.values, &[elem]);
        let value = if let Some(init) = init {
            let Some(value) = self.coerce(init, elem)? else {
                return Err("a captured `Unit` variable".into());
            };
            Some(value)
        } else {
            None
        };
        if self.terminated {
            return Ok(None);
        }
        let holder = self.allocate(descriptor, instance_size)?;
        if let Some(value) = value {
            self.builder
                .ins()
                .store(trusted(), value, holder, offsets[0] as i32);
        }
        Ok(Some(holder))
    }

    pub(super) fn ref_get(&mut self, holder: u32, elem: Ty) -> Result<Option<Value>, Unsupported> {
        let Some(holder) = self.receiver(holder)? else {
            return Ok(None);
        };
        let (offsets, _, _) = super::functions::layout(self.file.values, &[elem]);
        let clif = self
            .carrier(elem)
            .clif()
            .ok_or_else(|| "a captured `Unit` variable".to_string())?;
        Ok(Some(self.builder.ins().load(
            clif,
            trusted(),
            holder,
            offsets[0] as i32,
        )))
    }

    /// A write to a captured `var`, which evaluates to the value written.
    pub(super) fn ref_set(
        &mut self,
        holder: u32,
        elem: Ty,
        value: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(holder) = self.receiver(holder)? else {
            return Ok(None);
        };
        let value = self.coerce(value, elem)?;
        if self.terminated {
            return Ok(None);
        }
        let Some(value) = value else {
            return Err("a `Unit` value assigned to a captured variable".into());
        };
        let (offsets, _, _) = super::functions::layout(self.file.values, &[elem]);
        self.builder
            .ins()
            .store(trusted(), value, holder, offsets[0] as i32);
        Ok(Some(value))
    }
}

/// What [`FileLowering::sam_table`] builds for the object a lambda becomes.
struct SamTables {
    vtable: Vec<FuncId>,
    itable: Vec<FuncId>,
    function_invokes: Vec<(usize, FuncId)>,
    interfaces: Vec<DataId>,
    kotlin_name: String,
}

#[cfg(test)]
mod tests {
    use krusty::compilation_target::CompilationTarget;
    use krusty::diag::DiagSink;
    use krusty::features::{LangFeatures, Session};
    use krusty::frontend::{analyze_source_set_streaming, PlatformProvider, SourceInput};
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
    use krusty::kotlin_version::KotlinVersion;
    use krusty::language_version::LanguageVersion;

    #[test]
    fn diverging_reified_cast_argument_to_function_value_terminates_cleanly() {
        let source = r#"
fun <R> apply(value: Int, block: (Int) -> R): R = block(value)

inline fun <reified T, R> mapped(value: Any, crossinline block: (T) -> R): R =
    apply(4) { block(value as T) }

fun main() {
    println(mapped<String, String>("z") { it })
}
"#;
        let stdlib = krusty::toolchain::kotlin_stdlib_klib_or_reason(CompilationTarget::Native)
            .unwrap_or_else(|reason| panic!("Native stdlib must be provisioned: {reason}"));
        let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            stdlib,
            KlibStdlibSemantics::Native,
        )])
        .expect("open Native stdlib");
        let lang = LanguageVersion::default_for(KotlinVersion::V2_5_0);
        let features = LangFeatures::for_release(KotlinVersion::V2_5_0, lang, lang);
        let inputs = [SourceInput::kotlin(source).with_file_stem("Sample")];
        let platform = PlatformProvider::new(CompilationTarget::Native, Box::new(libraries));
        let mut diags = DiagSink::new();
        let analysis = analyze_source_set_streaming(
            &inputs,
            platform,
            &Session::new(features, "sample"),
            &mut diags,
        );
        assert_eq!(diags.diags.len(), 0, "{:?}", diags.diags);
        let stems = vec!["Sample".to_string()];
        let target = crate::NativeTarget::new(crate::Arch::X86_64, crate::Os::Linux);
        let backend = crate::CraneliftBackend::new(target)
            .with_entry(crate::Entry::Main)
            .verified();
        let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
        assert_eq!(diags.diags.len(), 0, "{:?}", diags.diags);
        assert!(artifacts.iter().any(|(name, _)| name.ends_with(".o")));
    }
}
