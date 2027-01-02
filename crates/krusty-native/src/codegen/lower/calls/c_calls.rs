//! Direct C calls authenticated by a Native interop KLIB provider.
//!
//! The provider publishes the physical symbol only after joining an exact interop archive,
//! qualified annotation application, and external declaration. This boundary owns the remaining
//! representation check: only Kotlin values whose Native machine carrier is already the C ABI
//! carrier may cross it.

use super::*;

/// The value a call carries ahead of its arguments, with the type its declaration gives it when
/// that is not the class it is an instance of (the receiver of a numeric extension).
#[derive(Clone, Copy)]
pub(super) struct CCallReceiver {
    pub(super) value: u32,
    pub(super) declared: Option<Ty>,
}

impl BodyLowering<'_, '_, '_> {
    pub(super) fn direct_c_call(
        &mut self,
        function: &krusty::libraries::DirectCFunction,
        params: &[Ty],
        ret: Ty,
        defaults: &[u32],
        receiver: Option<CCallReceiver>,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let symbol = function.symbol();
        if !is_c_identifier(symbol) {
            return Err(declined!(
                "a call of a C function with no callable symbol (`{symbol}`)"
            ));
        }
        if !defaults.is_empty() {
            return Err(declined!(
                "a C function `{symbol}` called with omitted arguments"
            ));
        }
        if function.is_variadic() {
            return self.variadic_c_call(function, params, ret, receiver, args);
        }
        if params.len() != args.len() {
            return Err(declined!("a call of the variadic C function `{symbol}`"));
        }
        match function.abi() {
            krusty::libraries::CFunctionAbi::Interop => {
                if receiver.is_some() {
                    return Err(declined!("a C function `{symbol}` called with a receiver"));
                }
                for ty in params.iter().chain([&ret]) {
                    let c_string = is_string(*ty) && *ty != ret;
                    if matches!(self.carrier(*ty), Carrier::Ref) && !is_pointer(*ty) && !c_string {
                        return Err(declined!(
                            "a call of the C function `{symbol}` passing `{}`, which has no C representation here",
                            spelling(*ty)
                        ));
                    }
                }
                if is_values_ref(ret) {
                    return Err(declined!(
                        "a call of the C function `{symbol}` returning `{}`, which has no C representation here",
                        spelling(ret)
                    ));
                }
                let mut carried = Vec::with_capacity(params.len());
                let mut arguments = Vec::with_capacity(args.len());
                let mut strings = Vec::new();
                for (ty, argument) in params.iter().zip(args) {
                    if is_string(*ty) {
                        let Some(text) = self.string_argument(*argument, *ty)? else {
                            return Ok(None);
                        };
                        strings.push(arguments.len());
                        carried.push(Ty::Long);
                        arguments.push(text);
                    } else if is_values_ref(*ty) {
                        let Some(address) = self.pointer_argument(symbol, *ty, *argument)? else {
                            return Ok(None);
                        };
                        carried.push(Ty::Long);
                        arguments.push(address);
                    } else {
                        carried.push(*ty);
                        let Some(value) = self.coerce(*argument, *ty)? else {
                            return Err("a `Unit` argument".into());
                        };
                        if self.terminated {
                            return Ok(None);
                        }
                        arguments.push(value);
                    }
                }
                let Some(c_strings) = self.copy_c_strings(&mut arguments, &strings)? else {
                    return Ok(None);
                };
                let id = self.file.import(symbol, &carried, ret)?;
                let waits = !self.file.non_blocking_c_functions.contains(symbol);
                let result = self.foreign_call(waits, &mut |body| {
                    let func_ref = body.func_ref(id);
                    Ok(body.builder.ins().call(func_ref, &arguments))
                })?;
                self.free_c_strings(&c_strings)?;
                Ok(result)
            }
            krusty::libraries::CFunctionAbi::Runtime => {
                // The runtime's C functions take a number as the number it is: a `Double` crosses
                // as a double, an object as the pointer it is. The declaration's own types say
                // which, so a receiver of a numeric extension (`Double.pow`) is not boxed first.
                let params: Vec<Ty> = params.iter().map(|ty| ty.canonical_semantic()).collect();
                let ret = ret.canonical_semantic();
                let mut arguments = Vec::with_capacity(args.len() + 1);
                let mut carried = Vec::with_capacity(args.len() + 1);
                if let Some(CCallReceiver {
                    value: receiver,
                    declared,
                }) = receiver
                {
                    let receiver_ty = declared
                        .map(|ty| ty.canonical_semantic())
                        .filter(|ty| !matches!(self.carrier(*ty), Carrier::Ref));
                    match receiver_ty {
                        Some(ty) => {
                            let Some(value) = self.coerce(receiver, ty)? else {
                                return Ok(None);
                            };
                            arguments.push(value);
                            carried.push(ty);
                        }
                        None => {
                            arguments.push(self.reference(receiver)?);
                            carried.push(any());
                        }
                    }
                }
                carried.extend_from_slice(&params);
                arguments.extend(self.arguments(args, &params)?);
                if self.terminated {
                    return Ok(None);
                }
                self.runtime_call(symbol, &carried, ret, &arguments)
            }
        }
    }
}

