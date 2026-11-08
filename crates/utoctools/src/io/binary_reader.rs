use std::cmp::Ordering;
use std::io::{Read, Seek, SeekFrom};
use anyhow::{bail, Result};
use byteorder::{ReadBytesExt, BE, LE};

pub struct BinaryReader<R: Read + Seek>
{
    Stream: R,
    Position: u64,
    Length: u64,
}

impl<R: Read + Seek> BinaryReader<R>
{

pub fn New(mut Stream: R) -> Result<Self>
{
    let Position = Stream.stream_position()?;
    let Length = Stream.seek(SeekFrom::End(0))?;
    Stream.seek(SeekFrom::Start(Position))?;

    Ok(Self { Stream, Position, Length })
}

pub fn Position(&self) -> u64
{
    self.Position
}

pub fn Seek(&mut self, SeekPos: SeekFrom) -> Result<u64>
{
    self.Position = self.Stream.seek(SeekPos)?;
    Ok(self.Position)
}

pub fn ReadU8(&mut self) -> Result<u8>
{
    self.EnsureRemainingBytes(1)?;
    let Value = self.Stream.read_u8()?;
    self.Position += 1;
    Ok(Value)
}

pub fn ReadU16(&mut self) -> Result<u16>
{
    self.EnsureRemainingBytes(2)?;
    let Value = self.Stream.read_u16::<LE>()?;
    self.Position += 2;
    Ok(Value)
}

pub fn ReadU16BE(&mut self) -> Result<u16>
{
    self.EnsureRemainingBytes(2)?;
    let Value = self.Stream.read_u16::<BE>()?;
    self.Position += 2;
    Ok(Value)
}

pub fn ReadU32(&mut self) -> Result<u32>
{
    self.EnsureRemainingBytes(4)?;
    let Value = self.Stream.read_u32::<LE>()?;
    self.Position += 4;
    Ok(Value)
}

pub fn ReadU64(&mut self) -> Result<u64>
{
    self.EnsureRemainingBytes(8)?;
    let Value = self.Stream.read_u64::<LE>()?;
    self.Position += 8;
    Ok(Value)
}

pub fn ReadI8(&mut self) -> Result<i8>
{
    self.EnsureRemainingBytes(1)?;
    let Value = self.Stream.read_i8()?;
    self.Position += 1;
    Ok(Value)
}

pub fn ReadI16(&mut self) -> Result<i16>
{
    self.EnsureRemainingBytes(2)?;
    let Value = self.Stream.read_i16::<LE>()?;
    self.Position += 2;
    Ok(Value)
}

pub fn ReadI32(&mut self) -> Result<i32>
{
    self.EnsureRemainingBytes(4)?;
    let Value = self.Stream.read_i32::<LE>()?;
    self.Position += 4;
    Ok(Value)
}

pub fn ReadI64(&mut self) -> Result<i64>
{
    self.EnsureRemainingBytes(8)?;
    let Value = self.Stream.read_i64::<LE>()?;
    self.Position += 8;
    Ok(Value)
}

pub fn ReadF32(&mut self) -> Result<f32>
{
    self.EnsureRemainingBytes(4)?;
    let Value = self.Stream.read_f32::<LE>()?;
    self.Position += 4;
    Ok(Value)
}

pub fn ReadF64(&mut self) -> Result<f64>
{
    self.EnsureRemainingBytes(8)?;
    let Value = self.Stream.read_f64::<LE>()?;
    self.Position += 8;
    Ok(Value)
}

pub fn ReadBoolean32(&mut self) -> Result<bool>
{
    Ok(self.ReadU32()? != 0)
}

pub fn ReadBytes(&mut self, Count: usize) -> Result<Vec<u8>>
{
    self.EnsureRemainingBytes(Count)?;
    let mut Buffer = vec![0u8; Count];
    self.Stream.read_exact(&mut Buffer)?;
    self.Position += Count as u64;
    Ok(Buffer)
}

pub fn ReadFixedBytes<const N: usize>(&mut self) -> Result<[u8; N]>
{
    self.EnsureRemainingBytes(N)?;
    let mut Buffer = [0u8; N];
    self.Stream.read_exact(&mut Buffer)?;
    self.Position += N as u64;
    Ok(Buffer)
}
    
pub fn ReadSlice(&mut self, Buffer: &mut [u8]) -> Result<()>
{
    self.EnsureRemainingBytes(Buffer.len())?;
    self.Stream.read_exact(Buffer)?;
    self.Position += Buffer.len() as u64;
    Ok(())
}

pub fn ReadFString(&mut self) -> Result<String>
{
    let Num = self.ReadI32()?;

    match Num.cmp(&0)
    {
        Ordering::Equal =>
        {
            Ok(String::new())
        }
        Ordering::Greater =>
        {
            let CharCount = (Num - 1) as usize;
            let Str = self.ReadUtf8String(CharCount)?;
            self.ReadU8()?; // Skip null terminator
            Ok(Str)
        }
        Ordering::Less =>
        {
            let CharCount = (Num.unsigned_abs() - 1) as usize;
            let Str = self.ReadUtf16String(CharCount)?;
            self.ReadU16()?; // Skip null terminator
            Ok(Str)
        }
    }
}

pub fn ReadUtf8String(&mut self, CharCount: usize) -> Result<String>
{
    let Chars = self.ReadBytes(CharCount)?;
    Ok(String::from_utf8(Chars)?)
}

pub fn ReadUtf16String(&mut self, CharCount: usize) -> Result<String>
{
    self.EnsureRemainingBytes(CharCount * 2)?;
    let mut WideChars = vec![0u16; CharCount];
    self.Stream.read_u16_into::<LE>(&mut WideChars)?;
    self.Position += (CharCount as u64) * 2;
    Ok(String::from_utf16(&WideChars)?)
}

pub fn ReadNullPaddedUtf8String(&mut self, FixedSize: usize) -> Result<String>
{
    let mut Chars = self.ReadBytes(FixedSize)?;

    if let Some(pos) = Chars.iter().position(|&b| b == 0)
    {
        Chars.truncate(pos);
    }

    Ok(String::from_utf8(Chars)?)
}

pub fn ReadArray<T, F>(&mut self, Count: usize, mut ReadElem: F) -> Result<Vec<T>>
where
    F: FnMut(&mut Self) -> Result<T>,
{
    self.EnsureRemainingBytes(Count)?;

    let mut Array = Vec::with_capacity(Count);
    for _ in 0..Count
    {
        Array.push(ReadElem(self)?);
    }

    Ok(Array)
}

pub fn ReadTArray<T, F>(&mut self, ReadElem: F) -> Result<Vec<T>>
where
    F: FnMut(&mut Self) -> Result<T>,
{
    let Count = self.ReadU32()? as usize;
    self.ReadArray(Count, ReadElem)
}

pub fn ReadByteTArray(&mut self) -> Result<Vec<u8>>
{
    let Count = self.ReadU32()? as usize;
    self.ReadBytes(Count)
}

fn EnsureRemainingBytes(&self, Count: usize) -> Result<()>
{
    let Remaining = self.Length.saturating_sub(self.Position);

    if Count as u64 > Remaining
    {
        bail!("Attempted to read {} bytes, but only {} bytes remain", Count, Remaining);
    }

    Ok(())
}

} // impl BinaryReader
