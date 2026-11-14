use std::io::{Read, Seek, Write};
use anyhow::{bail, Result};
use crate::io::{BinaryReader, BinaryWriter};
use crate::types::hashing::CityHashUtf16WithAsciiMapper;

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

pub fn Null() -> Self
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
    pub ImportedPackageIndex: u32,
    pub ImportedPublicExportHashIndex: u32,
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
