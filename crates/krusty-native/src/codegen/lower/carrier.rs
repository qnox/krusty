//! Native ABI carriers for checked Kotlin types.
//!
//! This is the single boundary that maps a semantic [`Ty`] to its physical Cranelift value and
//! calling-convention parameter. Lowering modules consume the carrier; they do not reconstruct it
//! from descriptors or declaration spellings.

use cranelift_codegen::ir::{types, AbiParam, Signature, Type};
use cranelift_codegen::isa::TargetFrontendConfig;

use krusty::types::Ty;

use super::{FileLowering, Unsupported};

/// How a Kotlin type is carried in machine code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Carrier {
    /// `Unit` in return position: no value.
    Void,
    /// A machine scalar of the given Cranelift type; the flag says whether an argument of this type
    /// is sign- (true) or zero-extended when passed to the runtime's C ABI.
    Scalar(Type, bool),
    /// A `KRef`: an `i64` pointer into the collected heap, or null.
    Ref,
}

impl Carrier {
    pub(super) fn clif(self) -> Option<Type> {
        match self {
            Self::Void => None,
            Self::Scalar(ty, _) => Some(ty),
            Self::Ref => Some(types::I64),
        }
    }

    pub(super) fn abi_param(self) -> Option<AbiParam> {
        match self {
            Self::Void => None,
            Self::Scalar(ty, signed) if ty.bits() < 32 => Some(if signed {
                AbiParam::new(ty).sext()
            } else {
                AbiParam::new(ty).uext()
            }),
            Self::Scalar(ty, _) => Some(AbiParam::new(ty)),
            Self::Ref => Some(AbiParam::new(types::I64)),
        }
    }
}

/// A Kotlin function's physical signature at the target's C ABI boundary.
pub(super) fn signature(
    target: TargetFrontendConfig,
    parameters: impl IntoIterator<Item = Carrier>,
    result: Carrier,
) -> Result<Signature, Unsupported> {
    let mut signature = Signature::new(target.default_call_conv);
    for parameter in parameters {
        signature
            .params
            .push(parameter.abi_param().ok_or("a `Unit` parameter")?);
    }
    signature.returns.extend(result.abi_param());
    Ok(signature)
}

/// A nullable primitive is a reference: `Int?` has to represent `null`, so it boxes, exactly as it
/// does on the JVM and as the C runtime already expects.
pub(super) fn machine_carrier(ty: Ty) -> Carrier {
    match ty {
        Ty::Unit => Carrier::Void,
        Ty::Boolean => Carrier::Scalar(types::I8, false),
        Ty::Byte => Carrier::Scalar(types::I8, true),
        Ty::Short => Carrier::Scalar(types::I16, true),
        Ty::Char => Carrier::Scalar(types::I16, false),
        Ty::Int => Carrier::Scalar(types::I32, true),
        Ty::Long => Carrier::Scalar(types::I64, true),
        Ty::Float => Carrier::Scalar(types::F32, true),
        Ty::Double => Carrier::Scalar(types::F64, true),
        // Kotlin's unsigned integers are value classes, and common lowering erases each to the
        // signed machine integer it wraps. The carrier preserves signedness for widening,
        // comparison, and division while keeping the same physical bits.
        Ty::UByte => Carrier::Scalar(types::I8, false),
        Ty::UShort => Carrier::Scalar(types::I16, false),
        Ty::UInt => Carrier::Scalar(types::I32, false),
        Ty::ULong => Carrier::Scalar(types::I64, false),
        _ => Carrier::Ref,
    }
}

impl FileLowering<'_> {
    /// How a semantic type is carried: a value class projected to its underlying value wherever
    /// this target's representation policy says so, then the machine rule for what that is.
    pub(super) fn carrier(&self, ty: Ty) -> Carrier {
        machine_carrier(self.values.project(ty))
    }
}

/// The runtime suffix for operations over an unboxed scalar.
pub(super) fn scalar_suffix(ty: Ty) -> Option<&'static str> {
    Some(match ty {
        Ty::Boolean => "boolean",
        Ty::Byte => "byte",
        Ty::Short => "short",
        Ty::Char => "char",
        Ty::Int => "int",
        Ty::Long => "long",
        Ty::Float => "float",
        Ty::Double => "double",
        _ => return None,
    })
}

