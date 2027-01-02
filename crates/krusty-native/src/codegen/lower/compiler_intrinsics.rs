//! Ordinary dependency-call forms of compiler-supplied operations.
//!
//! Source operators normally arrive as `IrIntrinsic`. A callable reference to the same selected
//! declaration, and every call of a target-stdlib intrinsic such as a bit reinterpretation, arrives
//! as an external call instead, retaining the provider's exact compiler-intrinsic fact. This
//! boundary consumes that identity; it never reconstructs one from an owner or callable spelling.
//! The one exception is the raw pointer operations (`native_pointers`), which the platform stdlib
//! declares as bodyless externals without a provider fact: Native recognizes each by the complete
//! declaration signature of its callee.

use super::*;
use krusty::backend::throwable_storage::{
    suppression_list_type, StackAccessor, SuppressionAccessor,
};

impl<'a> BodyLowering<'a, '_, '_> {
    /// The provider's bit reinterpretation of `operand`, a `from` scalar, as the equal-width `to`.
    fn reinterpret_bits(
        &mut self,
        operand: u32,
        from: Ty,
        to: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        if !matches!(
            (from, to),
            (Ty::Float, Ty::Int)
                | (Ty::Double, Ty::Long)
                | (Ty::Int, Ty::Float)
                | (Ty::Long, Ty::Double)
        ) {
            return Err(declined!(
                "a scalar reinterpretation from `{from:?}` to `{to:?}`"
            ));
        }
        let Some(value) = self.coerce(operand, from)? else {
            return Err("a scalar reinterpretation of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        let clif = self
            .carrier(to)
            .clif()
            .expect("a validated reinterpretation target has a scalar carrier");
        Ok(Some(self.bits_of(value, clif)))
    }

    /// C promotes a signed operand with its sign intact even when the destination is unsigned.
    fn c_integer_conversion(
        &mut self,
        receiver: u32,
        operand: Ty,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let target = ret.canonical_semantic();
        if !matches!(
            target,
            Ty::Byte
                | Ty::Short
                | Ty::Int
                | Ty::Long
                | Ty::UByte
                | Ty::UShort
                | Ty::UInt
                | Ty::ULong
        ) {
            return Err(declined!("a C integer conversion to `{ret:?}`"));
        }
        let Some(value) = self.coerce(receiver, operand)? else {
            return Err("a C integer conversion of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        self.convert_carriers(value, Some(operand), target)
    }

    /// Whether a `Char` code unit lies in one half of the UTF-16 surrogate block: one unsigned
    /// comparison of its offset from the half's first code unit.
    fn char_is_surrogate(
        &mut self,
        half: krusty::libraries::SurrogateHalf,
        operand: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(value) = self.coerce(operand, Ty::Char)? else {
            return Err("a surrogate test of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        let units = half.code_units();
        let offset = self
            .builder
            .ins()
            .iadd_imm_s(value, -i64::from(*units.start()));
        let width = i64::from(units.end() - units.start());
        Ok(Some(self.builder.ins().icmp_imm_u(
            IntCC::UnsignedLessThanOrEqual,
            offset,
            width,
        )))
    }

    /// An authenticated one-operand intrinsic the runtime answers: `symbol` takes `value` at its
    /// own width `operand` and returns `ret`.
    fn scalar_runtime_call(
        &mut self,
        symbol: &'static str,
        operand: Ty,
        value: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(argument) = self.coerce(value, operand)? else {
            return Err("an exact runtime-answered intrinsic with a `Unit` operand".into());
        };
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call(symbol, &[operand], ret, &[argument])
    }

    fn primitive_unary(
        &mut self,
        operation: krusty::backend::BackendCompilerIntrinsic,
        operand: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        use krusty::backend::BackendCompilerIntrinsic;
        use krusty::libraries::PrimitiveUnaryIntrinsic;

        let Some(value) = self.coerce(operand, ret)? else {
            return Err("a primitive unary operator on `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        let floating = matches!(ret.non_null(), Ty::Float | Ty::Double);
        Ok(Some(match operation {
            BackendCompilerIntrinsic::PrimitiveBitNot if !floating => {
                self.builder.ins().bnot(value)
            }
            BackendCompilerIntrinsic::PrimitiveUnary(PrimitiveUnaryIntrinsic::Identity) => value,
            BackendCompilerIntrinsic::PrimitiveUnary(PrimitiveUnaryIntrinsic::Negate) => {
                if floating {
                    self.builder.ins().fneg(value)
                } else {
                    self.builder.ins().ineg(value)
                }
            }
            _ => {
                return Err(declined!(
                    "the primitive operator `{operation:?}` on `{ret:?}`"
                ))
            }
        }))
    }

    /// `KClass<*>.findAssociatedObject(keyClass)` of the platform stdlib: the object the rows of
    /// the link associate with the receiver's class under the key's class, or `null`.
    fn associated_object_lookup(
        &mut self,
        dispatch_receiver: Option<u32>,
        args: &[u32],
        extension_receiver_parameter: Option<u32>,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some((receiver, key)) =
            exact_extension_pair(dispatch_receiver, args, extension_receiver_parameter)
        else {
            return Err("an associated-object lookup with malformed operands".into());
        };
        let klass = self.reference(receiver)?;
        let key = self.reference(key)?;
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call(
            "kt_find_associated_object",
            &[any(), any()],
            ret,
            &[klass, key],
        )
    }

    /// A builtin scalar's own `hashCode()`, by the rule Kotlin fixes for the receiver's type.
    fn primitive_hash_code(&mut self, operand: u32) -> Result<Option<Value>, Unsupported> {
        let Some(ty) = self.checked_type(operand) else {
            return Err("a primitive `hashCode` without a checked receiver type".into());
        };
        if !matches!(
            ty,
            Ty::Boolean
                | Ty::Char
                | Ty::Byte
                | Ty::Short
                | Ty::Int
                | Ty::Long
                | Ty::Float
                | Ty::Double
        ) {
            return Err(declined!("a primitive `hashCode` on `{ty:?}`"));
        }
        let Some(value) = self.coerce(operand, ty)? else {
            return Err("a primitive `hashCode` on `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        self.value_hash(value, ty).map(Some)
    }

    /// Realize the exact provider operation a dependency callable's realization carries: a
    /// member's as its realization, a package function's as its intrinsic. A call of the
    /// declaration and a read of the property it is the getter of reach the same operation.
    pub(super) fn realized_operation_call(
        &mut self,
        site: u32,
        realization: &krusty::backend::BackendCallableFact,
        dispatch_receiver: Option<u32>,
        args: &[u32],
        extension_receiver_parameter: Option<u32>,
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        if let Some(accessor) = realization
            .declared_signature()
            .and_then(SuppressionAccessor::from_declaration)
        {
            return Some(self.throwable_suppression_access(
                dispatch_receiver,
                args,
                extension_receiver_parameter,
                accessor,
                ret,
            ));
        }
        if let Some(accessor) = realization
            .declared_signature()
            .and_then(StackAccessor::from_declaration)
        {
            return Some(self.throwable_stack_access(
                dispatch_receiver,
                args,
                extension_receiver_parameter,
                accessor,
            ));
        }
        if let Some(operand) = realization
            .declared_signature()
            .and_then(krusty::backend::DependencyCallableSignature::native_c_integer_conversion)
        {
            let Some(receiver) =
                exact_extension_operand(dispatch_receiver, args, extension_receiver_parameter)
            else {
                return Some(Err("a C integer conversion with malformed operands".into()));
            };
            return Some(self.c_integer_conversion(receiver, operand, ret));
        }
        if let Some(access) = realization
            .declared_signature()
            .and_then(krusty::backend::DependencyCallableSignature::native_memory_access)
        {
            return Some(self.native_memory_access(access, args, ret));
        }
        if realization
            .declared_signature()
            .is_some_and(krusty::backend::DependencyCallableSignature::is_native_pointer_size)
        {
            if !args.is_empty() || ret != Ty::Int {
                return Some(Err("a pointer size with malformed operands".into()));
            }
            // Every Native target addresses with one 64-bit word.
            return Some(Ok(Some(self.builder.ins().iconst(types::I32, 8))));
        }
        if realization
            .declared_signature()
            .is_some_and(krusty::backend::DependencyCallableSignature::is_static_c_function)
        {
            return Some(self.static_c_function(args));
        }
        if realization
            .declared_signature()
            .is_some_and(krusty::backend::DependencyCallableSignature::is_associated_object_lookup)
        {
            return Some(self.associated_object_lookup(
                dispatch_receiver,
                args,
                extension_receiver_parameter,
                ret,
            ));
        }
        if realization
            .declared_signature()
            .is_some_and(krusty::backend::DependencyCallableSignature::is_native_cpointer_raw_value)
        {
            let Some(receiver) =
                exact_extension_operand(dispatch_receiver, args, extension_receiver_parameter)
            else {
                return Some(Err("a `getRawValue` with malformed operands".into()));
            };
            return Some(self.address_value_read(receiver, ret));
        }
        let intrinsic = realization
            .compiler_intrinsic
            .or(realization.member_realization.compiler_intrinsic())
            .or_else(|| self.unsigned_array_carrier_access(realization));
        if let Some(operation) = super::native_pointers::pointer_operation(
            realization.declaration_owner,
            &realization.name,
            realization.source_receiver,
            &realization.params,
            realization.ret,
        ) {
            return Some(self.native_pointer(operation, dispatch_receiver, args, ret));
        }
        self.compiler_intrinsic_call(
            site,
            intrinsic,
            dispatch_receiver,
            args,
            DeclaredOperands {
                operation: super::super::dependency_intrinsics::called_operation(
                    intrinsic,
                    realization.semantic_role,
                    self.file.ir.reference,
                ),
                receiver: match realization.declaration_owner {
                    Some(krusty::types::SemanticCallableOwner::Classifier(owner)) => {
                        Some(Ty::obj_name(owner))
                    }
                    _ => None,
                },
                params: &realization.params,
                extension_receiver_parameter,
            },
            ret,
        )
    }

    /// The getter of a dependency property whose realization is an exact provider operation,
    /// so its read lowers as the call of that getter does.
    pub(super) fn operation_getter(
        &self,
        target: krusty::fir::ExternalPropertyId,
    ) -> Option<&'a krusty::backend::BackendCallableFact> {
        let callables = self.file.callables;
        let getter = callables.callable(callables.property(target)?.getter)?;
        if getter
            .declared_signature()
            .and_then(SuppressionAccessor::from_declaration)
            == Some(SuppressionAccessor::Getter)
            || getter
                .declared_signature()
                .and_then(StackAccessor::from_declaration)
                .is_some()
        {
            return Some(getter);
        }
        let intrinsic = getter
            .compiler_intrinsic
            .or(getter.member_realization.compiler_intrinsic());
        super::super::dependency_intrinsics::called_operation(
            intrinsic,
            getter.semantic_role,
            self.file.ir.reference,
        )
        .map(|_| getter)
    }

    pub(super) fn throwable_suppression_setter(
        &self,
        target: krusty::fir::ExternalPropertyId,
    ) -> Option<&'a krusty::backend::BackendCallableFact> {
        let callables = self.file.callables;
        let setter = callables.callable(callables.property(target)?.setter?)?;
        (setter
            .declared_signature()
            .and_then(SuppressionAccessor::from_declaration)
            == Some(SuppressionAccessor::Setter))
        .then_some(setter)
    }

    /// The stack a `Throwable` carries: the addresses its construction captured, and the frames
    /// they decode to, which the runtime builds on first read as Kotlin/Native's `by lazy` does.
    fn throwable_stack_access(
        &mut self,
        receiver: Option<u32>,
        args: &[u32],
        extension: Option<u32>,
        accessor: StackAccessor,
    ) -> Result<Option<Value>, Unsupported> {
        let (Some(receiver), None, []) = (receiver, extension, args) else {
            return Err("a Throwable stack accessor with malformed operands".into());
        };
        let object = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        self.null_check(object)?;
        match accessor {
            StackAccessor::Addresses => {
                let pointer =
                    self.carrier(krusty::backend::throwable_storage::stack_addresses_type());
                let pointer = pointer.clif().expect("a native array is a reference");
                Ok(Some(self.builder.ins().load(
                    pointer,
                    trusted(),
                    object,
                    crate::classes::THROWABLE_STACK_TRACE_OFFSET as i32,
                )))
            }
            StackAccessor::Frames => self.runtime_call_unchecked(
                "kt_throwable_stack_frames",
                &[any()],
                krusty::backend::throwable_storage::stack_frames_type(),
                &[object],
            ),
        }
    }

    fn throwable_suppression_access(
        &mut self,
        receiver: Option<u32>,
        args: &[u32],
        extension: Option<u32>,
        accessor: SuppressionAccessor,
        result: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let list = suppression_list_type();
        let (Some(receiver), None) = (receiver, extension) else {
            return Err("a Throwable suppression accessor without an ordinary receiver".into());
        };
        let offset = crate::classes::THROWABLE_SUPPRESSED_OFFSET as i32;
        let object = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        match (accessor, args) {
            (SuppressionAccessor::Getter, []) if result == list => {
                self.null_check(object)?;
                let pointer = self
                    .carrier(list)
                    .clif()
                    .expect("a nullable list is a reference");
                Ok(Some(self.builder.ins().load(
                    pointer,
                    trusted(),
                    object,
                    offset,
                )))
            }
            (SuppressionAccessor::Setter, [source]) if result == Ty::Unit => {
                let value = self.reference(*source)?;
                if !self.terminated {
                    self.null_check(object)?;
                    self.builder.ins().store(trusted(), value, object, offset);
                }
                Ok(None)
            }
            _ => Err("a Throwable suppression accessor with malformed operands".into()),
        }
    }

    /// Realize an exact provider operation reached through an ordinary member call.
    ///
    /// Returns `None` only when the selected declaration has no operation handled here, allowing
    /// the caller to continue through ordinary dependency realization.
    pub(super) fn compiler_intrinsic_call(
        &mut self,
        site: u32,
        intrinsic: Option<krusty::backend::BackendCompilerIntrinsic>,
        receiver: Option<u32>,
        args: &[u32],
        declared: DeclaredOperands<'_>,
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let extension_receiver_parameter = declared.extension_receiver_parameter;
        if let Some(plan) = declared.operation {
            use super::super::dependency_intrinsics::DependencyOperation;
            return Some(match plan {
                DependencyOperation::ListStorage(
                    plan @ krusty::libraries::ListStorageConstruction::ReadonlyArrayView,
                ) => {
                    let Some(array) =
                        exact_extension_operand(receiver, args, extension_receiver_parameter)
                    else {
                        return Some(Err("an array view with malformed operands".into()));
                    };
                    if !ret.is_reference() {
                        return Some(Err("an array view with a non-reference result".into()));
                    }
                    self.list_storage_construction(plan, &[array])
                }
                DependencyOperation::ListStorage(plan) => {
                    if receiver.is_some()
                        || extension_receiver_parameter.is_some()
                        || !ret.is_reference()
                    {
                        return Some(Err(
                            "a list storage construction with malformed receiver or result".into(),
                        ));
                    }
                    self.list_storage_construction(plan, args)
                }
                DependencyOperation::IterableToList => {
                    let iterable = match (receiver, args, extension_receiver_parameter) {
                        (Some(iterable), [], None) => iterable,
                        (None, [iterable], Some(0)) => *iterable,
                        _ => return Some(Err("a malformed `Iterable.toList`".into())),
                    };
                    if !ret.is_reference() {
                        return Some(Err(
                            "an `Iterable.toList` with a non-reference result".into()
                        ));
                    }
                    self.iterable_to_list(iterable)
                }
                DependencyOperation::StringPlus => {
                    let Some((left, right)) =
                        exact_extension_pair(receiver, args, extension_receiver_parameter)
                    else {
                        return Some(Err("a malformed `String.plus`".into()));
                    };
                    if ret != Ty::obj("kotlin/String") {
                        return Some(Err("a `String.plus` with a non-String result".into()));
                    }
                    self.string_plus(left, right, ret)
                }
                DependencyOperation::StringCompare => {
                    let (Some(left), [right], None) =
                        (receiver, args, extension_receiver_parameter)
                    else {
                        return Some(Err("a malformed `String.compareTo`".into()));
                    };
                    if ret != Ty::Int {
                        return Some(Err("a `String.compareTo` with a non-Int result".into()));
                    }
                    self.string_compare(left, *right)
                }
                DependencyOperation::PrimitiveHashCode => {
                    let (Some(operand), [], None) = (receiver, args, extension_receiver_parameter)
                    else {
                        return Some(Err("a malformed primitive `hashCode`".into()));
                    };
                    if ret != Ty::Int {
                        return Some(Err("a primitive `hashCode` with a non-Int result".into()));
                    }
                    self.primitive_hash_code(operand)
                }
                DependencyOperation::ScalarEquality => {
                    let (None, [left, right], None) =
                        (receiver, args, extension_receiver_parameter)
                    else {
                        return Some(Err("a malformed scalar equality".into()));
                    };
                    if ret != Ty::Boolean {
                        return Some(Err("a scalar equality with a non-Boolean result".into()));
                    }
                    self.binary(site, IrBinOp::Eq, *left, *right, None)
                }
                // The iteration protocol's own member: the member path realizes it through the
                // receiver's runtime descriptor, exactly as it realizes a source call of it.
                DependencyOperation::PrimitiveIteratorNext => return None,
                DependencyOperation::AssertionSwitch => {
                    if receiver.is_some()
                        || extension_receiver_parameter.is_some()
                        || !args.is_empty()
                        || ret != Ty::Boolean
                    {
                        return Some(Err("an assertion switch with malformed operands".into()));
                    }
                    // kotlinc-native enables assertions only under `-ea`, and this target has no
                    // such option, so both switches answer the default build: off.
                    Ok(Some(self.builder.ins().iconst(types::I8, 0)))
                }
                DependencyOperation::ResultFailureException => {
                    let (Some(failure), [], None) = (receiver, args, extension_receiver_parameter)
                    else {
                        return Some(Err("a malformed `Result.Failure.exception` getter".into()));
                    };
                    if ret != Ty::obj("kotlin/Throwable") {
                        return Some(Err(
                            "a `Result.Failure.exception` getter with a non-Throwable result"
                                .into(),
                        ));
                    }
                    let value = match self.reference(failure) {
                        Ok(value) if !self.terminated => value,
                        Ok(_) => return Some(Ok(None)),
                        Err(error) => return Some(Err(error)),
                    };
                    if let Err(error) = self.null_check(value) {
                        return Some(Err(error));
                    }
                    self.runtime_call("kt_result_failure_exception", &[any()], any(), &[value])
                        .and_then(|value| match value {
                            Some(value) => self.convert(value, Some(any()), ret),
                            None => Ok(None),
                        })
                }
            });
        }
        if intrinsic == Some(krusty::backend::BackendCompilerIntrinsic::ReinterpretBits) {
            let operand = match (receiver, args) {
                (Some(receiver), []) => receiver,
                (None, [argument]) => *argument,
                _ => {
                    return Some(Err(
                        "an exact scalar reinterpretation with malformed operands".into(),
                    ))
                }
            };
            let from = match self.checked_type(operand) {
                Some(from) => from.non_null(),
                None => {
                    return Some(Err(
                        "an exact scalar reinterpretation without a checked operand type".into(),
                    ))
                }
            };
            return Some(self.reinterpret_bits(operand, from, ret));
        }
        // A primitive operator member — `a.and(b)` in an expanded library body — is the binary
        // operation its source operator form lowers to.
        if let Some(op) = intrinsic.and_then(IrBinOp::of_primitive_operator) {
            let (Some(lhs), [rhs]) = (receiver, args) else {
                return Some(Err("a primitive operator with malformed operands".into()));
            };
            let check =
                intrinsic.and_then(krusty::libraries::CompilerIntrinsic::zero_divisor_check);
            return Some(self.binary(site, op, lhs, *rhs, check));
        }
        // `a.inv()`, `a.unaryMinus()` and `a.unaryPlus()` — the operators with no operand but
        // the receiver, at the result's carrier as the source operator forms are.
        if let Some(
            operation @ (krusty::backend::BackendCompilerIntrinsic::PrimitiveBitNot
            | krusty::backend::BackendCompilerIntrinsic::PrimitiveUnary(_)),
        ) = intrinsic
        {
            let (Some(operand), []) = (receiver, args) else {
                return Some(Err(
                    "a primitive unary operator with malformed operands".into()
                ));
            };
            return Some(self.primitive_unary(operation, operand, ret));
        }
        let scalar_extension_operand = |operand: Ty| {
            let value = exact_extension_operand(receiver, args, extension_receiver_parameter)?;
            (self.checked_type(value).map(Ty::non_null) == Some(operand)).then_some(value)
        };
        match intrinsic {
            Some(krusty::backend::BackendCompilerIntrinsic::CollectionSizeOrDefault) => {
                let Some((iterable, fallback)) =
                    exact_extension_pair(receiver, args, extension_receiver_parameter)
                else {
                    return Some(Err(
                        "an exact collection sizing helper with malformed operands".into(),
                    ));
                };
                if ret != Ty::Int || self.checked_type(fallback) != Some(Ty::Int) {
                    return Some(Err(
                        "an exact collection sizing helper with a mismatched signature".into(),
                    ));
                }
                return Some(self.collection_size_or_default(iterable, fallback));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::TextTrim) => {
                let Some(value) =
                    exact_extension_operand(receiver, args, extension_receiver_parameter)
                else {
                    return Some(Err("an exact text trim with malformed operands".into()));
                };
                return Some(self.text_trim(value, ret));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::ClosedRangeContains) => {
                let operands = match (receiver, args) {
                    (Some(range), [value]) => (range, *value),
                    (None, [range, value]) if extension_receiver_parameter == Some(0) => {
                        (*range, *value)
                    }
                    _ => return Some(Err("a range membership with malformed operands".into())),
                };
                // Only the runtime's own range objects are answered here. A floating-point,
                // comparable or program range is a class whose `contains` extension body runs as
                // the library declares it.
                if !self.is_runtime_range(operands.0) {
                    return None;
                }
                return Some(self.facade_range_contains(operands.0, operands.1));
            }
            Some(
                operation @ (krusty::backend::BackendCompilerIntrinsic::RangeUntil
                | krusty::backend::BackendCompilerIntrinsic::RangeDownTo),
            ) => {
                let Some((start, end)) =
                    exact_extension_pair(receiver, args, extension_receiver_parameter)
                else {
                    return Some(Err("an exact range builder with malformed operands".into()));
                };
                return Some(self.intrinsic_range_builder(operation, start, end, ret));
            }
            Some(
                operation @ (krusty::backend::BackendCompilerIntrinsic::UnsignedDivide { operand }
                | krusty::backend::BackendCompilerIntrinsic::UnsignedRemainder {
                    operand,
                }),
            ) => {
                let (None, [left, right]) = (receiver, args) else {
                    return Some(Err("an unsigned division with malformed operands".into()));
                };
                if ret != operand {
                    return Some(Err("an unsigned division with a mismatched result".into()));
                }
                let remainder = matches!(
                    operation,
                    krusty::backend::BackendCompilerIntrinsic::UnsignedRemainder { .. }
                );
                return Some(self.unsigned_division(operand, remainder, *left, *right));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::ResultFailure(operation)) => {
                if receiver.is_some() {
                    return Some(Err("a Result helper with a dispatch receiver".into()));
                }
                return Some(self.result_operation(operation, args, ret));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::RadixToString { operand }) => {
                let (None, [value, radix]) = (receiver, args) else {
                    return Some(Err("a radix rendering with malformed operands".into()));
                };
                let symbol = match operand {
                    Ty::Int => "kt_int_to_string_radix",
                    Ty::Long => "kt_long_to_string_radix",
                    _ => return Some(Err("a radix rendering of an unsupported width".into())),
                };
                if ret != Ty::obj("kotlin/String") {
                    return Some(Err("a radix rendering with a non-String result".into()));
                }
                let params = [operand, Ty::Int];
                return Some((|| {
                    let arguments = self.arguments(&[*value, *radix], &params)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    self.runtime_call(symbol, &params, ret, &arguments)
                })());
            }
            Some(krusty::backend::BackendCompilerIntrinsic::SteadyTime(unit)) => {
                let (None, []) = (receiver, args) else {
                    return Some(Err("a clock read with operands".into()));
                };
                let symbol = match unit {
                    krusty::libraries::SteadyTimeUnit::Millis => "kt_steady_time_millis",
                    krusty::libraries::SteadyTimeUnit::Micros => "kt_steady_time_micros",
                    krusty::libraries::SteadyTimeUnit::Nanos => "kt_steady_time_nanos",
                };
                return Some(self.runtime_call(symbol, &[], ret, &[]));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::WallClockNanos) => {
                let (None, []) = (receiver, args) else {
                    return Some(Err("a clock read with operands".into()));
                };
                return Some(self.runtime_call("kt_wall_clock_nanos", &[], ret, &[]));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::StringRangeEquals) => {
                let operands = match (receiver, args, extension_receiver_parameter) {
                    (Some(this), [this_offset, other, other_offset, length], None) => {
                        [this, *this_offset, *other, *other_offset, *length]
                    }
                    (None, &[this, this_offset, other, other_offset, length], Some(0)) => {
                        [this, this_offset, other, other_offset, length]
                    }
                    _ => {
                        return Some(Err(
                            "a String range comparison with malformed operands".into()
                        ))
                    }
                };
                if ret != Ty::Boolean {
                    return Some(Err(
                        "a String range comparison with a non-Boolean result".into()
                    ));
                }
                let string = Ty::obj("kotlin/String");
                let params = [string, Ty::Int, string, Ty::Int, Ty::Int];
                return Some((|| {
                    let arguments = self.arguments(&operands, &params)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    self.runtime_call("kt_string_range_equals", &params, ret, &arguments)
                })());
            }
            Some(krusty::backend::BackendCompilerIntrinsic::StringReplaceChar) => {
                let operands = match (receiver, args, extension_receiver_parameter) {
                    (Some(this), [old_char, new_char], None) => [this, *old_char, *new_char],
                    (None, &[this, old_char, new_char], Some(0)) => [this, old_char, new_char],
                    _ => {
                        return Some(Err("a String replacement with malformed operands".into()));
                    }
                };
                let string = Ty::obj("kotlin/String");
                if ret != string {
                    return Some(Err("a String replacement with a non-String result".into()));
                }
                let params = [string, Ty::Char, Ty::Char];
                return Some((|| {
                    let arguments = self.arguments(&operands, &params)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    self.runtime_call("kt_string_replace_char", &params, ret, &arguments)
                })());
            }
            Some(krusty::backend::BackendCompilerIntrinsic::StringIndexOf { sought, last }) => {
                let operands = match (receiver, args, extension_receiver_parameter) {
                    (Some(this), [value, from], None) => [this, *value, *from],
                    (None, &[this, value, from], Some(0)) => [this, value, from],
                    _ => {
                        return Some(Err("a String search with malformed operands".into()));
                    }
                };
                if ret != Ty::Int {
                    return Some(Err("a String search with a non-Int result".into()));
                }
                let symbol = match (sought == Ty::Char, last) {
                    (true, false) => "kt_string_index_of_char",
                    (true, true) => "kt_string_last_index_of_char",
                    (false, false) => "kt_string_index_of_string",
                    (false, true) => {
                        return Some(Err("a backward String search for a String".into()));
                    }
                };
                let params = [Ty::obj("kotlin/String"), sought, Ty::Int];
                return Some((|| {
                    let arguments = self.arguments(&operands, &params)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    self.runtime_call(symbol, &params, ret, &arguments)
                })());
            }
            Some(krusty::backend::BackendCompilerIntrinsic::UncheckedArrayGet { array }) => {
                let (None, [source, index]) = (receiver, args) else {
                    return Some(Err("an unchecked array read with malformed operands".into()));
                };
                if self.checked_type(*source).map(Ty::non_null) != Some(array) {
                    return Some(Err(
                        "an unchecked array read of an array of another type".into()
                    ));
                }
                return Some(self.array_get(*source, *index, ret, IrIndexCheck::Proven));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::UncheckedArraySet { array }) => {
                let (None, [target, index, value]) = (receiver, args) else {
                    return Some(Err(
                        "an unchecked array store with malformed operands".into()
                    ));
                };
                if self.checked_type(*target).map(Ty::non_null) != Some(array) {
                    return Some(Err(
                        "an unchecked array store into an array of another type".into(),
                    ));
                }
                return Some(self.array_set(*target, *index, *value, IrIndexCheck::Proven));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::ArrayCopy { array }) => {
                let (None, [source, from, destination, to, count]) = (receiver, args) else {
                    return Some(Err("an array copy with malformed operands".into()));
                };
                if ret != Ty::Unit {
                    return Some(Err("an array copy with a result".into()));
                }
                let params = [array, Ty::Int, array, Ty::Int, Ty::Int];
                return Some((|| {
                    let arguments =
                        self.arguments(&[*source, *from, *destination, *to, *count], &params)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    self.runtime_call("kt_array_copy_range", &params, ret, &arguments)
                })());
            }
            Some(krusty::backend::BackendCompilerIntrinsic::FloatingIsNaN { operand }) => {
                let Some(value) = scalar_extension_operand(operand) else {
                    return Some(Err(
                        "an exact floating-point `isNaN` with malformed operands".into(),
                    ));
                };
                if ret != Ty::Boolean {
                    return Some(Err(
                        "an exact floating-point `isNaN` with a non-Boolean result".into(),
                    ));
                }
                return Some(self.float_predicate(
                    super::super::super::intrinsics::FloatPredicate::IsNaN,
                    value,
                ));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::CharIsSurrogate(half)) => {
                let Some(value) = scalar_extension_operand(Ty::Char) else {
                    return Some(Err(
                        "an exact `Char` surrogate test with malformed operands".into(),
                    ));
                };
                if ret != Ty::Boolean {
                    return Some(Err(
                        "an exact `Char` surrogate test with a non-Boolean result".into(),
                    ));
                }
                return Some(self.char_is_surrogate(half, value));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::FloatingAdjacent {
                operand,
                direction,
            }) => {
                let Some(value) = scalar_extension_operand(operand) else {
                    return Some(Err(
                        "an exact adjacent floating-point value with malformed operands".into(),
                    ));
                };
                if ret != operand {
                    return Some(Err(
                        "an exact adjacent floating-point value with a mismatched result".into(),
                    ));
                }
                let symbol = match (operand, direction) {
                    (Ty::Float, krusty::libraries::AdjacentDirection::Up) => "kt_next_up_float",
                    (Ty::Float, krusty::libraries::AdjacentDirection::Down) => "kt_next_down_float",
                    (Ty::Double, krusty::libraries::AdjacentDirection::Up) => "kt_next_up_double",
                    (Ty::Double, krusty::libraries::AdjacentDirection::Down) => {
                        "kt_next_down_double"
                    }
                    _ => {
                        return Some(Err(
                            "an exact adjacent floating-point value of another type".into(),
                        ))
                    }
                };
                return Some(self.scalar_runtime_call(symbol, operand, value, ret));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::CountLeadingZeroBits { operand }) => {
                // A top-level function of one parameter, not an extension.
                let Some(value) = (match (receiver, args, extension_receiver_parameter) {
                    (None, [value], None)
                        if self.checked_type(*value).map(Ty::non_null) == Some(operand) =>
                    {
                        Some(*value)
                    }
                    _ => None,
                }) else {
                    return Some(Err(
                        "an exact `countLeadingZeroBits` with malformed operands".into(),
                    ));
                };
                if ret != Ty::Int {
                    return Some(Err(
                        "an exact `countLeadingZeroBits` with a non-Int result".into()
                    ));
                }
                let symbol = match operand {
                    Ty::Int => "kt_count_leading_zero_bits_int",
                    Ty::Long => "kt_count_leading_zero_bits_long",
                    _ => {
                        return Some(Err("an exact `countLeadingZeroBits` of another type".into()))
                    }
                };
                return Some(self.scalar_runtime_call(symbol, operand, value, ret));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::CountOneBits { operand }) => {
                let Some(value) = scalar_extension_operand(operand) else {
                    return Some(Err("an exact `countOneBits` with malformed operands".into()));
                };
                if ret != Ty::Int {
                    return Some(Err("an exact `countOneBits` with a non-Int result".into()));
                }
                let symbol = match operand {
                    Ty::Int => "kt_count_one_bits_int",
                    Ty::Long => "kt_count_one_bits_long",
                    _ => return Some(Err("an exact `countOneBits` of another type".into())),
                };
                return Some(self.scalar_runtime_call(symbol, operand, value, ret));
            }
            Some(krusty::backend::BackendCompilerIntrinsic::FloatingIsInfinite { operand }) => {
                let Some(value) = scalar_extension_operand(operand) else {
                    return Some(Err(
                        "an exact floating-point `isInfinite` with malformed operands".into(),
                    ));
                };
                if ret != Ty::Boolean {
                    return Some(Err(
                        "an exact floating-point `isInfinite` with a non-Boolean result".into(),
                    ));
                }
                return Some(self.float_predicate(
                    super::super::super::intrinsics::FloatPredicate::IsInfinite,
                    value,
                ));
            }
            _ => {}
        }
        let operation = match intrinsic {
            Some(krusty::backend::BackendCompilerIntrinsic::ArrayGet) => {
                Some(IrIntrinsic::array_get())
            }
            Some(krusty::backend::BackendCompilerIntrinsic::ArraySet) => {
                Some(IrIntrinsic::array_set())
            }
            Some(krusty::backend::BackendCompilerIntrinsic::ArraySize) => {
                Some(IrIntrinsic::ArraySize)
            }
            Some(krusty::backend::BackendCompilerIntrinsic::StringGet) => {
                Some(IrIntrinsic::StringGet)
            }
            Some(krusty::backend::BackendCompilerIntrinsic::StringLength) => {
                Some(IrIntrinsic::StringLength)
            }
            Some(krusty::backend::BackendCompilerIntrinsic::NullableAnyToString) => {
                Some(IrIntrinsic::NullableAnyToString {
                    inline_dependency: None,
                })
            }
            _ => None,
        };
        if let Some(operation) = operation {
            return Some(self.intrinsic(operation, ret, receiver, args));
        }
        match intrinsic {
            Some(krusty::backend::BackendCompilerIntrinsic::BooleanNot) => {
                let (Some(receiver), []) = (receiver, args) else {
                    return Some(Err("a malformed `Boolean.not`".into()));
                };
                if self.checked_type(receiver).map(Ty::non_null) != Some(Ty::Boolean) {
                    return Some(Err(
                        "a `Boolean.not` receiver with a non-Boolean type".into()
                    ));
                }
                Some(self.boolean_not(receiver, ret))
            }
            Some(krusty::backend::BackendCompilerIntrinsic::UnsignedCompare { carrier }) => {
                let (None, [left, right]) = (receiver, args) else {
                    return Some(Err("a malformed unsigned comparison".into()));
                };
                Some(self.unsigned_compare_intrinsic(carrier, *left, *right, ret))
            }
            // `a.compareTo(b)` on a builtin scalar, compared at the carrier the declaration's own
            // receiver and parameter promote to, as the source operator form is.
            Some(krusty::backend::BackendCompilerIntrinsic::PrimitiveCompare) => {
                let (Some(receiver), [argument], Some(owner), [parameter]) =
                    (receiver, args, declared.receiver, declared.params)
                else {
                    return Some(Err("a malformed primitive `compareTo`".into()));
                };
                let Some(operand) =
                    krusty::libraries::builtin_member_realization::primitive_compare_operand(
                        owner, *parameter,
                    )
                else {
                    return Some(Err(declined!(
                        "a primitive `compareTo` of `{owner:?}` with `{parameter:?}`"
                    )));
                };
                Some(self.primitive_compare(operand, receiver, *argument, ret))
            }
            _ => None,
        }
    }

    /// Both arguments are eager, including the fallback when Collection.size will be used.
    fn collection_size_or_default(
        &mut self,
        iterable: u32,
        fallback: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let value = self.reference(iterable)?;
        if self.terminated {
            return Ok(None);
        }
        let Some(fallback) = self.coerce(fallback, Ty::Int)? else {
            return Err("a Unit fallback in collection sizing".into());
        };
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call(
            "kt_collection_size_or_default",
            &[any(), Ty::Int],
            Ty::Int,
            &[value, fallback],
        )
    }
}

/// The selected declaration's own operands: the classifier owning a member, the declared value
/// parameters, and the argument coordinate a serialized body keeps an extension receiver at.
#[derive(Clone, Copy)]
pub(super) struct DeclaredOperands<'a> {
    pub(super) operation: Option<super::super::dependency_intrinsics::DependencyOperation>,
    pub(super) receiver: Option<Ty>,
    pub(super) params: &'a [Ty],
    pub(super) extension_receiver_parameter: Option<u32>,
}

/// The two common-IR representations of one exact top-level extension receiver. A checked source
/// edge carries it separately from value arguments. A serialized KLIB support body retains it at
/// its authenticated parameter coordinate. No other coordinate is an extension operand.
fn exact_extension_operand(
    receiver: Option<u32>,
    args: &[u32],
    extension_receiver_parameter: Option<u32>,
) -> Option<u32> {
    match (receiver, args, extension_receiver_parameter) {
        (Some(value), [], None) => Some(value),
        (None, [value], Some(0)) => Some(*value),
        _ => None,
    }
}

/// An exact extension has one receiver and one value argument. The serialized form's
/// receiver remains at its authenticated parameter coordinate rather than becoming dispatch.
fn exact_extension_pair(
    receiver: Option<u32>,
    args: &[u32],
    extension_receiver_parameter: Option<u32>,
) -> Option<(u32, u32)> {
    match (receiver, args, extension_receiver_parameter) {
        (Some(receiver), [argument], None) => Some((receiver, *argument)),
        (None, [receiver, argument], Some(0)) => Some((*receiver, *argument)),
        _ => None,
    }
}

pub(super) fn console_intrinsic(
    intrinsic: Option<krusty::backend::BackendCompilerIntrinsic>,
) -> Option<super::super::super::intrinsics::ConsoleIntrinsic> {
    use super::super::super::intrinsics::ConsoleIntrinsic;
    use krusty::backend::BackendCompilerIntrinsic;

    match intrinsic {
        Some(BackendCompilerIntrinsic::Print) => Some(ConsoleIntrinsic::Print),
        Some(BackendCompilerIntrinsic::Println) => Some(ConsoleIntrinsic::Println),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{exact_extension_operand, exact_extension_pair};

    #[test]
    fn an_extension_pair_preserves_its_two_authenticated_operand_layouts() {
        assert_eq!(exact_extension_pair(Some(3), &[5], None), Some((3, 5)));
        assert_eq!(exact_extension_pair(None, &[7, 11], Some(0)), Some((7, 11)));
        for (receiver, args, coordinate) in [
            (None, &[7, 11][..], None),
            (None, &[7, 11][..], Some(1)),
            (None, &[7][..], Some(0)),
            (None, &[7, 11, 13][..], Some(0)),
            (Some(3), &[][..], None),
            (Some(3), &[5, 7][..], None),
            (Some(3), &[5][..], Some(0)),
        ] {
            assert_eq!(
                exact_extension_pair(receiver, args, coordinate),
                None,
                "receiver={receiver:?}, args={args:?}, coordinate={coordinate:?}"
            );
        }
    }

    #[test]
    fn a_floating_extension_accepts_only_its_two_authenticated_receiver_coordinates() {
        assert_eq!(exact_extension_operand(Some(3), &[], None), Some(3));
        assert_eq!(exact_extension_operand(None, &[5], Some(0)), Some(5));

        assert_eq!(exact_extension_operand(None, &[5], None), None);
        assert_eq!(exact_extension_operand(None, &[5], Some(1)), None);
        assert_eq!(exact_extension_operand(Some(3), &[5], None), None);
        assert_eq!(exact_extension_operand(Some(3), &[], Some(0)), None);
    }
}
