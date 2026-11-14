use std::collections::HashMap;
use std::io::{Read, Seek, Write};
use anyhow::{bail, Result};
use crate::io::{BinaryReader, BinaryWriter};
use crate::common::{EMappedNameType, FMappedName, FNameMap};
use crate::common::hashing::CityHashUtf16WithAsciiMapper;

/*
================
ZenScriptObjects
================
*/

#[derive(Debug, Clone)]
pub struct ZenScriptObjects
{
    pub GlobalNameMap: FNameMap,
    pub ScriptObjects: Vec<FScriptObjectEntry>,
    pub ScriptObjectLookup: HashMap<FPackageObjectIndex, FScriptObjectEntry>,
}

impl ZenScriptObjects
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let GlobalNameMap = FNameMap::Read(Ar, EMappedNameType::Global)?;
    let ScriptObjects = Ar.ReadTArray(FScriptObjectEntry::Read)?;

    let ScriptObjectLookup = ScriptObjects
        .iter()
        .map(|ScriptObject| (ScriptObject.GlobalIndex, ScriptObject.clone()))
        .collect();

    Ok(Self { GlobalNameMap, ScriptObjects, ScriptObjectLookup })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    self.GlobalNameMap.Write(Ar)?;
    Ar.WriteTArray(&self.ScriptObjects, FScriptObjectEntry::Write)?;

    Ok(())
}

} // impl ZenScriptObjects

/*
================
FScriptObjectEntry
================
*/

#[derive(Debug, Clone)]
pub struct FScriptObjectEntry
{
    pub ObjectName: FMappedName,
    pub GlobalIndex: FPackageObjectIndex,
    pub OuterIndex: FPackageObjectIndex,
    pub CdoClassIndex: FPackageObjectIndex,
}

impl FScriptObjectEntry
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let ObjectName = FMappedName::Read(Ar)?;
    let GlobalIndex = FPackageObjectIndex::Read(Ar)?;
    let OuterIndex = FPackageObjectIndex::Read(Ar)?;
    let CdoClassIndex = FPackageObjectIndex::Read(Ar)?;

    Ok(Self { ObjectName, GlobalIndex, OuterIndex, CdoClassIndex })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    self.ObjectName.Write(Ar)?;
    self.GlobalIndex.Write(Ar)?;
    self.OuterIndex.Write(Ar)?;
    self.CdoClassIndex.Write(Ar)?;

    Ok(())
}

} // impl FScriptObjectEntry

