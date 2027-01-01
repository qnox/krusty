//! Kotlin's unsigned integers: `UByte`, `UShort`, `UInt`, `ULong`.
//!
//! Each is a value class over a signed primitive, and common lowering erases it to the machine
//! integer it wraps before this backend sees it. That erasure is right about the REPRESENTATION and
//! silent about everything else: `4294967295u` and `-1` are the same 32 bits, so every question
//! whose answer depends on reading them one way rather than the other has to be asked here, on
//! purpose. The carrier keeps the signedness so widening zero-extends; this module answers the
//! members where more than widening is at stake.
//!
//! Three kinds of member, and the difference between them is the whole of the work:
//!
//! * The ones the machine already answers — `plus`, `minus`, `times`, the bitwise operators, `inv`
//!   — where two's complement makes the signed and unsigned results the same bits.
//! * The ones where the machine has both instructions and the choice is the point: `compareTo` and
//!   the orderings pick the unsigned condition, and `div`/`rem` the unsigned helper.
//! * The ones that leave the machine: `toString` reads the bits as the value they stand for, and a
//!   conversion widens by zero-extension rather than by sign.
//!
//! A member NOT listed here declines by name rather than falling back to the signed answer, which
//! is the same reason the whole family was declined before any of it was implemented.

use super::*;

#[cfg(test)]
mod tests;

