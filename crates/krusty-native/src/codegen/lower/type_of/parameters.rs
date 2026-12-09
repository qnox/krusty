use std::fmt::Write as _;

use krusty::types::{TyParamName, TypeVariance};

use super::*;

/* These offsets correspond to KTypeParameterObject in krusty_type_reflection.c. */
const NAME: u32 = model::HEADER_SIZE;
const NAME_LENGTH: u32 = NAME + 8;
const VARIANCE: u32 = NAME_LENGTH + 8;
const REIFIED: u32 = VARIANCE + 8;
const BOUND_COUNT: u32 = REIFIED + 8;
const CONTAINER: u32 = BOUND_COUNT + 8;
const CONTAINER_LENGTH: u32 = CONTAINER + 8;
const BOUNDS: u32 = CONTAINER_LENGTH + 8;

impl FileLowering<'_> {
    pub(super) fn type_of_parameter(
        &mut self,
        identity: TyParamName,
        nullable: bool,
    ) -> Result<DataId, Unsupported> {
        let parameter = self.reflected_parameter(identity)?;
        let name = self
            .program_wide_name(parameter)
            .expect("a parameter classifier has a program-wide symbol");
        let suffix = if nullable { ".nullable" } else { "" };
        let shared = format!("kt_typeof.{name}{suffix}");
        let object = self.declare_reflection_object(Some(&shared), "")?;
        if !self.comdat_objects.contains(&object) {
            let header = self.import_data("kt_type_ktype_impl")?;
            let mut bytes = vec![0u8; ARGUMENTS as usize];
            write_word(&mut bytes, NULLABLE, i64::from(nullable));
            self.define_reflection_object(
                object,
                Some(&shared),
                bytes,
                &[(0, header), (CLASSIFIER_OBJECT, parameter)],
            )?;
        }
        Ok(object)
    }

    fn reflected_parameter(&mut self, identity: TyParamName) -> Result<DataId, Unsupported> {
        if let Some(&parameter) = self.type_parameter_classifiers.get(&identity) {
            return Ok(parameter);
        }
        let declaration = self
            .ir
            .type_parameter_declaration(identity)
            .ok_or_else(|| {
                declined!("reflecting a type parameter without its declaration: {identity:?}")
            })?;
        let name = self.string_data(declaration.name.as_bytes())?;
        let mut bounds: Vec<_> = declaration.bounds.iter().map(|(bound, _)| *bound).collect();
        if bounds.is_empty() {
            bounds.push(Ty::nullable(Ty::obj("kotlin/Any")));
        }
        let mut shared = String::from("kt_type_parameter.");
        for byte in identity.as_str().bytes() {
            write!(shared, "{byte:02x}").expect("writing to a string cannot fail");
        }
        let object = self.declare_reflection_object(Some(&shared), "")?;
        // Reserve the classifier before visiting bounds so a bound that mentions this same
        // parameter can point back to it without rebuilding its declaration.
        self.type_parameter_classifiers.insert(identity, object);
        // The parameter's own KType stays readable. Kotlin/Native replaces only the occurrence
        // inside a recursive bound with its unsupported-recursion type.
        let recursive_bound_of = (self.ir.reference.has(
            krusty::kotlin_version::Quirk::NativeReflectionRejectsRecursiveTypeParameterBounds,
        ) && self.ir.type_parameter_bounds_reach(identity, identity))
        .then_some(identity);
        let bounds = bounds
            .into_iter()
            .map(|bound| self.type_of_bound_object(bound, recursive_bound_of))
            .collect::<Result<Vec<_>, _>>()?;
        // An owner whose text this compiler cannot yet compute (a companion block member, a member
        // of an inner class of a generic class) leaves the parameter equal to itself alone.
        let container = self.ir.type_parameter_container(identity).ok().flatten();
        let container = container
            .as_deref()
            .map(|text| {
                self.string_data(text.as_bytes())
                    .map(|data| (text.len(), data))
            })
            .transpose()?;
        let mut bytes = vec![0u8; BOUNDS as usize + bounds.len() * 8];
        write_word(&mut bytes, NAME_LENGTH, declaration.name.len() as i64);
        let variance = match declaration.variance {
            TypeVariance::Invariant => VARIANCE_INVARIANT,
            TypeVariance::In => VARIANCE_IN,
            TypeVariance::Out => VARIANCE_OUT,
        };
        write_word(&mut bytes, VARIANCE, variance);
        write_word(&mut bytes, REIFIED, i64::from(declaration.reified));
        write_word(&mut bytes, BOUND_COUNT, bounds.len() as i64);
        let mut addresses = vec![
            (0, self.import_data("kt_type_ktype_parameter_impl")?),
            (NAME, name),
        ];
        if let Some((length, data)) = container {
            write_word(&mut bytes, CONTAINER_LENGTH, length as i64);
            addresses.push((CONTAINER, data));
        }
        addresses.extend(
            bounds
                .into_iter()
                .enumerate()
                .map(|(index, bound)| (BOUNDS + index as u32 * 8, bound)),
        );
        self.define_reflection_object(object, Some(&shared), bytes, &addresses)?;
        Ok(object)
    }
}

fn write_word(bytes: &mut [u8], offset: u32, value: i64) {
    bytes[offset as usize..offset as usize + 8].copy_from_slice(&value.to_le_bytes());
}