fn c_pointer() -> TypeName {
    krusty::types::type_name("kotlinx/cinterop/CPointer")
}

/// Whether `ty` is a pointer type a C function crosses as an address: `CValuesRef<T>` or
/// `CPointer<T>`, either nullable. A `CPointer` is its address (`0` for `null`) in every position.
pub(super) fn is_pointer(ty: Ty) -> bool {
    is_values_ref(ty) || ty.non_null().nominal_classifier() == Some(c_pointer())
}

/// Whether `ty` is `CValuesRef<T>` or `CValuesRef<T>?`, the type Kotlin/Native declares for a C
/// pointer parameter.
pub(super) fn is_values_ref(ty: Ty) -> bool {
    ty.non_null()
        .nominal_classifier()
        .is_some_and(|name| name.matches("kotlinx/cinterop/CValuesRef"))
}

impl BodyLowering<'_, '_, '_> {
    /// The checked type of `id` when it is a `CPointer` the program declares, which a C call
    /// passes as its address.
    fn declared_pointer_type(&self, id: u32) -> Option<Ty> {
        self.checked_type(id).filter(|ty| {
            ty.non_null().nominal_classifier().is_some_and(|name| {
                name == c_pointer()
                    && krusty::backend::address_carriers::is_declared_address_class(
                        self.file.classifiers,
                        name,
                    )
            })
        })
    }
}

