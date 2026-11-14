pub fn CityHashUtf16WithAsciiMapper<F>(Value: &str, MapAscii: F) -> u64
where
    F: Fn(u8) -> u8,
{
    const STACK_BUFFER_SIZE: usize = 512;

    let Utf16Length = Value.len() * 2;

    // Fast path (no heap allocation)
    if Utf16Length <= STACK_BUFFER_SIZE && Value.is_ascii()
    {
        let mut Buffer = [0u8; STACK_BUFFER_SIZE];

        let Mapped = &mut Buffer[..Utf16Length];
        let (Pairs, _) = Mapped.as_chunks_mut::<2>();

        for (Pair, &Byte) in Pairs.iter_mut().zip(Value.as_bytes())
        {
            Pair[0] = MapAscii(Byte);
        }

        return cityhasher::hash(Mapped);
    }

    // General fallback for longer or non-ASCII strings
    let mut Bytes = Vec::with_capacity(Utf16Length);
    for WideChar in Value.encode_utf16()
    {
        let Mapped = if WideChar < 128 { u16::from(MapAscii(WideChar as u8)) } else { WideChar };
        Bytes.extend_from_slice(&Mapped.to_le_bytes());
    }
    cityhasher::hash(&Bytes)
}

pub fn CityHashUtf16IgnoreAsciiCase(Value: &str) -> u64
{
    CityHashUtf16WithAsciiMapper(Value, |Byte| Byte.to_ascii_lowercase())
}

pub fn CityHashUtf8IgnoreAsciiCase(Value: &str) -> u64
{
    debug_assert!(Value.is_ascii());

    const STACK_BUFFER_SIZE: usize = 256;

    if Value.len() <= STACK_BUFFER_SIZE
    {
        let mut Buffer = [0u8; STACK_BUFFER_SIZE];
        let Lower = &mut Buffer[..Value.len()];
        Lower.copy_from_slice(Value.as_bytes());
        Lower.make_ascii_lowercase();
        return cityhasher::hash(Lower);
    }

    cityhasher::hash(Value.to_ascii_lowercase().as_bytes())
}
