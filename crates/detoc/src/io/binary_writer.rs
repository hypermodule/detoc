use std::io::{Cursor, Seek, SeekFrom, Write};
use anyhow::{bail, Result};

#[derive(Default)]
pub struct FBinaryWriter
{
    Stream: Cursor<Vec<u8>>,
}

impl FBinaryWriter
{

pub fn New() -> Self
{
    Self { Stream: Cursor::new(Vec::new()) }
}

pub fn IntoBytes(self) -> Vec<u8>
{
    self.Stream.into_inner()
}

pub fn AsBytes(&self) -> &[u8]
{
    self.Stream.get_ref()
}

pub fn Position(&self) -> u64
{
    self.Stream.position()
}

pub fn Seek(&mut self, Position: SeekFrom) -> Result<u64>
{
    Ok(self.Stream.seek(Position)?)
}

pub fn WriteU8(&mut self, Value: u8) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteU16(&mut self, Value: u16) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteU16BE(&mut self, Value: u16) -> Result<()>
{
    self.Stream.write_all(&Value.to_be_bytes())?;
    Ok(())
}

pub fn WriteU32(&mut self, Value: u32) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteU64(&mut self, Value: u64) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteI8(&mut self, Value: i8) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteI16(&mut self, Value: i16) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteI32(&mut self, Value: i32) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteI64(&mut self, Value: i64) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteF32(&mut self, Value: f32) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteF64(&mut self, Value: f64) -> Result<()>
{
    self.Stream.write_all(&Value.to_le_bytes())?;
    Ok(())
}

pub fn WriteBoolean32(&mut self, Value: bool) -> Result<()>
{
    self.WriteU32(u32::from(Value))
}

pub fn WriteBytes(&mut self, Bytes: &[u8]) -> Result<()>
{
    self.Stream.write_all(Bytes)?;
    Ok(())
}

pub fn WriteFString(&mut self, Value: &str) -> Result<()>
{
    if Value.is_empty()
    {
        self.WriteI32(0)?;
    }
    else if Value.is_ascii()
    {
        let CharCount = Value.len() as i32;
        self.WriteI32(CharCount + 1)?;
        self.WriteUtf8String(Value)?;
        self.WriteU8(0)?; // Null terminator
    }
    else
    {
        let CharCount = Value.encode_utf16().count() as i32;
        self.WriteI32(-(CharCount + 1))?;
        self.WriteUtf16String(Value)?;
        self.WriteU16(0)?; // Null terminator
    }

    Ok(())
}

pub fn WriteUtf8String(&mut self, Value: &str) -> Result<()>
{
    self.WriteBytes(Value.as_bytes())
}

pub fn WriteUtf16String(&mut self, Value: &str) -> Result<()>
{
    for WideChar in Value.encode_utf16()
    {
        self.WriteU16(WideChar)?;
    }

    Ok(())
}

pub fn WriteNullPaddedUtf8String(&mut self, Value: &str, FixedSize: usize) -> Result<()>
{
    let Bytes = Value.as_bytes();
    if Bytes.len() > FixedSize
    {
        bail!("String length ({}) exceeds fixed buffer size ({})", Bytes.len(), FixedSize);
    }

    self.WriteUtf8String(Value)?;
    self.WriteZeros(FixedSize - Bytes.len())?;

    Ok(())
}

pub fn WriteZeros(&mut self, Count: usize) -> Result<()>
{
    // Write in chunks to avoid allocating
    const CHUNK: [u8; 64] = [0; 64];
    
    let mut Remaining = Count;
    while Remaining > 0
    {
        let WriteLen = Remaining.min(CHUNK.len());
        self.WriteBytes(&CHUNK[..WriteLen])?;
        Remaining -= WriteLen;
    }
    
    Ok(())
}

pub fn WriteArray<T, F>(&mut self, Slice: &[T], mut WriteElem: F) -> Result<()>
where
    F: FnMut(&T, &mut Self) -> Result<()>,
{
    for Element in Slice
    {
        WriteElem(Element, self)?;
    }

    Ok(())
}

pub fn WriteTArray<T, F>(&mut self, Slice: &[T], WriteElem: F) -> Result<()>
where
    F: FnMut(&T, &mut Self) -> Result<()>,
{
    self.WriteU32(Slice.len() as u32)?;
    self.WriteArray(Slice, WriteElem)
}
    
pub fn WriteByteTArray(&mut self, Bytes: &[u8]) -> Result<()>
{
    self.WriteU32(Bytes.len().try_into()?)?;
    self.WriteBytes(Bytes)
}

} // impl BinaryWriter
