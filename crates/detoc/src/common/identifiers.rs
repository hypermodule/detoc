use std::cmp::Ordering;
use std::fmt::{Debug, Display, Formatter};
use anyhow::{bail, Result, Context};
use hex::ToHex;
use crate::io::{FBinaryReader, FBinaryWriter};
use crate::common::EEngineVersion;
use crate::common::hashing::CityHashUtf16IgnoreAsciiCase;

/*
================
FGuid
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FGuid
{
    A: u32,
    B: u32,
    C: u32,
    D: u32,
}

impl FGuid
{

pub fn FromString(Value: &str) -> Result<Self>
{
    let HexString = Value.replace('-', "");

    let mut Bytes = [0u8; 16];
    hex::decode_to_slice(&HexString, &mut Bytes)
        .with_context(|| format!("Invalid GUID (expected 32 hex digits): {}", Value))?;

    let A = u32::from_be_bytes([Bytes[0], Bytes[1], Bytes[2], Bytes[3]]);
    let B = u32::from_be_bytes([Bytes[4], Bytes[5], Bytes[6], Bytes[7]]);
    let C = u32::from_be_bytes([Bytes[8], Bytes[9], Bytes[10], Bytes[11]]);
    let D = u32::from_be_bytes([Bytes[12], Bytes[13], Bytes[14], Bytes[15]]);

    Ok(Self { A, B, C, D })
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let A = Ar.ReadU32()?;
    let B = Ar.ReadU32()?;
    let C = Ar.ReadU32()?;
    let D = Ar.ReadU32()?;

    Ok(Self { A, B, C, D })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU32(self.A)?;
    Ar.WriteU32(self.B)?;
    Ar.WriteU32(self.C)?;
    Ar.WriteU32(self.D)
}

} // impl FGuid

impl Display for FGuid
{

fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result
{
    write!(
        f,
        "{:08X}-{:04X}-{:04X}-{:04X}-{:04X}{:08X}",
        self.A, self.B >> 16, self.B & 0xFFFF, self.C >> 16, self.C & 0xFFFF, self.D
    )
}

} // impl Display for FGuid

/*
================
FSHAHash
================
*/

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FSHAHash([u8; 20]);

impl FSHAHash
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let Hash = Ar.ReadFixedBytes::<20>()?;
    Ok(Self(Hash))
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteBytes(&self.0)?;
    Ok(())
}

} // impl FSHAHash

impl Debug for FSHAHash
{

fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result
{
    write!(f, "FSHAHash[{}]", self.0.encode_hex::<String>())
}

} // impl Debug for FSHAHash

/*
================
FShaderMapHash
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FShaderMapHash([u8; 20]);

impl FShaderMapHash
{

pub fn Read(Ar: &mut FBinaryReader, EngineVersion: EEngineVersion) -> Result<Self>
{
    let Size = EngineVersion.ShaderMapHashSize();
    let mut Hash = [0u8; 20];
    Hash[..Size].copy_from_slice(Ar.ReadByteSlice(Size)?);
    Ok(Self(Hash))
}

pub fn Write(&self, Ar: &mut FBinaryWriter, EngineVersion: EEngineVersion) -> Result<()>
{
    let Size = EngineVersion.ShaderMapHashSize();
    Ar.WriteBytes(&self.0[..Size])
}

} // impl FShaderMapHash

/*
================
FIoChunkHash
================
*/

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FIoChunkHash([u8; 20]);

impl FIoChunkHash
{

pub fn HashSlice(Data: &[u8]) -> Self
{
    let Hash = blake3::hash(Data);
    Self(Hash.as_bytes()[..20].try_into().unwrap())
}

pub fn AsBytes(&self) -> &[u8; 20]
{
    &self.0
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    Ok(Self(Ar.ReadFixedBytes::<20>()?))
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteBytes(&self.0)
}

} // impl FIoChunkHash

impl Debug for FIoChunkHash
{

fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result
{
    write!(f, "FIoChunkHash[{}]", self.0.encode_hex::<String>())
}

} // impl Debug for FIoChunkHash

