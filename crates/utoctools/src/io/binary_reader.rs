use std::cmp::Ordering;
use std::io::{Read, Seek, SeekFrom};
use anyhow::{bail, Result};
use byteorder::{ReadBytesExt, BE, LE};

pub struct BinaryReader<R: Read + Seek>
{
    Stream: R,
    Length: u64,
}

impl<R: Read + Seek> BinaryReader<R>
{

pub fn New(mut Stream: R) -> Result<Self>
{
    let CurrentPos = Stream.stream_position()?;
    let Length = Stream.seek(SeekFrom::End(0))?;
    Stream.seek(SeekFrom::Start(CurrentPos))?;

    Ok(Self { Stream, Length })
}

pub fn Position(&mut self) -> Result<u64>
{
    Ok(self.Stream.stream_position()?)
}

pub fn Seek(&mut self, Position: SeekFrom) -> Result<u64>
{
    Ok(self.Stream.seek(Position)?)
}

pub fn ReadU8(&mut self) -> Result<u8>
{
    Ok(self.Stream.read_u8()?)
}

pub fn ReadU16(&mut self) -> Result<u16>
{
    Ok(self.Stream.read_u16::<LE>()?)
}

pub fn ReadU16BE(&mut self) -> Result<u16>
{
    Ok(self.Stream.read_u16::<BE>()?)
}

pub fn ReadU32(&mut self) -> Result<u32>
{
    Ok(self.Stream.read_u32::<LE>()?)
}

pub fn ReadU64(&mut self) -> Result<u64>
{
    Ok(self.Stream.read_u64::<LE>()?)
}

pub fn ReadI8(&mut self) -> Result<i8>
{
    Ok(self.Stream.read_i8()?)
}

pub fn ReadI16(&mut self) -> Result<i16>
{
    Ok(self.Stream.read_i16::<LE>()?)
}

pub fn ReadI32(&mut self) -> Result<i32>
{
    Ok(self.Stream.read_i32::<LE>()?)
}

pub fn ReadI64(&mut self) -> Result<i64>
{
    Ok(self.Stream.read_i64::<LE>()?)
}

pub fn ReadF32(&mut self) -> Result<f32>
{
    Ok(self.Stream.read_f32::<LE>()?)
}

pub fn ReadF64(&mut self) -> Result<f64>
{
    Ok(self.Stream.read_f64::<LE>()?)
}

pub fn ReadBoolean32(&mut self) -> Result<bool>
{
    Ok(self.Stream.read_u32::<LE>()? != 0)
}

pub fn ReadBytes(&mut self, Count: usize) -> Result<Vec<u8>>
{
    self.EnsureRemainingBytes(Count)?;
    let mut Buffer = vec![0u8; Count];
    self.Stream.read_exact(&mut Buffer)?;
    Ok(Buffer)
}

pub fn ReadFixedBytes<const N: usize>(&mut self) -> Result<[u8; N]>
{
    self.EnsureRemainingBytes(N)?;
    let mut Buffer = [0u8; N];
    self.Stream.read_exact(&mut Buffer)?;
    Ok(Buffer)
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
            let Chars = self.ReadBytes(CharCount)?;
            self.ReadU8()?; // Skip null terminator
            Ok(String::from_utf8(Chars)?)
        }
        Ordering::Less =>
        {
            let CharCount = (-Num - 1) as usize;
            self.EnsureRemainingBytes(CharCount * 2 + 2)?;
            let mut WideChars = vec![0u16; CharCount];
            self.Stream.read_u16_into::<LE>(&mut WideChars)?;
            self.ReadU16()?; // Skip null terminator
            Ok(String::from_utf16(&WideChars)?)
        }
    }
}

pub fn ReadUtf8String(&mut self) -> Result<String>
{
    let CharCount = self.ReadU32()? as usize;
    let Chars = self.ReadBytes(CharCount)?;
    Ok(String::from_utf8(Chars)?)
}

pub fn ReadFixedSizeString(&mut self, FixedSize: usize) -> Result<String>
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

pub fn ReadLengthPrefixedArray<T, F>(&mut self, ReadElem: F) -> Result<Vec<T>>
where
    F: FnMut(&mut Self) -> Result<T>,
{
    let Count = self.ReadU32()? as usize;
    self.ReadArray(Count, ReadElem)
}

fn EnsureRemainingBytes(&mut self, Count: usize) -> Result<()>
{
    let CurrentPos = self.Stream.stream_position()?;
    let Remaining = self.Length.saturating_sub(CurrentPos);

    if Count as u64 > Remaining
    {
        bail!("Attempted to read {} bytes, but only {} bytes remain", Count, Remaining);
    }

    Ok(())
}

} // impl BinaryReader