/// The class's declared primitive array must store exactly its unsigned element's scalar bits.
fn declared_unsigned_array_carrier(
    owner: krusty::types::TypeName,
    declared: Option<Ty>,
) -> Option<Ty> {
    let element = Ty::obj_name(owner)
        .array_elem()
        .filter(|ty| ty.is_unsigned())?;
    let expected = Ty::array(element.scalar_value_repr()?);
    declared.filter(|carrier| *carrier == expected)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnsignedArrayArgument {
    Size(u32),
    Storage(u32),
}

/// The selected constructor's one operand, kept distinct until its representation is realized.
fn unsigned_array_argument(
    owner: krusty::types::TypeName,
    carrier: Ty,
    args: &[u32],
    selected: Option<&[Ty]>,
) -> Result<UnsignedArrayArgument, Unsupported> {
    match (args, selected) {
        ([size], Some([Ty::Int])) => Ok(UnsignedArrayArgument::Size(*size)),
        ([storage], Some([parameter])) if *parameter == carrier => {
            Ok(UnsignedArrayArgument::Storage(*storage))
        }
        _ => Err(declined!(
            "construction of `{}` from {} arguments",
            owner.render(),
            args.len()
        )),
    }
}

/// The runtime range an unsigned receiver ranges over, as (runtime suffix, the width its bounds are
/// carried at). Kotlin declares exactly two — `UIntRange` and `ULongRange` — and `UByte.rangeTo`
/// and `UShort.rangeTo` both answer the former, so the narrow two carry their bounds as `UInt`.
fn unsigned_range(element: Ty) -> Option<(&'static str, Ty)> {
    match element {
        Ty::UByte | Ty::UShort | Ty::UInt => Some(("uint", Ty::UInt)),
        Ty::ULong => Some(("ulong", Ty::ULong)),
        _ => None,
    }
}

impl BodyLowering<'_, '_, '_> {
    /// A provider-authenticated stdlib helper, at its declared unsigned operand width.
    pub(super) fn unsigned_division(
        &mut self,
        operand: Ty,
        remainder: bool,
        left: u32,
        right: u32,
    ) -> Result<Option<Value>, Unsupported> {
        if !matches!(operand, Ty::UInt | Ty::ULong) {
            return Err("an unsigned division with a non-unsigned operand type".into());
        }
        let left = self.coerce(left, operand)?;
        let right = self.coerce(right, operand)?;
        if self.terminated {
            return Ok(None);
        }
        let (Some(left), Some(right)) = (left, right) else {
            return Err("an unsigned division of Unit".into());
        };
        let operation = if remainder { "rem" } else { "div" };
        let symbol = format!("kt_{operation}_{}", unsigned_suffix(operand)?);
        self.runtime_call(&symbol, &[operand, operand], operand, &[left, right])
    }

    /// Whether `target` is an array's `size`, by its getter's provider realization, or the `size`
    /// an unsigned array declares. That one is an ordinary member of the value class, but this
    /// target retains that signed carrier in its unsigned view, whose length is the same.
    pub(super) fn is_array_size(&self, target: krusty::fir::ExternalPropertyId) -> bool {
        let Some(property) = self.file.callables.property(target) else {
            return false;
        };
        self.is_unsigned_array_carrier_size(property)
            || self
                .file
                .callables
                .callable(property.getter)
                .is_some_and(|getter| {
                    getter
                        .compiler_intrinsic
                        .or(getter.member_realization.compiler_intrinsic())
                        == Some(krusty::backend::BackendCompilerIntrinsic::ArraySize)
                })
    }

    /// Whether `property` is the `size` an unsigned array declares over its carrier.
    ///
    /// The owner is the getter's declaring classifier, so an inherited or extension `size` is never
    /// this one. The name is the property's own, as the other dependency-member tables read it,
    /// so any other member of the class keeps its ordinary path.
    fn is_unsigned_array_carrier_size(
        &self,
        property: &krusty::backend::BackendPropertyFact,
    ) -> bool {
        &*property.name == "size"
            && property.result == Ty::Int
            && self
                .unsigned_array_carrier_element(property.owner)
                .is_some()
    }

    /// The carrier array operation an unsigned array's own `get`/`set` operator is on this target.
    ///
    /// `xs[i]` and `xs[i] = v` select the value class's members, as kotlinc does. This target
    /// retains the signed array behind the nominal view, so `get(Int): E` is its element load and
    /// `set(Int, E): Unit` its store, with the declaring classifier decided as for `size`.
    pub(super) fn unsigned_array_carrier_access(
        &self,
        callable: &krusty::backend::BackendCallableFact,
    ) -> Option<krusty::backend::BackendCompilerIntrinsic> {
        let Some(krusty::types::SemanticCallableOwner::Classifier(owner)) =
            callable.declaration_owner
        else {
            return None;
        };
        let element = self.unsigned_array_carrier_element(owner)?;
        match (callable.name.as_str(), callable.params.as_slice()) {
            ("get", [Ty::Int]) if callable.ret == element => {
                Some(krusty::backend::BackendCompilerIntrinsic::ArrayGet)
            }
            ("set", [Ty::Int, value]) if *value == element && callable.ret == Ty::Unit => {
                Some(krusty::backend::BackendCompilerIntrinsic::ArraySet)
            }
            _ => None,
        }
    }

    /// A construction of an unsigned array, retaining its original signed array in a nominal view.
    ///
    /// The class declares two constructors with one parameter each, and the selected one decides:
    /// `constructor(size: Int)` allocates fresh storage. The primary signed-carrier constructor
    /// retains the supplied signed array, so an underlying-property read returns that same object.
    pub(super) fn unsigned_array_carrier_construction(
        &mut self,
        internal: krusty::types::TypeName,
        args: &[u32],
        selected: Option<&[Ty]>,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let carrier = self.unsigned_array_carrier(internal)?;
        Some(
            unsigned_array_argument(internal, carrier, args, selected).and_then(|argument| {
                match argument {
                    UnsignedArrayArgument::Size(size) => {
                        self.new_array(Ty::obj_name(internal), size)
                    }
                    UnsignedArrayArgument::Storage(storage) => {
                        let storage = self.reference(storage)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        self.null_check(storage)?;
                        let (symbol, _) = super::arrays::array_type(Ty::obj_name(internal))?;
                        let descriptor = self.file.import_data(symbol)?;
                        let descriptor = self.data_address(descriptor);
                        self.runtime_call(
                            "kt_unsigned_array_wrap",
                            &[any(), carrier],
                            Ty::obj_name(internal),
                            &[descriptor, storage],
                        )
                    }
                }
            }),
        )
    }

    /// The unsigned element of `owner` when it retains an authenticated signed array carrier.
    fn unsigned_array_carrier_element(&self, owner: krusty::types::TypeName) -> Option<Ty> {
        self.unsigned_array_carrier(owner)?;
        Ty::obj_name(owner).array_elem()
    }

    /// The signed carrier array of `owner` when it is an unsigned array.
    ///
    /// That classifier's frozen value-class declaration must store a signed primitive array: the
    /// declaration, not the classifier's spelling, is what makes the carrier's operation the
    /// answer to the class's own member.
    pub(super) fn unsigned_array_carrier(&self, owner: krusty::types::TypeName) -> Option<Ty> {
        let declared = self.file.classifiers.classifier(owner).and_then(|fact| {
            fact.value_declaration
                .as_ref()
                .map(|declaration| declaration.underlying)
        });
        declared_unsigned_array_carrier(owner, declared)
    }

    /// Whether `target` reads the value an unsigned type wraps — the property its value-class
    /// declaration names as underlying, owned by the unsigned type itself. An expanded stdlib
    /// body reaches it as `this.data`.
    pub(super) fn is_unsigned_storage_read(&self, target: krusty::fir::ExternalPropertyId) -> bool {
        let Some(property) = self.file.callables.property(target) else {
            return false;
        };
        (Ty::obj_name(property.owner).is_unsigned()
            || self.unsigned_array_carrier(property.owner).is_some())
            && self
                .file
                .classifiers
                .classifier(property.owner)
                .and_then(|fact| fact.value_declaration.clone())
                .is_some_and(|declaration| {
                    declaration.property == property.name
                        && declaration.underlying == property.result
                })
    }

    /// The scalar bits, or the original signed array object, the unsigned value class retains.
    pub(super) fn unsigned_storage_read(
        &mut self,
        receiver: u32,
        result: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        if result.non_null().is_array() {
            let value = self.reference(receiver)?;
            if self.terminated {
                return Ok(None);
            }
            self.null_check(value)?;
            return self.runtime_call("kt_array_storage", &[any()], result, &[value]);
        }
        self.coerce(receiver, result)
    }

    /// A member whose checked receiver is one of the unsigned types, or `None` otherwise.
    pub(super) fn unsigned_member(
        &mut self,
        element: Ty,
        name: &str,
        params: &[Ty],
        ret: Ty,
        receiver: u32,
        args: &[u32],
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let element = element.non_null().canonical_semantic();
        if !element.is_unsigned() {
            return None;
        }
        Some(self.unsigned_call(element, name, params, ret, receiver, args))
    }

    fn unsigned_call(
        &mut self,
        element: Ty,
        name: &str,
        params: &[Ty],
        ret: Ty,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        // `equals` is declared on `Any?`, so its argument can be any value and is never read at the
        // receiver's width. Only an argument checked as this same type is a comparison of numbers.
        if let ("equals", [argument]) = (name, args) {
            if self.checked_type(*argument) != Some(element) {
                return self.unsigned_equals_any(element, receiver, *argument);
            }
        }
        // `a..b` and `a..<b` answer a RANGE OBJECT, so neither operand is carried at the width the
        // arithmetic below would use: Kotlin declares `UByte.rangeTo(UByte)` as answering a
        // `UIntRange`, so the narrow two widen to `UInt` and only `ULong` ranges over itself. The
        // widening is zero-extension, which is what lets the runtime read the bounds unsigned.
        if let Some((kind, carried)) = unsigned_range(element) {
            let suffix = match name {
                "rangeTo" => "",
                "rangeUntil" => "_until",
                _ => "",
            };
            if matches!(name, "rangeTo" | "rangeUntil") {
                let Some(first) = self.coerce(receiver, carried)? else {
                    return Err(declined!("a `Unit` receiver of `{name}`"));
                };
                let Some(&end) = args.first() else {
                    return Err(declined!("`{name}` without a bound"));
                };
                let Some(last) = self.coerce(end, carried)? else {
                    return Err(declined!("a `Unit` bound of `{name}`"));
                };
                if self.terminated {
                    return Ok(None);
                }
                return self.runtime_call(
                    &format!("kt_{kind}_range{suffix}"),
                    &[carried, carried],
                    ret,
                    &[first, last],
                );
            }
        }
        // A unary member reads its receiver at the width the RESULT is computed at: Kotlin's
        // `UByte.plus(UByte)` answers a `UInt`, so both operands widen before the operation and the
        // widening is where the zero-extension happens.
        let width = match name {
            // A conversion and `toString` read the receiver at its own width and answer at another.
            "toString" | "hashCode" | "toByte" | "toShort" | "toInt" | "toLong" | "toUByte"
            | "toUShort" | "toUInt" | "toULong" | "toFloat" | "toDouble" => element,
            // A shift's count is an `Int` and only the shifted value is unsigned.
            "shl" | "shr" => element,
            // A comparison answers an `Int` whatever it compares, so the result says nothing about
            // the width. Kotlin declares the mixed forms too (`UInt.compareTo(ULong)`), and those
            // compare at the wider of the two.
            "compareTo" => wider(element, params.first().copied()),
            "equals" => element,
            _ => ret.non_null(),
        };
        let Some(left) = self.coerce(receiver, width)? else {
            return Err(declined!("a `Unit` receiver of `{name}`"));
        };
        if self.terminated {
            return Ok(None);
        }
        // Every other operand at the same width, except a shift count, which the callee declares.
        let mut operands = Vec::with_capacity(args.len());
        for (argument, declared) in args.iter().zip(params) {
            let ty = if matches!(name, "shl" | "shr") {
                *declared
            } else {
                width
            };
            let Some(value) = self.coerce(*argument, ty)? else {
                return Err(declined!("a `Unit` operand of `{name}`"));
            };
            operands.push(value);
        }
        if self.terminated {
            return Ok(None);
        }
        if self.carrier(width).clif().is_none() {
            return Err(declined!("an unsigned `{name}` on a non-scalar"));
        }
        let answer = match (name, operands.as_slice()) {
            // Two's complement: the bits the machine produces are the same either way.
            ("plus", [rhs]) => self.builder.ins().iadd(left, *rhs),
            ("minus", [rhs]) => self.builder.ins().isub(left, *rhs),
            ("times", [rhs]) => self.builder.ins().imul(left, *rhs),
            ("and", [rhs]) => self.builder.ins().band(left, *rhs),
            ("or", [rhs]) => self.builder.ins().bor(left, *rhs),
            ("xor", [rhs]) => self.builder.ins().bxor(left, *rhs),
            ("inv", []) => self.builder.ins().bnot(left),
            ("inc", []) => self.builder.ins().iadd_imm_s(left, 1),
            ("dec", []) => self.builder.ins().iadd_imm_s(left, -1),
            // Kotlin masks a shift count to the operand's width, and an unsigned right shift is a
            // logical one — which is what `ushr` is for a signed operand of the same width.
            ("shl", [bits]) => self.shift("shl", width, left, *bits)?,
            ("shr", [bits]) => self.shift("ushr", width, left, *bits)?,
            // Where the machine offers both and the choice is the point.
            ("div" | "rem", [rhs]) => {
                let symbol = format!("kt_{name}_{}", unsigned_suffix(width)?);
                self.runtime_call(&symbol, &[width, width], width, &[left, *rhs])?
                    .ok_or_else(|| format!("`{name}` answered nothing"))?
            }
            ("compareTo", [rhs]) => self.unsigned_three_way_compare(left, *rhs),
            ("equals", [rhs]) => self.builder.ins().icmp(IntCC::Equal, left, *rhs),
            // Off the machine.
            ("toString", []) => {
                let symbol = format!("kt_{}_to_string", unsigned_suffix(width)?);
                return self.runtime_call(&symbol, &[width], Ty::String, &[left]);
            }
            // A conversion is the widening the carrier already describes: unsigned widens by
            // zero-extension, and narrowing keeps the low bits whatever the signedness.
            (
                "toByte" | "toShort" | "toInt" | "toLong" | "toUByte" | "toUShort" | "toUInt"
                | "toULong",
                [],
            ) => {
                return self.convert(left, Some(width), ret);
            }
            // Kotlin defines an unsigned `hashCode` as its wrapped signed value's: `UByte` and
            // `UShort` sign-extend, and `ULong` folds its halves as `Long.hashCode` does.
            ("hashCode", []) => {
                let Some(signed) = width.scalar_value_repr() else {
                    return Err(declined!("an unsigned `hashCode` with no signed value"));
                };
                let hashed = if signed == Ty::Long {
                    let high = self.builder.ins().ushr_imm_u(left, 32);
                    self.builder.ins().bxor(left, high)
                } else {
                    left
                };
                return self.convert(hashed, Some(signed), Ty::Int);
            }
            _ => {
                return Err(declined!(
                    "the unsigned member `{}.{name}`",
                    unsigned_suffix(element)?
                ))
            }
        };
        // A comparison answers an `Int` and `equals` a `Boolean`; everything else already has the
        // width it was computed at.
        self.convert(answer, Some(machine_ty(name, width)), ret)
    }

    /// `a < b` on two unsigned values, which reaches the generator as the frontend's own compare
    /// intrinsic carrying the ERASED operand type — the one thing that cannot say whether the bits
    /// are to be read as a value or as a sign. The receiver's checked type says it instead.
    pub(super) fn unsigned_compare(
        &mut self,
        element: Ty,
        receiver: u32,
        argument: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(other) = self.checked_type(argument) else {
            return Err(declined!(
                "an unsigned comparison whose argument has no checked type"
            ));
        };
        self.unsigned_call(element, "compareTo", &[other], ret, receiver, &[argument])
    }

    /// The exact stdlib comparison selected for a compiler-generated unsigned loop header. Its
    /// declaration takes the erased signed carrier, while its operation reads those bits unsigned.
    pub(super) fn unsigned_compare_intrinsic(
        &mut self,
        carrier: Ty,
        left: u32,
        right: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let carrier = carrier.non_null();
        if !matches!(carrier, Ty::Int | Ty::Long) {
            return Err(declined!(
                "an unsigned comparison with a non-integral carrier `{carrier:?}`"
            ));
        }
        let left = self.coerce(left, carrier)?;
        let right = self.coerce(right, carrier)?;
        if self.terminated {
            return Ok(None);
        }
        let (Some(left), Some(right)) = (left, right) else {
            return Err("an unsigned comparison on `Unit`".into());
        };
        let answer = self.unsigned_three_way_compare(left, right);
        self.convert(answer, Some(Ty::Int), ret)
    }

    /// `-1`, `0` or `1` from the two unsigned ordering questions. A comparison answers `1` for
    /// true here, not all-ones, so the sign comes from subtracting one from the other rather than
    /// from widening either.
    fn unsigned_three_way_compare(&mut self, left: Value, right: Value) -> Value {
        let less = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedLessThan, left, right);
        let greater = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThan, left, right);
        let less = self.builder.ins().uextend(types::I32, less);
        let greater = self.builder.ins().uextend(types::I32, greater);
        self.builder.ins().isub(greater, less)
    }

    /// `"$u"` — the frontend's own name for rendering an unsigned value, so a template never
    /// reaches for the `Any.toString()` of the signed number sharing its bits.
    pub(super) fn unsigned_intrinsic_to_string(
        &mut self,
        source: Ty,
        receiver: u32,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        // `None` for anything that is not one of the four, so the caller names the construct.
        unsigned_suffix(source).ok()?;
        Some(self.unsigned_call(source, "toString", &[], Ty::String, receiver, &[]))
    }

    /// Kotlin masks a shift count to the operand's width; the runtime's helpers do that.
    fn shift(
        &mut self,
        helper: &str,
        width: Ty,
        value: Value,
        bits: Value,
    ) -> Result<Value, Unsupported> {
        // The runtime declares its shifts on `Int` and `Long` only, which is where Kotlin declares
        // the unsigned ones too: there is no `UByte.shl`.
        let signed = match width {
            Ty::UInt => Ty::Int,
            Ty::ULong => Ty::Long,
            other => return Err(declined!("a shift of `{other:?}`")),
        };
        let bits = self
            .convert(bits, Some(Ty::Int), Ty::Int)?
            .expect("an `Int`");
        self.runtime_call(
            &format!(
                "kt_{helper}_{}",
                if signed == Ty::Int { "int" } else { "long" }
            ),
            &[signed, Ty::Int],
            signed,
            &[value, bits],
        )?
        .ok_or_else(|| "a shift answered nothing".into())
    }

    /// `equals` of an unsigned value and any value: the receiver is boxed, and the boxes answer, so
    /// a value of another type (another unsigned width included) is unequal.
    fn unsigned_equals_any(
        &mut self,
        element: Ty,
        receiver: u32,
        argument: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(receiver) = self.coerce(receiver, element)? else {
            return Err(declined!("a `Unit` receiver of `equals`"));
        };
        let Some(boxed) = self.convert(receiver, Some(element), any())? else {
            return Err(declined!("an unsigned value with no box"));
        };
        let argument = self.reference(argument)?;
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call(
            "kt_equals",
            &[any(), any()],
            Ty::Boolean,
            &[boxed, argument],
        )
    }
}

/// The wider of an unsigned member's two operands, when the second is unsigned too.
fn wider(element: Ty, other: Option<Ty>) -> Ty {
    let bits = |ty: Ty| machine_carrier(ty).clif().map_or(0, |clif| clif.bits());
    match other {
        Some(other) if other.non_null().is_unsigned() && bits(other.non_null()) > bits(element) => {
            other.non_null()
        }
        _ => element,
    }
}

/// The type a member's machine result already has, before it is converted to the declared one.
fn machine_ty(name: &str, width: Ty) -> Ty {
    match name {
        "compareTo" => Ty::Int,
        "equals" => Ty::Boolean,
        _ => width,
    }
}

/// The runtime's suffix for one of the unsigned types.
fn unsigned_suffix(ty: Ty) -> Result<&'static str, Unsupported> {
    Ok(match ty {
        Ty::UByte => "ubyte",
        Ty::UShort => "ushort",
        Ty::UInt => "uint",
        Ty::ULong => "ulong",
        other => return Err(declined!("an unsigned operation at `{other:?}`")),
    })
}
