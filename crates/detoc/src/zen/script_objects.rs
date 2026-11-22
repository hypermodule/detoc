use std::borrow::Cow;
use std::collections::HashMap;
use anyhow::{bail, Result, Context, ensure};
use crate::io::{BinaryReader, BinaryWriter};
use crate::common::{EMappedNameType, FMappedName, FNameMap};
use crate::common::hashing::CityHashUtf16WithAsciiMapper;

/*
================
FScriptObjectStore
================
*/

#[derive(Debug, Clone)]
pub struct FScriptObjectStore
{
    GlobalNameMap: FNameMap,
    Entries: Vec<FScriptObjectEntry>,
    Lookup: HashMap<FPackageObjectIndex, usize>,
}

impl FScriptObjectStore
{

pub fn Entries(&self) -> &[FScriptObjectEntry]
{
    &self.Entries
}

pub fn Find(&self, Index: FPackageObjectIndex) -> Option<&FScriptObjectEntry>
{
    self.Lookup.get(&Index).map(|&Index| &self.Entries[Index])
}

pub fn ResolveName(&self, Name: FMappedName) -> Cow<'_, str>
{
    self.GlobalNameMap.Resolve(Name)
}

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    let GlobalNameMap = FNameMap::Read(Ar, EMappedNameType::Global)?;
    let Entries = Ar.ReadTArray(FScriptObjectEntry::Read)?;

    let Lookup = Entries
        .iter()
        .enumerate()
        .map(|(Index, ScriptObject)| (ScriptObject.GlobalIndex, Index))
        .collect();

    Ok(Self { GlobalNameMap, Entries, Lookup })
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
{
    self.GlobalNameMap.Write(Ar)?;
    Ar.WriteTArray(&self.Entries, FScriptObjectEntry::Write)?;

    Ok(())
}

} // impl FScriptObjectStore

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

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    let ObjectName = FMappedName::Read(Ar)?;
    let GlobalIndex = FPackageObjectIndex::Read(Ar)?;
    let OuterIndex = FPackageObjectIndex::Read(Ar)?;
    let CdoClassIndex = FPackageObjectIndex::Read(Ar)?;

    Ok(Self { ObjectName, GlobalIndex, OuterIndex, CdoClassIndex })
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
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
            let ExportIndex = u32::try_from(Index)
                .with_context(|| format!("Export index 0x{Index:X} exceeds u32::MAX"))?;

            Ok(Self::Export(ExportIndex))
        }
        EPackageObjectIndexType::ScriptImport =>
        {
            Ok(Self::ScriptImport(Index))
        }
        EPackageObjectIndexType::PackageImport =>
        {
            Ok(Self::PackageImport(FPackageImportReference::Unpack(Index)))
        }
        EPackageObjectIndexType::Null =>
        {
            ensure!(TypeAndIndex == Self::INVALID_ID, "Invalid Null FPackageObjectIndex value: 0x{TypeAndIndex:X}");
            Ok(Self::Null)
        }
    }
}

pub fn ToRaw(&self) -> u64
{
    fn Pack(Type: EPackageObjectIndexType, Index: u64) -> u64
    {
        ((Type as u64) << FPackageObjectIndex::TYPE_SHIFT) | Index
    }

    match *self
    {
        FPackageObjectIndex::Export(ExportIndex) => Pack(EPackageObjectIndexType::Export, ExportIndex as u64),
        FPackageObjectIndex::ScriptImport(Hash) => Pack(EPackageObjectIndexType::ScriptImport, Hash),
        FPackageObjectIndex::PackageImport(ImportRef) => Pack(EPackageObjectIndexType::PackageImport, ImportRef.Pack()),
        FPackageObjectIndex::Null => Self::INVALID_ID,
    }
}

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    let TypeAndIndex = Ar.ReadU64()?;
    Self::FromRaw(TypeAndIndex)
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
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

pub fn Pack(&self) -> u64
{
    ((self.ImportedPackageIndex as u64) << 32) | (self.ImportedPublicExportHashIndex as u64)
}

pub fn Unpack(Value: u64) -> Self
{
    Self::New((Value >> 32) as u32, Value as u32)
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
use rstest::rstest;
use crate::io::BinaryReader;
use super::*;

#[test]
fn TestCanReadScriptObjectsUE5_3() -> Result<()>
{
    let Bytes = fs::read("tests/UE5_3/ScriptObjects.bin")?;
    let mut Reader = BinaryReader::New(&Bytes);
    let ScriptObjects = FScriptObjectStore::Read(&mut Reader)?;
    assert_eq!(ScriptObjects.Entries.len(), 30_977);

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
    let mut Reader = BinaryReader::New(&OriginalBytes);
    let ScriptObjects = FScriptObjectStore::Read(&mut Reader)?;

    let mut BinaryWriter = BinaryWriter::New();
    ScriptObjects.Write(&mut BinaryWriter)?;
    let NewBytes = BinaryWriter.IntoBytes();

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
