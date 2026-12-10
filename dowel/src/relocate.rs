//! Writing a relocation's value into its field, with the overflow checks
//! the psABI's field types imply.

// @listing place
/// Where a relocation applies: the address of the field in the running
/// program (what the psABI calls P) and its offset in the output file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub addr: u64,
    pub offset: u64,
}
// @end

// @listing field
/// A computed value and the field it goes into. The value is an `i128`, so
/// that the arithmetic on 64-bit addresses and addends can't overflow
/// before the range check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// 64 bits, any value (truncated to 64 bits, as two's complement).
    U64(i128),
    /// 32 bits that the processor zero-extends: 0 to 0xffff_ffff.
    U32(i128),
    /// 32 bits that the processor sign-extends: -0x8000_0000 to 0x7fff_ffff.
    I32(i128),
}
// @end

// @listing apply
/// Writes `field` at `place` in `image`, or says why its value doesn't fit.
pub fn apply(field: Field, place: Place, image: &mut [u8]) -> Result<(), String> {
    let at = place.offset as usize;
    match field {
        Field::U64(v) => image[at..at + 8].copy_from_slice(&(v as u64).to_le_bytes()),
        Field::U32(v) => {
            let v =
                u32::try_from(v).map_err(|_| out_of_range(v, "0", "0xffffffff"))?;
            image[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        Field::I32(v) => {
            let low_high = ("-0x80000000", "0x7fffffff");
            let v = i32::try_from(v)
                .map_err(|_| out_of_range(v, low_high.0, low_high.1))?;
            image[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    Ok(())
}

fn out_of_range(v: i128, low: &str, high: &str) -> String {
    let v = if v < 0 { format!("-{:#x}", -v) } else { format!("{v:#x}") };
    format!("out of range: {v} is not in [{low}, {high}]")
}
// @end
