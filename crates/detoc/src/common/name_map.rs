use std::borrow::Cow;
use std::collections::HashMap;
use anyhow::{bail, Result};
use crate::io::{FBinaryReader, FBinaryWriter};
use crate::common::hashing::{CityHashUtf8IgnoreAsciiCase, CityHashUtf16IgnoreAsciiCase};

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
    debug_assert_eq!(Name.Type, self.Type, "Internal error: FMappedName type mismatch");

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
        return FMappedName::New(ExistingIndex as u32, self.Type, Number);
    }

    let Index = self.Names.len();
    self.Names.push(Name.to_string());
    self.NameLookup.insert(Name.to_string(), Index);

    FMappedName::New(Index as u32, self.Type, Number)
}

pub fn CopyRawNames(&self) -> Vec<String>
{
    self.Names.clone()
}

pub fn Read(Ar: &mut FBinaryReader, Type: EMappedNameType) -> Result<Self>
{
    let Names = Self::ReadNameBatch(Ar)?;
    Ok(Self::CreateFromNames(Type, Names))
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Self::WriteNameBatch(Ar, &self.Names)
}

pub fn ReadNameBatch(Ar: &mut FBinaryReader) -> Result<Vec<String>>
{
    let NumNames = Ar.ReadU32()? as usize;
    if NumNames == 0
    {
        return Ok(vec![]);
    }

    let _NumStringBytes = Ar.ReadU32()?; // TODO(perf): Use this to pre-allocate buffer for all names?
    let _HashVersion = Ar.ReadU64()?;
    Ar.Skip(NumNames * 8)?; // HashBytes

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

pub fn WriteNameBatch<T>(Ar: &mut FBinaryWriter, Names: &[T]) -> Result<()>
where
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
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

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FMappedName
{
    Index: u32,
    Type: EMappedNameType,
    Number: u32,
}

impl FMappedName
{

pub const SIZE: usize = 4 + 4; // Serialized as just two u32!
    
const INDEX_BITS: u32 = 30;
const INDEX_MASK: u32 = (1 << Self::INDEX_BITS) - 1;
const TYPE_MASK: u32 = !Self::INDEX_MASK;
const TYPE_SHIFT: u32 = Self::INDEX_BITS;

pub fn New(Index: u32, Type: EMappedNameType, Number: u32) -> Self
{
    assert!(Index <= Self::INDEX_MASK, "FMappedName index {Index} exceeds 30-bit maximum ({})", Self::INDEX_MASK);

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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let IndexAndType = Ar.ReadU32()?;
    let Number = Ar.ReadU32()?;

    let Index = IndexAndType & Self::INDEX_MASK;
    let RawType = (IndexAndType & Self::TYPE_MASK) >> Self::TYPE_SHIFT;
    let Type = EMappedNameType::FromU32(RawType)?;

    Ok(Self { Index, Type, Number })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    let IndexAndType = self.Index | ((self.Type as u32) << Self::TYPE_SHIFT);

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
        if matches!(Right.as_bytes(), [b'0'] | [b'1'..=b'9', ..])
        {
            if let Ok(ParsedNumber) = Right.parse::<i32>()
            {
                if let Some(InternalNumber) = ParsedNumber.checked_add(1)
                {
                    return (Left, InternalNumber as u32);
                }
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
    if Value.is_ascii()
    {
        CityHashUtf8IgnoreAsciiCase(Value)
    }
    else
    {
        CityHashUtf16IgnoreAsciiCase(Value)
    }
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
use rstest::rstest;

#[rstest]
#[case("", "", 0)]
#[case("None", "None", 0)]
#[case("Rocket_1", "Rocket", 2)]
#[case("Rocket_04", "Rocket_04", 0)]
#[case("Rocket_4", "Rocket", 5)]
#[case("BP_Player", "BP_Player", 0)]
#[case("SM_Cube_2_0", "SM_Cube_2", 1)]
#[case("Rocket_0", "Rocket", 1)]
#[case("Rocket_00", "Rocket_00", 0)]
#[case("Rocket_", "Rocket_", 0)]
#[case("Rocket_+1", "Rocket_+1", 0)]
#[case("Rocket_+0", "Rocket_+0", 0)]
#[case("Rocket_+04", "Rocket_+04", 0)]
#[case("Rocket_-1", "Rocket_-1", 0)]
#[case("Rocket_2147483646", "Rocket", 2147483647)]
#[case("Rocket_2147483647", "Rocket_2147483647", 0)]
#[case("Rocket_4294967295", "Rocket_4294967295", 0)]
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
    let mut Writer = FBinaryWriter::New();
    FNameMap::WriteNameBatch(&mut Writer, Input).unwrap();
    let Buffer = Writer.IntoBytes();

    let mut Reader = FBinaryReader::New(&Buffer);
    let Output = FNameMap::ReadNameBatch(&mut Reader).unwrap();

    assert_eq!(Output, Input);
    assert_eq!(Reader.Position(), Buffer.len() as u64);
}

} // mod Tests