/*
================
FPackageObjectIndex
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FPackageObjectIndex
{
    Export(u32),
    ScriptImport(u64),
    PackageImport(FPackageImportReference),
    #[default]
    Null,
}

impl FPackageObjectIndex
{

pub const SIZE: usize = 8;

const INDEX_BITS: u64 = 62;
const INDEX_MASK: u64 = (1 << Self::INDEX_BITS) - 1;
const TYPE_SHIFT: u64 = Self::INDEX_BITS;
const INVALID_ID: u64 = !0;

pub fn NewExport(ExportIndex: u32) -> Self
{
    Self::Export(ExportIndex)
}

pub fn NewScriptImport(Hash: u64) -> Self
{
    assert!(Hash <= Self::INDEX_MASK, "Hash {Hash} exceeds 62-bit maximum ({})", Self::INDEX_MASK);
    Self::ScriptImport(Hash)
}

pub fn NewPackageImport(ImportedPackageIndex: u32, ImportedPublicExportHashIndex: u32) -> Self
{
    let ImportRef = FPackageImportReference::New(ImportedPackageIndex, ImportedPublicExportHashIndex);
    Self::PackageImport(ImportRef)
}

pub fn NewNull() -> Self
{
    Self::Null
}

pub fn FromObjectPath(ObjectPath: &str) -> Self
{
    let Hash = CityHashUtf16WithAsciiMapper(ObjectPath, |Byte| match Byte
    {
        b':' | b'.' => b'/',
        _ => Byte.to_ascii_lowercase(),
    });

    Self::NewScriptImport(Hash & Self::INDEX_MASK)
}

pub fn FromVersePath(VersePath: &str) -> Self
{
    let Hash: u64 = cityhasher::hash(VersePath.as_bytes());
    Self::NewScriptImport(Hash & Self::INDEX_MASK)
}

pub fn IsNull(&self) -> bool
{
    matches!(self, Self::Null)
}

pub fn FromRaw(TypeAndIndex: u64) -> Result<Self>
{
    let Type = EPackageObjectIndexType::FromU8((TypeAndIndex >> Self::TYPE_SHIFT) as u8)?;
    let Index = TypeAndIndex & Self::INDEX_MASK;

    match Type
    {
        EPackageObjectIndexType::Export =>
        {
            if let Ok(ExportIndex) = u32::try_from(Index)
            {
                Ok(Self::Export(ExportIndex))
            }
            else
            {
                bail!("Export index 0x{Index:X} exceeds u32::MAX");
            }
        }
        EPackageObjectIndexType::ScriptImport =>
        {
            Ok(Self::ScriptImport(Index))
        }
        EPackageObjectIndexType::PackageImport =>
        {
            let ImportedPackageIndex = (Index >> 32) as u32;
            let ImportedPublicExportHashIndex = Index as u32;
            let ImportRef = FPackageImportReference::New(ImportedPackageIndex, ImportedPublicExportHashIndex);
            Ok(Self::PackageImport(ImportRef))
        }
        EPackageObjectIndexType::Null =>
        {
            if TypeAndIndex == Self::INVALID_ID
            {
                Ok(Self::Null)
            }
            else
            {
                bail!("Invalid Null FPackageObjectIndex index value: 0x{TypeAndIndex:X}");
            }
        }
    }
}

pub fn ToRaw(&self) -> u64
{
    match *self
    {
        FPackageObjectIndex::Export(ExportIndex) =>
        {
            ((EPackageObjectIndexType::Export as u64) << Self::TYPE_SHIFT) | (ExportIndex as u64)
        }
        FPackageObjectIndex::ScriptImport(Hash) =>
        {
            ((EPackageObjectIndexType::ScriptImport as u64) << Self::TYPE_SHIFT) | Hash
        }
        FPackageObjectIndex::PackageImport(ImportRef) =>
        {
            let Index =
                ((ImportRef.ImportedPackageIndex as u64) << 32) | (ImportRef.ImportedPublicExportHashIndex as u64);
            ((EPackageObjectIndexType::PackageImport as u64) << Self::TYPE_SHIFT) | Index
        }
        FPackageObjectIndex::Null =>
        {
            Self::INVALID_ID
        }
    }
}

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let TypeAndIndex = Ar.ReadU64()?;
    Self::FromRaw(TypeAndIndex)
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    let TypeAndIndex = self.ToRaw();
    Ar.WriteU64(TypeAndIndex)?;
    Ok(())
}

} // impl FPackageObjectIndex

/*
================
FPackageImportReference
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FPackageImportReference
{
    ImportedPackageIndex: u32,
    ImportedPublicExportHashIndex: u32,
}

impl FPackageImportReference
{

const PACKAGE_INDEX_BITS: u32 = 30;
const PACKAGE_INDEX_MAX: u32 = (1 << Self::PACKAGE_INDEX_BITS) - 1;

pub fn New(ImportedPackageIndex: u32, ImportedPublicExportHashIndex: u32) -> Self
{
    assert!(
        ImportedPackageIndex <= Self::PACKAGE_INDEX_MAX,
        "ImportedPackageIndex {ImportedPackageIndex} exceeds 30-bit maximum ({})",
        Self::PACKAGE_INDEX_MAX
    );

    Self { ImportedPackageIndex, ImportedPublicExportHashIndex }
}

pub fn ImportedPackageIndex(&self) -> u32
{
    self.ImportedPackageIndex
}

pub fn ImportedPublicExportHashIndex(&self) -> u32
{
    self.ImportedPublicExportHashIndex
}

} // impl FPackageImportReference

/*
================
EPackageObjectIndexType
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum EPackageObjectIndexType
{
    Export        = 0,
    ScriptImport  = 1,
    PackageImport = 2,
    Null          = 3,
}

impl EPackageObjectIndexType
{

pub fn FromU8(Value: u8) -> Result<Self>
{
    use EPackageObjectIndexType::*;

    match Value
    {
        0 => Ok(Export),
        1 => Ok(ScriptImport),
        2 => Ok(PackageImport),
        3 => Ok(Null),
        _ => bail!("Unsupported EPackageObjectIndexType value: {}", Value)
    }
}

} // impl EPackageObjectIndexType

/*
================
Tests
================
*/

