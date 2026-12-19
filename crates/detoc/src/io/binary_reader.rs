use std::cmp::Ordering;
use std::io::SeekFrom;
use anyhow::{anyhow, bail, Result};

pub struct FBinaryReader<'a>
{
    Data: &'a [u8],
    Position: usize,
}

impl<'a> FBinaryReader<'a>
{

pub fn New(Data: &'a [u8]) -> Self
{
    Self { Data, Position: 0 }
}

pub fn Position(&self) -> u64
{
    self.Position as u64
}

pub fn Remaining(&self) -> &'a [u8]
{
    self.Data.get(self.Position..).unwrap_or_default()
}

pub fn Seek(&mut self, SeekPos: SeekFrom) -> Result<u64>
{
    let TargetPos = match SeekPos
    {
        SeekFrom::Start(Offset) => Some(Offset),
        SeekFrom::End(Offset) => (self.Data.len() as u64).checked_add_signed(Offset),
        SeekFrom::Current(Offset) => (self.Position as u64).checked_add_signed(Offset),
    }
    .and_then(|Pos| usize::try_from(Pos).ok())
    .filter(|&Pos| Pos <= self.Data.len());

    let Some(NewPos) = TargetPos else
    {
        bail!("Invalid seek to {:?}", SeekPos);
    };

    self.Position = NewPos;
    Ok(NewPos as u64)
}

pub fn ReadU8(&mut self) -> Result<u8>
{
    Ok(u8::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadU16(&mut self) -> Result<u16>
{
    Ok(u16::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadU16BE(&mut self) -> Result<u16>
{
    Ok(u16::from_be_bytes(self.ReadFixedBytes()?))
}

pub fn ReadU32(&mut self) -> Result<u32>
{
    Ok(u32::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadU64(&mut self) -> Result<u64>
{
    Ok(u64::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadI8(&mut self) -> Result<i8>
{
    Ok(i8::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadI16(&mut self) -> Result<i16>
{
    Ok(i16::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadI32(&mut self) -> Result<i32>
{
    Ok(i32::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadI64(&mut self) -> Result<i64>
{
    Ok(i64::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadF32(&mut self) -> Result<f32>
{
    Ok(f32::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadF64(&mut self) -> Result<f64>
{
    Ok(f64::from_le_bytes(self.ReadFixedBytes()?))
}

pub fn ReadBoolean32(&mut self) -> Result<bool>
{
    Ok(self.ReadU32()? != 0)
}

pub fn ReadByteSlice(&mut self, Count: usize) -> Result<&'a [u8]>
{
    let Slice = self.Remaining()
        .get(..Count)
        .ok_or_else(|| self.OutOfBounds(Count))?;
    self.Position += Count;
    Ok(Slice)
}

pub fn ReadBytes(&mut self, Count: usize) -> Result<Vec<u8>>
{
    Ok(self.ReadByteSlice(Count)?.to_vec())
}

pub fn ReadFixedBytes<const N: usize>(&mut self) -> Result<[u8; N]>
{
    let (Bytes, _) = self.Remaining()
        .split_first_chunk::<N>()
        .ok_or_else(|| self.OutOfBounds(N))?;
    self.Position += N;
    Ok(*Bytes)
}

pub fn Skip(&mut self, Count: usize) -> Result<()>
{
    self.ReadByteSlice(Count)?;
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

pub fn ReadUtf8String(&mut self, ByteCount: usize) -> Result<String>
{
    Ok(std::str::from_utf8(self.ReadByteSlice(ByteCount)?)?.to_owned())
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
    let Bytes = self.ReadByteSlice(FixedSize)?;
    let Len = Bytes.iter().position(|&Byte| Byte == 0).unwrap_or(Bytes.len());
    Ok(std::str::from_utf8(&Bytes[..Len])?.to_owned())
}

pub fn ReadArray<T, F>(&mut self, Count: usize, mut ReadElem: F) -> Result<Vec<T>>
where
    F: FnMut(&mut Self) -> Result<T>,
{
    // Coarse check: Each element must consume at least one byte
    if Count > self.Remaining().len()
    {
        return Err(self.OutOfBounds(Count));
    }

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

#[cold]
fn OutOfBounds(&self, Count: usize) -> anyhow::Error
{
    anyhow!(
        "Attempted to read {} bytes at offset {}, but only {} bytes remain",
        Count,
        self.Position,
        self.Remaining().len()
    )
}

} // impl BinaryReader
