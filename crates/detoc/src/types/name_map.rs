use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Seek, Write};
use anyhow::{bail, Result};
use crate::io::{BinaryReader, BinaryWriter};

/*
================
FNameMap
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FNameMap
{
    Type: EMappedNameType,
    Names: Vec<String>,
    NameLookup: HashMap<String, usize>, // TODO(perf): Use IndexSet?
}

impl FNameMap
{
const FNameHashAlgorithmId: u64 = 0xC164_0000;

pub fn Create(Type: EMappedNameType) -> Self
{
    Self
    {
        Type,
        Names: Vec::new(),
        NameLookup: HashMap::new(),
    }
}

pub fn CreateFromNames(Type: EMappedNameType, Names: Vec<String>) -> Self
{
    let mut NameLookup = HashMap::with_capacity(Names.len());

    for (Index, Name) in Names.iter().cloned().enumerate()
    {
        NameLookup.insert(Name, Index);
    }

    Self { Type, Names, NameLookup }
}

pub fn Resolve(&self, Name: FMappedName) -> Cow<'_, str>
{
    assert_eq!(Name.Type, self.Type, "Internal error: FMappedName type mismatch");

    let Text = &self.Names[Name.Index as usize];

    if Name.Number == 0
    {
        Text.into()
    }
    else
    {
        format!("{Text}_{}", Name.Number - 1).into()
    }
}

pub fn Store(&mut self, NameWithNumber: &str) -> FMappedName
{
    let (Name, Number) = SplitNameWithNumber(NameWithNumber);

    // Don't extend name map if Name is already present
    if let Some(&ExistingIndex) = self.NameLookup.get(Name)
    {
        return FMappedName::Create(ExistingIndex as u32, self.Type, Number);
    }

    let Index = self.Names.len();
    self.Names.push(Name.to_string());
    self.NameLookup.insert(Name.to_string(), Index);

    FMappedName::Create(Index as u32, self.Type, Number)
}

pub fn CopyRawNames(&self) -> Vec<String>
{
    self.Names.clone()
}

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>, Type: EMappedNameType) -> Result<Self>
{
    let Names = Self::ReadNameBatch(Ar)?;
    Ok(Self::CreateFromNames(Type, Names))
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Self::WriteNameBatch(Ar, &self.Names)
}

pub fn ReadNameBatch<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Vec<String>>
{
    let NumNames = Ar.ReadU32()? as usize;
    if NumNames == 0
    {
        return Ok(vec![]);
    }

    let _NumStringBytes = Ar.ReadU32()?; // TODO(perf): Use this to pre-allocate buffer for all names?
    let _HashVersion = Ar.ReadU64()?;
    let _HashBytes = Ar.ReadBytes(NumNames * 8)?;

    let NameHeaders = Ar.ReadArray(NumNames, FSerializedNameHeader::Read)?;

    let mut Names: Vec<String> = Vec::with_capacity(NumNames);
    for Header in NameHeaders
    {
        let Length = Header.Length() as usize;

        let Name = if Header.IsUtf16()
        {
            Ar.ReadUtf16String(Length)?
        }
        else
        {
            Ar.ReadUtf8String(Length)?
        };

        Names.push(Name);
    }

    Ok(Names)
}

pub fn WriteNameBatch<W, T>(Ar: &mut BinaryWriter<W>, Names: &[T]) -> Result<()>
where
    W: Write + Seek,
    T: AsRef<str>,
{
    let NumNames: u32 = Names.len().try_into()?;
    Ar.WriteU32(NumNames)?;

    if Names.is_empty()
    {
        return Ok(());
    }

    let NameHeaders: Vec<FSerializedNameHeader> = Names
        .iter()
        .map(|Name| FSerializedNameHeader::TryCreate(Name.as_ref()))
        .collect::<Result<_>>()?;

    let NumStringBytes: u32 = NameHeaders.iter().map(FSerializedNameHeader::NumBytes).sum();
    Ar.WriteU32(NumStringBytes)?;

    Ar.WriteU64(Self::FNameHashAlgorithmId)?;

    for Name in Names
    {
        Ar.WriteU64(HashFName(Name.as_ref()))?;
    }

    Ar.WriteArray(&NameHeaders, FSerializedNameHeader::Write)?;

    for (Name, Header) in Names.iter().zip(NameHeaders.iter())
    {
        let Name = Name.as_ref();

        if Header.IsUtf16()
        {
            Ar.WriteUtf16String(Name)?;
        }
        else
        {
            Ar.WriteUtf8String(Name)?;
        }
    }

    Ok(())
}

} // impl FNameMap

/*
================
FSerializedNameHeader
================
*/

