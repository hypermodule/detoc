use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{Debug, Formatter};
use anyhow::Result;
use crate::io::{FBinaryReader, FBinaryWriter};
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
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

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let ObjectName = FMappedName::Read(Ar)?;
    let GlobalIndex = FPackageObjectIndex::Read(Ar)?;
    let OuterIndex = FPackageObjectIndex::Read(Ar)?;
    let CdoClassIndex = FPackageObjectIndex::Read(Ar)?;

    Ok(Self { ObjectName, GlobalIndex, OuterIndex, CdoClassIndex })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FPackageObjectIndex(u64);

impl Default for FPackageObjectIndex
{

#[inline]
fn default() -> Self
{
    Self::NULL
}

} // impl Default for FPackageObjectIndex

impl FPackageObjectIndex
{

pub const SIZE: usize = 8;

const INDEX_BITS: u64 = 62;
const INDEX_MASK: u64 = (1 << Self::INDEX_BITS) - 1;
const TYPE_SHIFT: u64 = Self::INDEX_BITS;
const INVALID_ID: u64 = !0;

pub const NULL: Self = Self(Self::INVALID_ID);

#[inline]
pub const fn FromRaw(TypeAndId: u64) -> Self
{
    Self(TypeAndId)
}

#[inline]
pub const fn ToRaw(self) -> u64
{
    self.0
}

#[inline]
pub fn FromExport(Index: u32) -> Self
{
    Self(((EPackageObjectIndexType::Export as u64) << Self::TYPE_SHIFT) | (Index as u64))
}

#[inline]
pub fn FromScriptHash(Hash: u64) -> Self
{
    assert!(Hash <= Self::INDEX_MASK, "Hash 0x{Hash:016X} exceeds 62-bit maximum ({})", Self::INDEX_MASK);
    Self(((EPackageObjectIndexType::ScriptImport as u64) << Self::TYPE_SHIFT) | (Hash & Self::INDEX_MASK))
}

#[inline]
pub fn FromPackageImport(ImportRef: FPackageImportReference) -> Self
{
    Self(((EPackageObjectIndexType::PackageImport as u64) << Self::TYPE_SHIFT) | ImportRef.Pack())
}

pub fn FromObjectPath(ObjectPath: &str) -> Self
{
    let Hash = CityHashUtf16WithAsciiMapper(ObjectPath, |Byte| match Byte
    {
        b':' | b'.' => b'/',
        _ => Byte.to_ascii_lowercase(),
    });

    Self::FromScriptHash(Hash & Self::INDEX_MASK)
}

#[inline]
pub fn IsNull(self) -> bool
{
    self.0 == Self::INVALID_ID
}

#[inline]
pub fn IsExport(self) -> bool
{
    (self.0 >> Self::TYPE_SHIFT) == (EPackageObjectIndexType::Export as u64)
}

#[inline]
pub fn IsImport(self) -> bool
{
    self.IsScriptImport() || self.IsPackageImport()
}

#[inline]
pub fn IsScriptImport(self) -> bool
{
    (self.0 >> Self::TYPE_SHIFT) == (EPackageObjectIndexType::ScriptImport as u64)
}

#[inline]
pub fn IsPackageImport(self) -> bool
{
    (self.0 >> Self::TYPE_SHIFT) == (EPackageObjectIndexType::PackageImport as u64)
}

#[inline]
pub fn Value(self) -> u64
{
    self.0 & Self::INDEX_MASK
}

#[inline]
pub fn ToExport(self) -> Option<u32>
{
    self.IsExport().then_some(self.0 as u32)
}

#[inline]
pub fn ToPackageImportRef(self) -> Option<FPackageImportReference>
{
    if self.IsPackageImport()
    {
        Some(FPackageImportReference::Unpack(self.Value()))
    }
    else
    {
        None
    }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    Ok(Self(Ar.ReadU64()?))
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU64(self.0)
}

} // impl FPackageObjectIndex

impl Debug for FPackageObjectIndex
{

fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result
{
    if self.IsNull()
    {
        write!(f, "Null")
    }
    else if let Some(Index) = self.ToExport()
    {
        write!(f, "Export({Index})")
    }
    else if self.IsScriptImport()
    {
        write!(f, "ScriptImport(0x{:016X})", self.Value())
    }
    else if let Some(ImportRef) = self.ToPackageImportRef()
    {
        write!(f, "PackageImport({ImportRef:?})")
    }
    else
    {
        write!(f, "Unknown(0x{:016X})", self.0)
    }
}

} // impl Debug for FPackageObjectIndex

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
    #[allow(dead_code)]
    Null          = 3,
}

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
use crate::io::FBinaryReader;
use super::*;

#[test]
fn TestCanReadScriptObjectsUE5_3() -> Result<()>
{
    let Bytes = fs::read("tests/UE5_3/ScriptObjects.bin")?;
    let mut Reader = FBinaryReader::New(&Bytes);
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
#[case("tests/UE5_8/ScriptObjects.bin")]
fn TestScriptObjectsRoundTrip(#[case] ScriptObjectsPath: &str) -> Result<()>
{
    let OriginalBytes = fs::read(ScriptObjectsPath)?;
    let mut Reader = FBinaryReader::New(&OriginalBytes);
    let ScriptObjects = FScriptObjectStore::Read(&mut Reader)?;

    let mut BinaryWriter = FBinaryWriter::New();
    ScriptObjects.Write(&mut BinaryWriter)?;
    let NewBytes = BinaryWriter.IntoBytes();

    assert_eq!(OriginalBytes, NewBytes);

    Ok(())
}

} // mod Tests
