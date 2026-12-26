//! A C struct's members, read and written in place.
//!
//! An interop struct class is the address of the C struct it stands for
//! ([`krusty::backend::address_carriers`]). Its provider authenticated each member accessor with
//! the offset the member lives at ([`krusty::libraries::CStructMember`]), so this backend only
//! maps the representation: a scalar or pointer member is a load or store of its carrier at
//! `address + offset`, and a member that is itself a struct, or an array, is the address `address + offset`.

use cranelift_codegen::ir::MemFlagsData;
use krusty::fir::ExternalPropertyId;
use krusty::libraries::CStructMember;

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// The struct member the getter of `target` reads in place, when its provider authenticated one.
    pub(super) fn struct_member_getter(&self, target: ExternalPropertyId) -> Option<CStructMember> {
        let property = self.file.callables.property(target)?;
        self.file.callables.callable(property.getter)?.struct_member
    }

    /// The struct member the setter of `target` writes in place, when its provider authenticated one.
    pub(super) fn struct_member_setter(
        &self,
        target: ExternalPropertyId,
    ) -> Option<(CStructMember, Ty)> {
        let property = self.file.callables.property(target)?;
        let setter = self.file.callables.callable(property.setter?)?;
        Some((setter.struct_member?, *setter.params.first()?))
    }

    /// `receiver.member`: the member's value, or the address of a member that is a struct or an array.
    pub(super) fn struct_member_read(
        &mut self,
        member: CStructMember,
        receiver: u32,
        result: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(address) = self.member_address(member, receiver)? else {
            return Ok(None);
        };
        if member.is_array() {
            return Ok(Some(address));
        }
        if krusty::backend::address_carriers::native_pointed_carrier(
            self.file.classifiers,
            result
                .non_null()
                .nominal_classifier()
                .ok_or("a struct member of no class")?,
        )
        .is_some()
        {
            return Ok(Some(address));
        }
        let Some(clif) = self.carrier(result).clif() else {
            return Err(format!("a struct member read of `{result:?}`, which has no value").into());
        };
        Ok(Some(self.builder.ins().load(
            clif,
            MemFlagsData::new(),
            address,
            0,
        )))
    }

    /// `receiver.member = value`.
    pub(super) fn struct_member_write(
        &mut self,
        member: CStructMember,
        declared: Ty,
        receiver: u32,
        value: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(address) = self.member_address(member, receiver)? else {
            return Ok(None);
        };
        // The value is stored as the member's declared type, as a `null` or a subtype is.
        let Some(stored) = self.coerce(value, declared)? else {
            return Err("a struct member write of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        self.builder
            .ins()
            .store(MemFlagsData::new(), stored, address, 0);
        Ok(None)
    }

    /// The address of `member` in the struct `receiver` is.
    fn member_address(
        &mut self,
        member: CStructMember,
        receiver: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(ty) = self.checked_type(receiver) else {
            return Err("a struct receiver without a checked type".into());
        };
        let Some(base) = self.coerce(receiver, ty)? else {
            return Err("a struct receiver of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        if self.carrier(ty).clif() != Some(types::I64) {
            return Err(format!("a struct `{ty:?}` that is not one machine word").into());
        }
        let offset = i64::try_from(member.offset()).map_err(|_| "a struct member offset")?;
        Ok(Some(self.builder.ins().iadd_imm_s(base, offset)))
    }
}