pub struct FSerializedNameHeader
{
    NameHeader: u16,
}

impl FSerializedNameHeader
{
const IsUtf16Mask: u16 = 1 << 15;
const LengthMask: u16 = !Self::IsUtf16Mask;

pub fn TryCreate(Name: &str) -> Result<Self>
{
    let bIsUtf16 = !Name.is_ascii();

    let CharCount = if bIsUtf16
    {
        Name.encode_utf16().count()
    }
    else
    {
        Name.len()
    };

    if CharCount > Self::LengthMask as usize
    {
        bail!("Name length {CharCount} exceeds 15-bit maximum ({})", Self::LengthMask);
    }

    let NameHeader = (CharCount as u16) | ((bIsUtf16 as u16) << 15);

    Ok(Self { NameHeader })
}

pub fn IsUtf16(&self) -> bool
{
    self.NameHeader & Self::IsUtf16Mask != 0
}

pub fn Length(&self) -> u16
{
    self.NameHeader & Self::LengthMask
}

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let NameHeader = Ar.ReadU16BE()?;
    Ok(Self { NameHeader })
}

pub fn NumBytes(&self) -> u32
{
    if self.IsUtf16()
    {
        (self.Length() as u32) * 2
    }
    else
    {
        self.Length() as u32
    }
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU16BE(self.NameHeader)?;
    Ok(())
}

} // impl FSerializedNameHeader

/*
================
FMappedName
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FMappedName
{
    Index: u32,
    Type: EMappedNameType,
    Number: u32,
}

impl FMappedName
{

const IndexBits: u32 = 30;
const IndexMask: u32 = (1 << Self::IndexBits) - 1;
const TypeMask: u32 = !Self::IndexMask;
const TypeShift: u32 = Self::IndexBits;

pub fn Create(Index: u32, Type: EMappedNameType, Number: u32) -> Self
{
    assert!(
        Index <= Self::IndexMask,
        "FMappedName index {Index} exceeds 30-bit maximum ({})",
        Self::IndexMask
    );

    Self { Index, Type, Number }
}

pub fn Index(&self) -> u32
{
    self.Index
}

pub fn Type(&self) -> EMappedNameType
{
    self.Type
}

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let IndexAndType = Ar.ReadU32()?;
    let Number = Ar.ReadU32()?;

    let Index = IndexAndType & Self::IndexMask;
    let RawType = (IndexAndType & Self::TypeMask) >> Self::TypeShift;
    let Type = EMappedNameType::FromU32(RawType)?;

    Ok(Self { Index, Type, Number })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    let IndexAndType = self.Index | ((self.Type as u32) << Self::TypeShift);

    Ar.WriteU32(IndexAndType)?;
    Ar.WriteU32(self.Number)?;

    Ok(())
}

} // impl FMappedName

/*
================
EMappedNameType
================
*/

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EMappedNameType
{
    #[default]
    Package   = 0,
    Container = 1,
    Global    = 2,
}

impl EMappedNameType
{

pub fn FromU32(Value: u32) -> Result<Self>
{
    match Value
    {
        0 => Ok(Self::Package),
        1 => Ok(Self::Container),
        2 => Ok(Self::Global),
        _ => bail!("Unsupported EMappedNameType value: {}", Value),
    }
}

} // impl EMappedNameType

/*
================
Util
================
*/