/// The runtime suffix for a scalar's boxed representation.
pub(super) fn box_suffix(ty: Ty) -> Option<&'static str> {
    Some(match ty {
        Ty::Boolean => "boolean",
        Ty::Byte => "byte",
        Ty::Short => "short",
        Ty::Char => "char",
        Ty::Int => "int",
        Ty::Long => "long",
        Ty::Float => "float",
        Ty::Double => "double",
        Ty::UByte => "ubyte",
        Ty::UShort => "ushort",
        Ty::UInt => "uint",
        Ty::ULong => "ulong",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cranelift_codegen::{isa, settings};
    use isa::CallConv;

    #[test]
    fn signatures_follow_the_target_calling_convention() {
        for (triple, expected) in [
            ("x86_64-unknown-linux-gnu", CallConv::SystemV),
            ("aarch64-apple-darwin", CallConv::AppleAarch64),
            ("x86_64-pc-windows-gnu", CallConv::WindowsFastcall),
        ] {
            let isa = isa::lookup(triple.parse().expect("valid triple"))
                .expect("supported Cranelift architecture")
                .finish(settings::Flags::new(settings::builder()))
                .expect("valid ISA settings");
            let signature = signature(
                isa.frontend_config(),
                [
                    machine_carrier(Ty::Byte),
                    machine_carrier(Ty::Boolean),
                    Carrier::Ref,
                ],
                machine_carrier(Ty::Int),
            )
            .expect("valid Kotlin signature");
            assert_eq!(signature.call_conv, expected, "{triple}");
            assert_eq!(
                signature.params,
                [
                    AbiParam::new(types::I8).sext(),
                    AbiParam::new(types::I8).uext(),
                    AbiParam::new(types::I64),
                ]
            );
            assert_eq!(signature.returns, [AbiParam::new(types::I32)]);
        }
    }

    #[test]
    fn native_call_signatures_emit_into_mach_o_and_coff_objects() {
        use cranelift_codegen::ir::InstBuilder;
        use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
        use cranelift_module::{Linkage, Module};
        use cranelift_object::{ObjectBuilder, ObjectModule};
        use object::{
            Architecture, BinaryFormat, Object, ObjectSection, ObjectSymbol, SectionKind,
        };

        for (triple, format, architecture, abi) in [
            (
                "aarch64-apple-darwin",
                BinaryFormat::MachO,
                Architecture::Aarch64,
                CallConv::AppleAarch64,
            ),
            (
                "x86_64-pc-windows-gnu",
                BinaryFormat::Coff,
                Architecture::X86_64,
                CallConv::WindowsFastcall,
            ),
        ] {
            let isa = isa::lookup(triple.parse().expect("valid triple"))
                .expect("supported Cranelift architecture")
                .finish(settings::Flags::new(settings::builder()))
                .expect("valid ISA settings");
            let frontend = isa.frontend_config();
            let sig = signature(
                frontend,
                [machine_carrier(Ty::Byte)],
                machine_carrier(Ty::Int),
            )
            .expect("valid Kotlin signature");
            assert_eq!(sig.call_conv, abi);
            let backend =
                ObjectBuilder::new(isa, "carrier.o", cranelift_module::default_libcall_names())
                    .expect("create target object builder");
            let mut module = ObjectModule::new(backend);
            let declaration = module
                .declare_function("carrier_probe", Linkage::Export, &sig)
                .expect("declare the ABI probe");
            let mut context = module.make_context();
            context.func.signature = sig;
            let mut builder_context = FunctionBuilderContext::new();
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let entry = builder.create_block();
            builder.append_block_params_for_function_params(entry);
            builder.switch_to_block(entry);
            builder.seal_block(entry);
            let byte = builder.block_params(entry)[0];
            let extended = builder.ins().sextend(types::I32, byte);
            builder.ins().return_(&[extended]);
            builder.finalize(frontend);
            module
                .define_function(declaration, &mut context)
                .expect("compile the ABI probe");
            let bytes = module.finish().emit().expect("write target object");
            let file = object::File::parse(bytes.as_slice()).expect("read target object");
            assert_eq!(file.format(), format, "{triple}");
            assert_eq!(file.architecture(), architecture, "{triple}");
            let external_name = if format == BinaryFormat::MachO {
                "_carrier_probe"
            } else {
                "carrier_probe"
            };
            let native_symbol = file
                .symbol_by_name(external_name)
                .unwrap_or_else(|| panic!("{triple}: missing {external_name} definition"));
            assert!(native_symbol.is_definition(), "{triple}");
            assert!(native_symbol.is_global(), "{triple}");
            let text_index = native_symbol
                .section_index()
                .unwrap_or_else(|| panic!("{triple}: {external_name} has no section"));
            let text = file
                .section_by_index(text_index)
                .expect("read symbol section");
            assert_eq!(text.kind(), SectionKind::Text, "{triple}");
            assert!(
                !text.data().expect("read machine code").is_empty(),
                "{triple}"
            );
        }
    }
}