/*
================
FPackageId
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FPackageId(u64);

impl FPackageId
{

pub fn FromName(Name: &str) -> Self
{
    Self(CityHashUtf16IgnoreAsciiCase(Name))
}
    
pub fn Raw(&self) -> u64
{
    self.0
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let PackageId = Ar.ReadU64()?;
    Ok(Self(PackageId))
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU64(self.0)
}

fn FromRaw(Raw: u64) -> Self
{
    Self(Raw)
}

} // impl FPackageId

/*
================
FIoContainerId
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FIoContainerId(u64);

impl FIoContainerId
{

pub fn FromName(Name: &str) -> Self
{
    Self(CityHashUtf16IgnoreAsciiCase(Name))
}

pub fn FromRaw(Raw: u64) -> Self
{
    Self(Raw)
}

pub fn Raw(&self) -> u64
{
    self.0
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let IoContainerId = Ar.ReadU64()?;
    Ok(Self(IoContainerId))
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU64(self.0)
}

} // impl FIoContainerId

/*
================
FIoChunkId
================
*/

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FIoChunkId
{
    Id: [u8; 12],
}

impl FIoChunkId
{

pub const SCRIPT_OBJECTS: Self = Self::New(0, 0, EIoChunkType::ScriptObjects);

pub const fn New(ChunkId: u64, ChunkIndex: u16, ChunkType: EIoChunkType) -> Self
{
    let IdBytes = ChunkId.to_le_bytes();
    let IndexBytes = ChunkIndex.to_le_bytes();

    let Id =
        [
            IdBytes[0], IdBytes[1], IdBytes[2], IdBytes[3], IdBytes[4], IdBytes[5], IdBytes[6], IdBytes[7],
            IndexBytes[0], IndexBytes[1],
            0,
            ChunkType as u8,
        ];

    Self { Id }
}

pub fn ChunkType(&self) -> EIoChunkType
{
    // Safe to unwrap because construction ensures that self.Id[11] is valid
    EIoChunkType::FromU8(self.Id[11]).unwrap()
}

pub fn PackageId(&self) -> FPackageId
{
    FPackageId::FromRaw(self.ChunkId())
}

pub fn FromPackageId(PackageId: FPackageId, ChunkIndex: u16, ChunkType: EIoChunkType) -> Self
{
    Self::New(PackageId.Raw(), ChunkIndex, ChunkType)
}

pub fn FromContainerId(ContainerId: FIoContainerId) -> Self
{
    let ChunkIndex = 0;
    Self::New(ContainerId.Raw(), ChunkIndex, EIoChunkType::ContainerHeader)
}

pub fn FromHexString(HexString: &str) -> Result<Self>
{
    let mut Id = [0u8; 12];
    hex::decode_to_slice(HexString, &mut Id)
        .with_context(|| format!("invalid hex ChunkId '{HexString}' (expected 24 hex digits without leading '0x')"))?;

    Self::FromBytes(Id)
}

pub fn ToHexString(&self) -> String
{
    hex::encode(self.Id)
}

fn ChunkId(&self) -> u64
{
    let mut ChunkIdBytes = [0u8; 8];
    ChunkIdBytes.copy_from_slice(&self.Id[0..8]);
    u64::from_le_bytes(ChunkIdBytes)
}

fn FromBytes(Bytes: [u8; 12]) -> Result<Self>
{
    // Verify that the chunk type is valid
    EIoChunkType::FromU8(Bytes[11])?;

    Ok(Self { Id: Bytes })
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let Id = Ar.ReadFixedBytes::<12>()?;
    Self::FromBytes(Id)
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteBytes(&self.Id)
}

} // impl FIoChunkId

impl Debug for FIoChunkId
{

fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result
{
    write!(f, "{}", self.ToHexString())
}

} // impl Debug for FIoChunkId

/*
================
EIoChunkType
================
*/

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EIoChunkType
{
    Invalid              = 0,
    ExportBundleData     = 1,
    BulkData             = 2,
    OptionalBulkData     = 3,
    MemoryMappedBulkData = 4,
    ScriptObjects        = 5,
    ContainerHeader      = 6,
    ExternalFile         = 7,
    ShaderCodeLibrary    = 8,
    ShaderCode           = 9,
    PackageStoreEntry    = 10,
    DerivedData          = 11,
    EditorDerivedData    = 12,
    PackageResource      = 13,
}