#[cfg(test)]
mod Tests
{

use std::fs;
use std::fs::File;
use std::io::{BufReader, Cursor};
use rstest::rstest;
use crate::io::BinaryReader;
use super::*;

#[test]
fn TestCanReadScriptObjectsUE5_3() -> Result<()>
{
    let File = File::open("tests/UE5_3/ScriptObjects.bin")?;
    let mut Reader = BinaryReader::New(BufReader::new(File))?;
    let ScriptObjects = ZenScriptObjects::Read(&mut Reader)?;
    assert_eq!(ScriptObjects.ScriptObjects.len(), 30_977);

    Ok(())
}

#[rstest]
#[case("tests/UE5_2/ScriptObjects.bin")]
#[case("tests/UE5_3/ScriptObjects.bin")]
#[case("tests/UE5_4/ScriptObjects.bin")]
#[case("tests/UE5_5/ScriptObjects.bin")]
#[case("tests/UE5_6/ScriptObjects.bin")]
#[case("tests/UE5_7/ScriptObjects.bin")]
fn TestScriptObjectsRoundTrip(#[case] ScriptObjectsPath: &str) -> Result<()>
{
    let OriginalBytes = fs::read(ScriptObjectsPath)?;
    let mut Reader = BinaryReader::New(Cursor::new(&OriginalBytes))?;
    let ScriptObjects = ZenScriptObjects::Read(&mut Reader)?;

    let mut NewBytes = Vec::new();
    let mut BinaryWriter = BinaryWriter::New(Cursor::new(&mut NewBytes));
    ScriptObjects.Write(&mut BinaryWriter)?;

    assert_eq!(OriginalBytes, NewBytes);

    Ok(())
}

#[test]
fn TestFPackageObjectIndexRoundTripExport() -> Result<()>
{
    let PackageObjectIndex = FPackageObjectIndex::NewExport(123);
    assert_eq!(PackageObjectIndex, FPackageObjectIndex::FromRaw(PackageObjectIndex.ToRaw())?);
    Ok(())
}

#[test]
fn TestFPackageObjectIndexRoundTripScriptImport() -> Result<()>
{
    let PackageObjectIndex = FPackageObjectIndex::NewScriptImport(123);
    assert_eq!(PackageObjectIndex, FPackageObjectIndex::FromRaw(PackageObjectIndex.ToRaw())?);
    Ok(())
}

#[test]
fn TestFPackageObjectIndexRoundTripPackageImport() -> Result<()>
{
    let PackageObjectIndex = FPackageObjectIndex::NewPackageImport(123, 456);
    assert_eq!(PackageObjectIndex, FPackageObjectIndex::FromRaw(PackageObjectIndex.ToRaw())?);
    Ok(())
}

#[test]
fn TestFPackageObjectIndexRoundTripNull() -> Result<()>
{
    let PackageObjectIndex = FPackageObjectIndex::NewNull();
    assert_eq!(PackageObjectIndex, FPackageObjectIndex::FromRaw(PackageObjectIndex.ToRaw())?);
    Ok(())
}

} // mod Tests