impl BodyLowering<'_, '_, '_> {
    /// The address an argument of a `CValuesRef<T>?` parameter passes: the address a `CPointer`
    /// holds, or `0` for `null`. Kotlin/Native passes `arg?.getPointer(memScope)`, and a
    /// `CPointer` answers itself. Any other `CValuesRef` needs a memory scope's allocation, which
    /// this backend does not have yet, so it is declined by name.
    fn pointer_argument(
        &mut self,
        symbol: &str,
        parameter: Ty,
        argument: u32,
    ) -> Result<Option<Value>, Unsupported> {
        // The checker upcasts the argument to the parameter's type. The upcast keeps the object,
        // so the pointer is what the operand of the coercion is. The peeling stops at the first
        // node checked as a `CPointer`: a call of a generic function keeps its declaration's own
        // result type and the coercion above it carries the substituted `CPointer<T>`, so reading
        // past that coercion would leave a node with no pointer type at all.
        let mut argument = argument;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.file.ir.expr(argument)
        {
            if self.declared_pointer_type(argument).is_some() {
                break;
            }
            argument = *arg;
        }
        if matches!(self.file.ir.expr(argument), IrExpr::Const(IrConst::Null)) {
            return Ok(Some(self.builder.ins().iconst(types::I64, 0)));
        }
        let Some(pointer) = self.declared_pointer_type(argument) else {
            return Err(declined!(
                "a call of the C function `{symbol}` passing a `{}` that is not a `CPointer` or `null` for `{}`, which needs a memory scope to allocate its pointer",
                self.checked_type(argument).map_or_else(|| "value of an unknown type".to_owned(), spelling),
                spelling(parameter)
            ));
        };
        let Some(value) = self.coerce(argument, pointer)? else {
            return Err("a pointer argument of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        Ok(Some(value))
    }
}

impl BodyLowering<'_, '_, '_> {
    /// Whether this target's C convention for a variadic call passes the number of vector
    /// registers in use in `%al` (System V on x86-64), which [`FileLowering::vector_count_stub`]
    /// sets. Floating-point variable arguments need it; no other target's convention does.
    fn sets_vector_register_count(&self) -> bool {
        self.file.module.isa().triple().architecture == target_lexicon::Architecture::X86_64
            && self.file.module.isa().default_call_conv()
                == cranelift_codegen::isa::CallConv::SystemV
    }

    /// A call of a C function declared `...`: the fixed arguments, then the variable ones the call
    /// lists, each passed as its C default promotion (`Byte`, `Short` and `Boolean` as `int`).
    ///
    /// The checker packs the variable part into the `vararg` array the declaration spells. A C
    /// callee reads no array, so the elements are taken from the packed literal and lowered one by
    /// one at their own types. Each call site has its own signature, so the call goes through the
    /// address of the one symbol the declaration's fixed part imports. A floating-point element
    /// also needs the number of vector registers in `%al`, which the stub sets on System V x86-64; on
    /// any other target it declines rather than pass a value the callee may not find.
    fn variadic_c_call(
        &mut self,
        function: &krusty::libraries::DirectCFunction,
        params: &[Ty],
        ret: Ty,
        receiver: Option<CCallReceiver>,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let symbol = function.symbol();
        let (Some((_, fixed)), Some((&packed, fixed_args))) =
            (params.split_last(), args.split_last())
        else {
            return Err(declined!(
                "a call of the variadic C function `{symbol}` with no variable argument list"
            ));
        };
        if receiver.is_some() || function.abi() != krusty::libraries::CFunctionAbi::Interop {
            return Err(declined!(
                "a call of the variadic C function `{symbol}` with a receiver"
            ));
        }
        if fixed.len() != fixed_args.len() {
            return Err(declined!("a call of the variadic C function `{symbol}`"));
        }
        let krusty::ir::IrExpr::Vararg {
            spreads, elements, ..
        } = self.file.ir.expr(packed).clone()
        else {
            return Err(declined!(
                "a call of the variadic C function `{symbol}` whose variable arguments are not listed at the call"
            ));
        };
        if spreads.iter().any(|spread| *spread) {
            return Err(declined!(
                "a spread into the variable arguments of the C function `{symbol}`"
            ));
        }
        for ty in fixed.iter().chain([&ret]) {
            if matches!(self.carrier(*ty), Carrier::Ref)
                && !((is_string(*ty) || is_values_ref(*ty)) && *ty != ret)
            {
                return Err(declined!(
                    "a call of the C function `{symbol}` passing `{}`, which has no C representation here",
                    spelling(*ty)
                ));
            }
        }
        // The checker coerces each element to the array's `Any?` element type; the C argument is
        // the operand it coerced, at its own type.
        let elements: Vec<u32> = elements
            .into_iter()
            .map(|element| match self.file.ir.expr(element) {
                krusty::ir::IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => *arg,
                _ => element,
            })
            .collect();
        // Every element is classified before any is lowered, so a declined call emits nothing.
        for element in &elements {
            let ty = self.file.ir.checked_type(*element);
            match ty.map(|ty| self.carrier(ty)) {
                Some(Carrier::Ref) if ty.is_some_and(is_string) => {}
                Some(Carrier::Scalar(clif, _)) if clif.is_int() => {}
                Some(Carrier::Scalar(..)) if self.sets_vector_register_count() => {}
                Some(Carrier::Scalar(..)) => {
                    return Err(declined!(
                        "a floating-point variable argument of the C function `{symbol}` on this target"
                    ))
                }
                _ => {
                    return Err(declined!(
                        "a variable argument of the C function `{symbol}` that has no C representation here"
                    ))
                }
            }
        }
        let mut strings = Vec::new();
        let mut arguments = Vec::with_capacity(fixed_args.len() + elements.len());
        let mut carried = Vec::with_capacity(fixed_args.len() + elements.len());
        for (ty, argument) in fixed.iter().zip(fixed_args) {
            if is_string(*ty) {
                let Some(text) = self.string_argument(*argument, *ty)? else {
                    return Ok(None);
                };
                strings.push(arguments.len());
                carried.push(Ty::Long);
                arguments.push(text);
            } else if is_values_ref(*ty) {
                let Some(address) = self.pointer_argument(symbol, *ty, *argument)? else {
                    return Ok(None);
                };
                carried.push(Ty::Long);
                arguments.push(address);
            } else {
                let Some(value) = self.coerce(*argument, *ty)? else {
                    return Err("a `Unit` argument".into());
                };
                if self.terminated {
                    return Ok(None);
                }
                carried.push(*ty);
                arguments.push(value);
            }
        }
        let fixed_count = carried.len();
        for element in &elements {
            let ty = self
                .file
                .ir
                .checked_type(*element)
                .expect("classified above");
            if is_string(ty) {
                let Some(text) = self.string_argument(*element, ty)? else {
                    return Ok(None);
                };
                strings.push(arguments.len());
                carried.push(Ty::Long);
                arguments.push(text);
                continue;
            }
            let Some(mut value) = self.coerce(*element, ty)? else {
                return Err(declined!("a `Unit` variable argument of `{symbol}`"));
            };
            if self.terminated {
                return Ok(None);
            }
            let Carrier::Scalar(_, signed) = self.carrier(ty) else {
                unreachable!("classified above");
            };
            let actual = self.builder.func.dfg.value_type(value);
            if actual.is_float() {
                // A float crosses a variable argument list as a double.
                if actual == types::F32 {
                    value = self.builder.ins().fpromote(types::F64, value);
                }
                carried.push(Ty::Double);
                arguments.push(value);
                continue;
            }
            if actual.bits() < 32 {
                value = if signed {
                    self.builder.ins().sextend(types::I32, value)
                } else {
                    self.builder.ins().uextend(types::I32, value)
                };
            }
            carried.push(if actual.bits() > 32 {
                Ty::Long
            } else {
                Ty::Int
            });
            arguments.push(value);
        }
        let Some(c_strings) = self.copy_c_strings(&mut arguments, &strings)? else {
            return Ok(None);
        };
        // The declaration's fixed part names the one imported symbol; each call site's signature
        // lists the variable arguments it passes.
        let declared: Vec<Ty> = carried[..fixed_count].to_vec();
        let id = self.file.import(symbol, &declared, ret)?;
        let signature = self.file.signature_of(&carried, ret)?;
        let floating_arguments = carried
            .iter()
            .filter(|ty| matches!(self.carrier(**ty), Carrier::Scalar(clif, _) if clif.is_float()))
            .count();
        let vector_registers =
            vector_register_count(self.sets_vector_register_count(), floating_arguments);
        let stub = if vector_registers == 0 {
            None
        } else {
            // The callee reads, from `%al`, how many vector registers hold arguments. The stub
            // sets it and jumps to the symbol, leaving every argument register as the call set it.
            Some(self.file.vector_count_stub(
                symbol,
                id,
                vector_registers,
                &carried,
                signature.clone(),
            )?)
        };
        let result = self.foreign_call(true, &mut |body| {
            Ok(match stub {
                None => {
                    let func_ref = body.func_ref(id);
                    let address = body.builder.ins().func_addr(types::I64, func_ref);
                    let signature = body.builder.import_signature(signature.clone());
                    body.builder
                        .ins()
                        .call_indirect(signature, address, &arguments)
                }
                Some(stub) => {
                    let func_ref = body.func_ref(stub);
                    body.builder.ins().call(func_ref, &arguments)
                }
            })
        })?;
        self.free_c_strings(&c_strings)?;
        Ok(result)
    }

    /// A call into C. The runtime's mutator lock is released for its duration and taken again
    /// before the exception check, so a C function that blocks, or calls back into Kotlin on this
    /// or another thread, does not hold every other thread of the program (`kt_native_enter` and
    /// `kt_native_leave`, which also keep this frame's references roots while it is away).
    ///
    /// A function that `waits` as little as the compiler can prove (see
    /// [`super::CraneliftBackend::with_non_blocking_c_functions`]) is called in place: it ends
    /// after a fixed run of its own instructions, so no other thread has anything to gain from the
    /// lock and nothing it calls can raise an exception or reach a safepoint.
    pub(super) fn foreign_call(
        &mut self,
        waits: bool,
        call: &mut dyn FnMut(&mut Self) -> Result<Inst, Unsupported>,
    ) -> Result<Option<Value>, Unsupported> {
        if !waits {
            let call = call(self)?;
            return Ok(self.builder.inst_results(call).first().copied());
        }
        let enter = self.file.import("kt_native_enter", &[], any())?;
        let leave = self.file.import("kt_native_leave", &[any()], Ty::Unit)?;
        let enter = self.func_ref(enter);
        let entered = self.builder.ins().call(enter, &[]);
        let thread = self.builder.inst_results(entered)[0];
        let call = call(self)?;
        let result = self.builder.inst_results(call).first().copied();
        let leave = self.func_ref(leave);
        self.builder.ins().call(leave, &[thread]);
        self.check_pending()?;
        Ok(result)
    }

    /// The `String` that `argument` evaluates to, which a C call turns into a C string only once
    /// every argument exists (see [`Self::copy_c_strings`]).
    fn string_argument(&mut self, argument: u32, ty: Ty) -> Result<Option<Value>, Unsupported> {
        let Some(text) = self.coerce(argument, ty)? else {
            return Err("a `Unit` argument".into());
        };
        if self.terminated {
            return Ok(None);
        }
        Ok(Some(text))
    }

    /// Replace each `String` in `arguments` at the `strings` positions with the address of a copy
    /// of its UTF-8 text in interop memory (`0` for a null string), valid for the length of the one
    /// call. kotlinc converts inside the call's `memScoped` once every argument has been
    /// evaluated, so a later argument that throws or never returns leaves nothing to release.
    fn copy_c_strings(
        &mut self,
        arguments: &mut [Value],
        strings: &[usize],
    ) -> Result<Option<Vec<Value>>, Unsupported> {
        let mut copies = Vec::with_capacity(strings.len());
        for position in strings {
            let address = self.runtime_call(
                "kt_string_to_c",
                &[any()],
                Ty::Long,
                &[arguments[*position]],
            )?;
            let Some(address) = address else {
                return Ok(None);
            };
            arguments[*position] = address;
            copies.push(address);
        }
        Ok(Some(copies))
    }

    /// Release the copies [`Self::copy_c_strings`] made once the call has returned.
    fn free_c_strings(&mut self, addresses: &[Value]) -> Result<(), Unsupported> {
        for address in addresses {
            self.runtime_call("Kotlin_interop_free", &[Ty::Long], Ty::Unit, &[*address])?;
        }
        Ok(())
    }
}

