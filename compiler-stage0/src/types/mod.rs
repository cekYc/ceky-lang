//! Primitive and compiler-internal types for the v0.1 language.

use std::fmt;

/// A fully determined value type.
///
/// `Unit` and `Never` are compiler-internal control-flow types. Every other
/// variant is a user-visible v0.1 primitive.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Type {
    Unit,
    Never,
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Isize,
    Usize,
    F32,
    F64,
}

impl Type {
    pub const USER_PRIMITIVES: [Self; 13] = [
        Self::I8,
        Self::I16,
        Self::I32,
        Self::I64,
        Self::U8,
        Self::U16,
        Self::U32,
        Self::U64,
        Self::Isize,
        Self::Usize,
        Self::F32,
        Self::F64,
        Self::Bool,
    ];

    /// Resolve a user-spellable primitive type name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "i8" => Self::I8,
            "i16" => Self::I16,
            "i32" => Self::I32,
            "i64" => Self::I64,
            "u8" => Self::U8,
            "u16" => Self::U16,
            "u32" => Self::U32,
            "u64" => Self::U64,
            "isize" => Self::Isize,
            "usize" => Self::Usize,
            "f32" => Self::F32,
            "f64" => Self::F64,
            "bool" => Self::Bool,
            _ => return None,
        })
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unit => "unit",
            Self::Never => "never",
            Self::Bool => "bool",
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::Isize => "isize",
            Self::Usize => "usize",
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }

    #[must_use]
    pub const fn is_user_primitive(self) -> bool {
        !matches!(self, Self::Unit | Self::Never)
    }

    #[must_use]
    pub const fn is_integer(self) -> bool {
        matches!(
            self,
            Self::I8
                | Self::I16
                | Self::I32
                | Self::I64
                | Self::U8
                | Self::U16
                | Self::U32
                | Self::U64
                | Self::Isize
                | Self::Usize
        )
    }

    #[must_use]
    pub const fn is_signed_integer(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::Isize
        )
    }

    #[must_use]
    pub const fn is_unsigned_integer(self) -> bool {
        matches!(
            self,
            Self::U8 | Self::U16 | Self::U32 | Self::U64 | Self::Usize
        )
    }

    #[must_use]
    pub const fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    #[must_use]
    pub const fn is_numeric(self) -> bool {
        self.is_integer() || self.is_float()
    }

    #[must_use]
    pub const fn integer_bits(self) -> Option<u32> {
        match self {
            Self::I8 | Self::U8 => Some(8),
            Self::I16 | Self::U16 => Some(16),
            Self::I32 | Self::U32 => Some(32),
            Self::I64 | Self::U64 => Some(64),
            Self::Isize | Self::Usize => Some(usize::BITS),
            _ => None,
        }
    }

    /// Largest non-negative magnitude representable by this integer type.
    #[must_use]
    pub const fn integer_max_magnitude(self) -> Option<u128> {
        let bits = match self.integer_bits() {
            Some(bits) => bits,
            None => return None,
        };
        if self.is_signed_integer() {
            Some((1_u128 << (bits - 1)) - 1)
        } else {
            Some((1_u128 << bits) - 1)
        }
    }

    /// Absolute magnitude of the minimum value for a signed integer.
    #[must_use]
    pub const fn signed_min_magnitude(self) -> Option<u128> {
        if !self.is_signed_integer() {
            return None;
        }
        match self.integer_bits() {
            Some(bits) => Some(1_u128 << (bits - 1)),
            None => None,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::Type;

    #[test]
    fn every_user_primitive_round_trips_through_its_name() {
        for ty in Type::USER_PRIMITIVES {
            assert_eq!(Type::from_name(ty.name()), Some(ty));
            assert!(ty.is_user_primitive());
        }
        assert_eq!(Type::from_name("unit"), None);
        assert_eq!(Type::from_name("String"), None);
    }

    #[test]
    fn integer_ranges_cover_fixed_and_pointer_sized_types() {
        assert_eq!(Type::I8.integer_max_magnitude(), Some(127));
        assert_eq!(Type::I8.signed_min_magnitude(), Some(128));
        assert_eq!(Type::U8.integer_max_magnitude(), Some(255));
        assert_eq!(Type::I64.integer_max_magnitude(), Some(i64::MAX as u128));
        assert_eq!(Type::U64.integer_max_magnitude(), Some(u64::MAX as u128));
        assert_eq!(Type::Isize.integer_bits(), Some(usize::BITS));
        assert_eq!(Type::Usize.integer_bits(), Some(usize::BITS));
    }
}