impl EIoChunkType
{

fn FromU8(Value: u8) -> Result<Self>
{
    use EIoChunkType::*;

    match Value
    {
        0  => Ok(Invalid),
        1  => Ok(ExportBundleData),
        2  => Ok(BulkData),
        3  => Ok(OptionalBulkData),
        4  => Ok(MemoryMappedBulkData),
        5  => Ok(ScriptObjects),
        6  => Ok(ContainerHeader),
        7  => Ok(ExternalFile),
        8  => Ok(ShaderCodeLibrary),
        9  => Ok(ShaderCode),
        10 => Ok(PackageStoreEntry),
        11 => Ok(DerivedData),
        12 => Ok(EditorDerivedData),
        13 => Ok(PackageResource),
        _ => bail!("Unsupported EIoChunkType value: {}", Value)
    }
}

pub fn ToString(&self) -> &'static str
{
    match self
    {
        EIoChunkType::Invalid              => "Invalid",
        EIoChunkType::ExportBundleData     => "ExportBundleData",
        EIoChunkType::BulkData             => "BulkData",
        EIoChunkType::OptionalBulkData     => "OptionalBulkData",
        EIoChunkType::MemoryMappedBulkData => "MemoryMappedBulkData",
        EIoChunkType::ScriptObjects        => "ScriptObjects",
        EIoChunkType::ContainerHeader      => "ContainerHeader",
        EIoChunkType::ExternalFile         => "ExternalFile",
        EIoChunkType::ShaderCodeLibrary    => "ShaderCodeLibrary",
        EIoChunkType::ShaderCode           => "ShaderCode",
        EIoChunkType::PackageStoreEntry    => "PackageStoreEntry",
        EIoChunkType::DerivedData          => "DerivedData",
        EIoChunkType::EditorDerivedData    => "EditorDerivedData",
        EIoChunkType::PackageResource      => "PackageResource",
    }
}

} // impl EIoChunkType

/*
================
FPackageIndex
================
*/

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Default)]
pub enum FPackageIndex
{
    #[default]
    Null,
    Import(u32),
    Export(u32),
}

impl FPackageIndex
{
    
pub const SIZE: usize = 4; // Serialized as a single i32

pub fn IsNull(&self) -> bool
{
    matches!(self, FPackageIndex::Null)
}

pub fn ToRaw(&self) -> i32
{
    match self
    {
        FPackageIndex::Null => 0,
        FPackageIndex::Import(Index) => -(*Index as i32) - 1,
        FPackageIndex::Export(Index) => *Index as i32 + 1,
    }
}

fn FromRaw(Value: i32) -> Self
{
    match Value.cmp(&0)
    {
        Ordering::Equal => FPackageIndex::Null,
        Ordering::Less => FPackageIndex::Import((-Value - 1) as u32),
        Ordering::Greater => FPackageIndex::Export((Value - 1) as u32),
    }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let PackageIndex = Ar.ReadI32()?;
    Ok(FPackageIndex::FromRaw(PackageIndex))
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    let PackageIndex = self.ToRaw();
    Ar.WriteI32(PackageIndex)
}

} // impl FPackageIndex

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
#[case("", 0x9AE16A3B2F90404F)]
#[case("/Game/Props/Barrel", 0xFC0E239887BEC96A)]
#[case("/game/props/barrel", 0xFC0E239887BEC96A)]
#[case("/Engine/EngineResources/DefaultTexture", 0x8B94C079CF53AF6B)]
#[case("MyMod_P", 0x92428CC87D5B5F26)]
#[case("pakchunk0-Windows", 0x81E4DD3D9595E447)]
#[case("GARCON", 0xFA4E312373A1B640)]
#[case("GARçON", 0xFE9B466F3D199AAE)]
#[case("garçon", 0xFE9B466F3D199AAE)]
#[case("GRUN", 0x9C8F23CDAFE67C3C)]
#[case("GRÜN", 0xE296DFA681EEA725)]
#[case("grÜn", 0xE296DFA681EEA725)]
fn TestFPackageIdFromName(#[case] Name: &str, #[case] ExpectedHash: u64)
{
    assert_eq!(FPackageId::FromName(Name), FPackageId(ExpectedHash));
}

#[test]
fn TestHashPackageNameLong()
{
    let LongName = "A".repeat(1000);
    assert_eq!(FPackageId::FromName(&LongName), FPackageId(0xFE82776341E43818));
}

} // mod Tests