/// Whether `ty` is `kotlin.String` or `kotlin.String?`, which a C call receives as a C string.
fn is_string(ty: Ty) -> bool {
    ty.non_null()
        .nominal_classifier()
        .is_some_and(|name| name.matches("kotlin/String"))
}

pub(super) fn spelling(ty: Ty) -> String {
    let nullable = if ty.is_nullable() { "?" } else { "" };
    match ty.non_null().obj_internal() {
        Some(name) => format!("{}{nullable}", name.render().replace('/', ".")),
        None => format!("{ty:?}"),
    }
}

fn is_c_identifier(symbol: &str) -> bool {
    let mut characters = symbol.chars();
    characters
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && characters.all(|rest| rest == '_' || rest.is_ascii_alphanumeric())
}

/// The number of vector registers a variadic call reports to its callee. Only a convention that
/// passes the count in a register (System V on x86-64) reports one; every other target makes an
/// ordinary indirect call, whatever floating-point parameters the declaration fixes.
fn vector_register_count(sets_count: bool, floating_arguments: usize) -> usize {
    if sets_count {
        floating_arguments.min(8)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::{is_c_identifier, vector_register_count};

    #[test]
    fn a_target_without_a_vector_count_register_reports_none() {
        assert_eq!(vector_register_count(false, 0), 0);
        assert_eq!(vector_register_count(false, 1), 0);
        assert_eq!(vector_register_count(false, 12), 0);
    }

    #[test]
    fn the_system_v_count_is_capped_at_the_eight_vector_registers() {
        assert_eq!(vector_register_count(true, 0), 0);
        assert_eq!(vector_register_count(true, 3), 3);
        assert_eq!(vector_register_count(true, 12), 8);
    }

    #[test]
    fn only_linkable_c_identifiers_are_accepted() {
        assert!(is_c_identifier("fixture_sum"));
        assert!(is_c_identifier("_fixture2"));
        assert!(!is_c_identifier(""));
        assert!(!is_c_identifier("2fixture"));
        assert!(!is_c_identifier("fixture unsupported: no symbol"));
    }
}
