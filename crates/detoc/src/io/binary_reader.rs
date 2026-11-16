use std::cmp::Ordering;
use std::io::SeekFrom;
use anyhow::{bail, Result};

pub struct BinaryReader<'a>
{
    Data: &'a [u8],
    Position: usize,
}

impl<'a> BinaryReader<'a>
{

pub fn New(Data: &'a [u8]) -> Self
{
    Self { Data, Position: 0 }
}

pub fn Position(&self) -> u64
{
    self.Position as u64
}

pub fn Seek(&mut self, SeekPos: SeekFrom) -> Result<u64>
{
    let NewPos: Option<usize> = match SeekPos
    {
        SeekFrom::Start(Offset) => Offset.try_into().ok(),
        SeekFrom::End(Offset) => (self.Data.len() as i64).checked_add(Offset).and_then(|Pos| Pos.try_into().ok()),
        SeekFrom::Current(Offset) => (self.Position as i64).checked_add(Offset).and_then(|Pos| Pos.try_into().ok()),
    };

    match NewPos
    {
        Some(Pos) =>
        {
            self.Position = Pos;
            Ok(self.Position as u64)
        }
        None => bail!("Invalid seek to {:?}", SeekPos),
    }
}

pub fn ReadU8(&mut self) -> Result<u8>
{
    let [Value] = self.ReadFixedBytes::<1>()?;
    Ok(Value)
}

pub fn ReadU16(&mut self) -> Result<u16>
{
    Ok(u16::from_le_bytes(self.ReadFixedBytes::<2>()?))
}

pub fn ReadU16BE(&mut self) -> Result<u16>
{
    Ok(u16::from_be_bytes(self.ReadFixedBytes::<2>()?))
}

pub fn ReadU32(&mut self) -> Result<u32>
{
    Ok(u32::from_le_bytes(self.ReadFixedBytes::<4>()?))
}

pub fn ReadU64(&mut self) -> Result<u64>
{
    Ok(u64::from_le_bytes(self.ReadFixedBytes::<8>()?))
}

pub fn ReadI8(&mut self) -> Result<i8>
{
    let [Value] = self.ReadFixedBytes::<1>()?;
    Ok(Value as i8)
}

pub fn ReadI16(&mut self) -> Result<i16>
{
    Ok(i16::from_le_bytes(self.ReadFixedBytes::<2>()?))
}

pub fn ReadI32(&mut self) -> Result<i32>
{
    Ok(i32::from_le_bytes(self.ReadFixedBytes::<4>()?))
}

pub fn ReadI64(&mut self) -> Result<i64>
{
    Ok(i64::from_le_bytes(self.ReadFixedBytes::<8>()?))
}

pub fn ReadF32(&mut self) -> Result<f32>
{
    Ok(f32::from_le_bytes(self.ReadFixedBytes::<4>()?))
}

pub fn ReadF64(&mut self) -> Result<f64>
{
    Ok(f64::from_le_bytes(self.ReadFixedBytes::<8>()?))
}

pub fn ReadBoolean32(&mut self) -> Result<bool>
{
    Ok(self.ReadU32()? != 0)
}

pub fn ReadByteSlice(&mut self, Count: usize) -> Result<&'a [u8]>
{
    self.EnsureRemainingBytes(Count)?;
    let Slice = &self.Data[self.Position..self.Position + Count];
    self.Position += Count;
    Ok(Slice)
}

pub fn ReadBytes(&mut self, Count: usize) -> Result<Vec<u8>>
{
    Ok(self.ReadByteSlice(Count)?.to_vec())
}

pub fn ReadFixedBytes<const N: usize>(&mut self) -> Result<[u8; N]>
{
    self.EnsureRemainingBytes(N)?;
    let Buffer: [u8; N] = self.Data[self.Position..self.Position + N].try_into()?;
    self.Position += N;
    Ok(Buffer)
}

pub fn ReadSlice(&mut self, Buffer: &mut [u8]) -> Result<()>
{
    let Slice = self.ReadByteSlice(Buffer.len())?;
    Buffer.copy_from_slice(Slice);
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
    let Bytes = self.ReadByteSlice(CharCount * 2)?;
    let (Pairs, _) = Bytes.as_chunks::<2>();
    let WideChars: Vec<u16> = Pairs.iter().map(|&Pair| u16::from_le_bytes(Pair)).collect();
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
    let Remaining = self.Data.len().saturating_sub(self.Position);

    if Count > Remaining
    {
        bail!("Attempted to read {} bytes, but only {} bytes remain", Count, Remaining);
    }

    Ok(())
}

} // impl BinaryReader