/// Breaks down a Name_N string into (Name, N) (setting N=0 if there's no trailing _N).
pub fn SplitNameWithNumber(Name: &str) -> (&str, u32)
{
    if let Some((Left, Right)) = Name.rsplit_once('_')
    {
        let HasLeadingZero = Right.len() > 1 && Right.starts_with('0');

        if !HasLeadingZero
        {
            if let Ok(ParsedNumber) = Right.parse::<u32>()
            {
                return (Left, ParsedNumber + 1);
            }
        }
    }

    (Name, 0)
}

/*
================
Hashing
================
*/

fn HashFName(Value: &str) -> u64
{
    if !Value.is_ascii()
    {
        let mut Bytes = Vec::with_capacity(Value.len() * 2);

        for WideChar in Value.encode_utf16()
        {
            let Lower = match u8::try_from(WideChar)
            {
                Ok(Byte) => Byte.to_ascii_lowercase().into(),
                _ => WideChar,
            };

            Bytes.extend_from_slice(&Lower.to_le_bytes());
        }

        return cityhasher::hash(&Bytes);
    }

    const StackBufferSize: usize = 256;

    // ASCII fast path (no allocation)
    if Value.len() <= StackBufferSize
    {
        let mut Buffer = [0u8; StackBufferSize];
        let Lower = &mut Buffer[..Value.len()];
        Lower.copy_from_slice(Value.as_bytes());
        Lower.make_ascii_lowercase();
        return cityhasher::hash(Lower);
    }

    // ASCII fallback (allocating)
    cityhasher::hash(Value.to_ascii_lowercase().as_bytes())
}

/*
================
Tests
================
*/

#[cfg(test)]
mod Tests
{
use super::*;
use std::io::Cursor;
use rstest::rstest;

#[rstest]
#[case("", "", 0)]
#[case("None", "None", 0)]
#[case("Rocket_1", "Rocket", 2)]
#[case("Rocket_04", "Rocket_04", 0)]
#[case("Rocket_4", "Rocket", 5)]
#[case("BP_Player", "BP_Player", 0)]
#[case("SM_Cube_2_0", "SM_Cube_2", 1)]
fn TestSplitName(#[case] Input: &str, #[case] ExpectedName: &str, #[case] ExpectedNumber: u32)
{
    let (Name, Number) = SplitNameWithNumber(Input);
    assert_eq!(Name, ExpectedName);
    assert_eq!(Number, ExpectedNumber);
}

#[rstest]
#[case("", 0x9AE16A3B2F90404F)]
#[case("None", 0x75370F5BA6352DC2)]
#[case("/Script/CoreUObject", 0x40DDB344F8A1052)]
#[case("BlueprintGeneratedClass", 0xF254833A9DD09818)]
#[case("ÄbcDÉf", 0xB8ED750820957D6A)]
#[case("日本語Name", 0xB5E5CD2D77B79DE7)]
#[case("Ünicode_ÀÉ", 0x6AF08449D8EA4438)]
fn TestHashFName(#[case] Name: &str, #[case] ExpectedHash: u64)
{
    assert_eq!(HashFName(Name), ExpectedHash);
}

#[test]
fn TestHashFNameLong()
{
    let LongName = "A".repeat(1000);
    assert_eq!(HashFName(&LongName), 0xb6305492b07932b5);
}

#[rstest]
#[case(&[])]
#[case(&[""])]
#[case(&["None", "/Script/CoreUObject", "BlueprintGeneratedClass"])]
#[case(&["None", "ÄbcDÉf", "日本語Name", "Ünicode_ÀÉ", "Emoji_🚀_Test", ""])]
fn TestNameBatchRoundTrip(#[case] Input: &[&str])
{
    let mut Buffer = Vec::new();
    let mut Writer = BinaryWriter::New(Cursor::new(&mut Buffer));
    FNameMap::WriteNameBatch(&mut Writer, Input).unwrap();

    let mut Reader = BinaryReader::New(Cursor::new(&Buffer)).unwrap();
    let Output = FNameMap::ReadNameBatch(&mut Reader).unwrap();

    assert_eq!(Output, Input);
    assert_eq!(Reader.Position(), Buffer.len() as u64);
}

} // mod Tests
