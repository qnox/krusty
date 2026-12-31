//! How the System V x86-64 and AAPCS64 C ABIs pass a struct by value: in registers, one per eightbyte
//! of its layout, or in memory.
//!
//! The classes follow the psABI ("Classification"): an aggregate larger than two eightbytes goes in
//! memory; otherwise each eightbyte is INTEGER when any scalar overlapping it is an integer or a
//! pointer, and SSE when all of them are floating point. A scalar that straddles its natural
//! alignment (a packed struct) or a type this classification does not model sends the whole struct to
//! memory, which the callers decline rather than guess.

/// One scalar leaf of a struct's layout: where it starts and what class of register carries it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StructScalar {
    pub(crate) offset: u32,
    pub(crate) size: u32,
    pub(crate) float: bool,
}

/// The register class of one eightbyte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EightbyteClass {
    Integer,
    Sse,
}

/// How a struct crosses a C call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum StructPassing {
    /// One class per eightbyte, in order; the last holds `size % 8` bytes when `size` is not a
    /// multiple of eight.
    Registers(Vec<EightbyteClass>),
    /// A copy on the caller's stack for an argument, and a hidden result pointer for a result.
    Memory,
}

/// Classify a struct of `size` bytes whose scalar leaves are `scalars`.
pub(crate) fn classify_struct(size: u32, scalars: &[StructScalar]) -> StructPassing {
    if size == 0 || size > 16 {
        return StructPassing::Memory;
    }
    let eightbytes = size.div_ceil(8) as usize;
    let mut classes: Vec<Option<EightbyteClass>> = vec![None; eightbytes];
    for scalar in scalars {
        if scalar.size == 0
            || !scalar.size.is_power_of_two()
            || scalar.offset % scalar.size != 0
            || scalar.offset + scalar.size > size
            || (scalar.float && !matches!(scalar.size, 4 | 8))
        {
            return StructPassing::Memory;
        }
        let eightbyte = (scalar.offset / 8) as usize;
        let class = if scalar.float {
            EightbyteClass::Sse
        } else {
            EightbyteClass::Integer
        };
        classes[eightbyte] = match (classes[eightbyte], class) {
            (None, class) => Some(class),
            (Some(EightbyteClass::Sse), EightbyteClass::Sse) => Some(EightbyteClass::Sse),
            _ => Some(EightbyteClass::Integer),
        };
    }
    // An eightbyte no scalar names is padding: the psABI classifies it NO_CLASS, which passes in
    // the same register class as its neighbour and, alone, as INTEGER.
    let mut resolved = Vec::with_capacity(eightbytes);
    for class in &classes {
        resolved.push(class.unwrap_or(EightbyteClass::Integer));
    }
    StructPassing::Registers(resolved)
}

#[cfg(test)]
mod tests {
    use super::{classify_struct, EightbyteClass::*, StructPassing, StructScalar};

    fn int(offset: u32, size: u32) -> StructScalar {
        StructScalar {
            offset,
            size,
            float: false,
        }
    }

    fn float(offset: u32, size: u32) -> StructScalar {
        StructScalar {
            offset,
            size,
            float: true,
        }
    }

    #[test]
    fn two_ints_share_one_integer_eightbyte() {
        assert_eq!(
            classify_struct(8, &[int(0, 4), int(4, 4)]),
            StructPassing::Registers(vec![Integer])
        );
    }

    #[test]
    fn a_double_pair_takes_two_sse_eightbytes() {
        assert_eq!(
            classify_struct(16, &[float(0, 8), float(8, 8)]),
            StructPassing::Registers(vec![Sse, Sse])
        );
    }

    #[test]
    fn two_floats_share_one_sse_eightbyte() {
        assert_eq!(
            classify_struct(8, &[float(0, 4), float(4, 4)]),
            StructPassing::Registers(vec![Sse])
        );
    }

    #[test]
    fn an_integer_beside_a_float_makes_the_eightbyte_integer() {
        assert_eq!(
            classify_struct(8, &[int(0, 4), float(4, 4)]),
            StructPassing::Registers(vec![Integer])
        );
    }

    #[test]
    fn a_long_then_a_double_mix_classes() {
        assert_eq!(
            classify_struct(16, &[int(0, 8), float(8, 8)]),
            StructPassing::Registers(vec![Integer, Sse])
        );
    }

    #[test]
    fn a_struct_of_three_eightbytes_goes_to_memory() {
        assert_eq!(
            classify_struct(24, &[int(0, 8), int(8, 8), int(16, 8)]),
            StructPassing::Memory
        );
    }

    #[test]
    fn a_misaligned_scalar_sends_a_packed_struct_to_memory() {
        assert_eq!(
            classify_struct(8, &[int(0, 4), int(5, 2)]),
            StructPassing::Memory
        );
    }

    #[test]
    fn a_scalar_past_the_end_or_an_empty_struct_goes_to_memory() {
        assert_eq!(classify_struct(8, &[int(4, 8)]), StructPassing::Memory);
        assert_eq!(classify_struct(0, &[]), StructPassing::Memory);
    }

    #[test]
    fn a_trailing_odd_size_still_takes_a_whole_register() {
        assert_eq!(
            classify_struct(12, &[int(0, 8), int(8, 4)]),
            StructPassing::Registers(vec![Integer, Integer])
        );
    }
}
