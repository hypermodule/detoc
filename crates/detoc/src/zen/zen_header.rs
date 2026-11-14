use std::io::{Read, Seek, Write};
use anyhow::{bail, Result};
use crate::common::{EIoContainerHeaderVersion, EZenPackageVersion, FCustomVersion, FMappedName};
use crate::common::{FNameMap, FPackageFileVersion, FPackageId, FPackageIndex, FSHAHash};
use crate::io::{BinaryReader, BinaryWriter};
use crate::zen::FPackageObjectIndex;

/*
================
FZenPackageHeader
================
*/

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FZenPackageHeader
{
    pub Summary: FZenPackageSummary,
    pub VersioningInfo: FZenPackageVersioningInfo,
    pub NameMap: FNameMap,
    pub BulkData: Vec<FBulkDataMapEntry>,
    pub ImportedPublicExportHashes: Vec<u64>,
    pub ImportMap: Vec<FPackageObjectIndex>,
    pub ExportMap: Vec<FExportMapEntry>,
    pub ExportBundleHeaders: Vec<FExportBundleHeader>,
    pub ExportBundleEntries: Vec<FExportBundleEntry>,
    pub DependencyBundleHeaders: Vec<FDependencyBundleHeader>,
    pub DependencyBundleEntries: Vec<FDependencyBundleEntry>,
    pub ImportedPackageNames: Vec<String>,
    pub ImportedPackages: Vec<FPackageId>,
    pub ShaderMapHashes: Vec<FSHAHash>,
    pub IsUnversioned: bool,
    pub InternalDependencyArcs: Vec<FInternalDependencyArc>,
    pub ExternalPackageDependencies: Vec<ExternalPackageDependency>,
    pub ContainerHeaderVersion: EIoContainerHeaderVersion,
    // Left out: CellImportMap and CellExportMap
}

impl FZenPackageHeader
{

// TODO

} // impl FZenPackageHeader

/*
================
FZenPackageSummary
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct FZenPackageSummary
{
    pub HasVersioningInfo: u32,
    pub HeaderSize: u32,
    pub Name: FMappedName,
    pub PackageFlags: u32,
    pub CookedHeaderSize: u32,
    pub ImportedPublicExportHashesOffset: i32,
    pub ImportMapOffset: i32,
    pub ExportMapOffset: i32,
    pub ExportBundleEntriesOffset: i32,
    pub GraphDataOffset: i32,
    pub DependencyBundleHeadersOffset: i32,
    pub DependencyBundleEntriesOffset: i32,
    pub ImportedPackageNamesOffset: i32,
}

impl FZenPackageSummary
{

// TODO

} // impl FZenPackageSummary

/*
================
ExternalPackageDependency
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExternalPackageDependency
{
    pub FromPackageId: FPackageId,
    pub ExternalDependencyArcs: Vec<FExternalDependencyArc>,
}

impl ExternalPackageDependency
{

pub fn New(FromPackageId: FPackageId, ExternalDependencyArcs: Vec<FExternalDependencyArc>) -> Self
{
    Self { FromPackageId, ExternalDependencyArcs }
}

} // impl ExternalPackageDependency

/*
================
FZenPackageVersioningInfo
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FZenPackageVersioningInfo
{
    pub ZenVersion: EZenPackageVersion,
    pub PackageFileVersion: FPackageFileVersion,
    pub LicenseeVersion: i32,
    pub CustomVersions: Vec<FCustomVersion>,
}

impl FZenPackageVersioningInfo
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let ZenVersion = EZenPackageVersion::Read(Ar)?;
    let PackageFileVersion = FPackageFileVersion::Read(Ar)?;
    let LicenseeVersion = Ar.ReadI32()?;
    let CustomVersions = Ar.ReadTArray(FCustomVersion::Read)?;

    Ok(Self { ZenVersion, PackageFileVersion, LicenseeVersion, CustomVersions })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    self.ZenVersion.Write(Ar)?;
    self.PackageFileVersion.Write(Ar)?;
    Ar.WriteI32(self.LicenseeVersion)?;
    Ar.WriteTArray(&self.CustomVersions, FCustomVersion::Write)
}

} // impl FZenPackageVersioningInfo

/*
================
FBulkDataMapEntry
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct FBulkDataMapEntry
{
    pub SerialOffset: i64,
    pub DuplicateSerialOffset: i64,
    pub SerialSize: i64,
    pub Flags: u32,
    pub CookedIndex: u8,
    pub Padding: [u8; 3],
}

impl FBulkDataMapEntry
{

pub const SIZE: usize = 32;

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let SerialOffset = Ar.ReadI64()?;
    let DuplicateSerialOffset = Ar.ReadI64()?;
    let SerialSize = Ar.ReadI64()?;
    let Flags = Ar.ReadU32()?;
    let CookedIndex = Ar.ReadU8()?;
    let Padding = Ar.ReadFixedBytes::<3>()?;

    Ok(Self
    {
        SerialOffset,
        DuplicateSerialOffset,
        SerialSize,
        Flags,
        CookedIndex,
        Padding
    })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteI64(self.SerialOffset)?;
    Ar.WriteI64(self.DuplicateSerialOffset)?;
    Ar.WriteI64(self.SerialSize)?;
    Ar.WriteU32(self.Flags)?;
    Ar.WriteU8(self.CookedIndex)?;
    Ar.WriteBytes(&self.Padding)
}

} // impl FBulkDataMapEntry

/*
================
FExportMapEntry
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FExportMapEntry
{
    pub CookedSerialOffset: u64,
    pub CookedSerialSize: u64,
    pub ObjectName: FMappedName,
    pub OuterIndex: FPackageObjectIndex,
    pub ClassIndex: FPackageObjectIndex,
    pub SuperIndex: FPackageObjectIndex,
    pub TemplateIndex: FPackageObjectIndex,
    pub PublicExportHash: u64,
    pub ObjectFlags: u32,
    pub FilterFlags: EExportFilterFlags,
    pub Padding: [u8; 3],
}

impl FExportMapEntry
{

pub const SIZE: usize = 8 + 8 + FMappedName::SIZE + FPackageObjectIndex::SIZE * 4 + 8 + 4 + 1 + 3;

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let CookedSerialOffset = Ar.ReadU64()?;
    let CookedSerialSize = Ar.ReadU64()?;
    let ObjectName = FMappedName::Read(Ar)?;
    let OuterIndex = FPackageObjectIndex::Read(Ar)?;
    let ClassIndex = FPackageObjectIndex::Read(Ar)?;
    let SuperIndex = FPackageObjectIndex::Read(Ar)?;
    let TemplateIndex = FPackageObjectIndex::Read(Ar)?;
    let PublicExportHash = Ar.ReadU64()?;
    let ObjectFlags = Ar.ReadU32()?;
    let FilterFlags = EExportFilterFlags::Read(Ar)?;
    let Padding = Ar.ReadFixedBytes::<3>()?;

    Ok(Self
    {
        CookedSerialOffset,
        CookedSerialSize,
        ObjectName,
        OuterIndex,
        ClassIndex,
        SuperIndex,
        TemplateIndex,
        PublicExportHash,
        ObjectFlags,
        FilterFlags,
        Padding,
    })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU64(self.CookedSerialOffset)?;
    Ar.WriteU64(self.CookedSerialSize)?;
    self.ObjectName.Write(Ar)?;
    self.OuterIndex.Write(Ar)?;
    self.ClassIndex.Write(Ar)?;
    self.SuperIndex.Write(Ar)?;
    self.TemplateIndex.Write(Ar)?;
    Ar.WriteU64(self.PublicExportHash)?;
    Ar.WriteU32(self.ObjectFlags)?;
    self.FilterFlags.Write(Ar)?;
    Ar.WriteBytes(&self.Padding)
}

} // impl FExportMapEntry

/*
================
EExportFilterFlags
================
*/

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EExportFilterFlags
{
    None         = 0,
    NotForClient = 1,
    NotForServer = 2,
}

impl EExportFilterFlags
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    match Ar.ReadU8()?
    {
        0 => Ok(EExportFilterFlags::None),
        1 => Ok(EExportFilterFlags::NotForClient),
        2 => Ok(EExportFilterFlags::NotForServer),
        Unknown => bail!("Unsupported EExportFilterFlags value: {}", Unknown),
    }
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU8(*self as u8)
}

} // impl EExportFilterFlags

/*
================
FExportBundleEntry
================
*/

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct FExportBundleEntry
{
    pub LocalExportIndex: u32,
    pub CommandType: EExportCommandType,
}

impl FExportBundleEntry
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let LocalExportIndex = Ar.ReadU32()?;
    let CommandType = EExportCommandType::Read(Ar)?;

    Ok(Self { LocalExportIndex, CommandType })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU32(self.LocalExportIndex)?;
    self.CommandType.Write(Ar)
}

} // impl FExportBundleEntry

/*
================
EExportCommandType
================
*/

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum EExportCommandType
{
    #[default]
    Create    = 0,
    Serialize = 1,
    Count     = 2,
}

impl EExportCommandType
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    match Ar.ReadU32()?
    {
        0 => Ok(EExportCommandType::Create),
        1 => Ok(EExportCommandType::Serialize),
        2 => Ok(EExportCommandType::Count),
        Unknown => bail!("Unknown EExportCommandType value: {}", Unknown),
    }
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU32(*self as u32)
}

} // impl EExportCommandType

/*
================
FDependencyBundleHeader
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct FDependencyBundleHeader
{
    pub FirstEntryIndex: i32,
    pub CreateBeforeCreateDependencies: u32,
    pub SerializeBeforeCreateDependencies: u32,
    pub CreateBeforeSerializeDependencies: u32,
    pub SerializeBeforeSerializeDependencies: u32,
}

impl FDependencyBundleHeader
{

pub const SIZE: u32 = 20;

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let FirstEntryIndex = Ar.ReadI32()?;
    let CreateBeforeCreateDependencies = Ar.ReadU32()?;
    let SerializeBeforeCreateDependencies = Ar.ReadU32()?;
    let CreateBeforeSerializeDependencies = Ar.ReadU32()?;
    let SerializeBeforeSerializeDependencies = Ar.ReadU32()?;

    Ok(Self
    {
        FirstEntryIndex,
        CreateBeforeCreateDependencies,
        SerializeBeforeCreateDependencies,
        CreateBeforeSerializeDependencies,
        SerializeBeforeSerializeDependencies
    })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteI32(self.FirstEntryIndex)?;
    Ar.WriteU32(self.CreateBeforeCreateDependencies)?;
    Ar.WriteU32(self.SerializeBeforeCreateDependencies)?;
    Ar.WriteU32(self.CreateBeforeSerializeDependencies)?;
    Ar.WriteU32(self.SerializeBeforeSerializeDependencies)
}

} // impl FDependencyBundleHeader

/*
================
FDependencyBundleEntry
================
*/

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct FDependencyBundleEntry
{
    pub LocalImportOrExportIndex: FPackageIndex,
}

impl FDependencyBundleEntry
{

pub const SIZE: usize = FPackageIndex::SIZE;

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let LocalImportOrExportIndex = FPackageIndex::Read(Ar)?;
    Ok(Self { LocalImportOrExportIndex })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    self.LocalImportOrExportIndex.Write(Ar)
}

} // impl FDependencyBundleEntry

/*
================
FInternalDependencyArc
================
*/

#[derive(Debug, Copy, Clone, Default, Hash, PartialEq, Eq)]
pub struct FInternalDependencyArc
{
    pub FromExportBundleIndex: i32,
    pub ToExportBundleIndex: i32,
}

impl FInternalDependencyArc
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let FromExportBundleIndex = Ar.ReadI32()?;
    let ToExportBundleIndex = Ar.ReadI32()?;

    Ok(Self { FromExportBundleIndex, ToExportBundleIndex })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteI32(self.FromExportBundleIndex)?;
    Ar.WriteI32(self.ToExportBundleIndex)
}

} // impl FInternalDependencyArc

/*
================
FExternalDependencyArc
================
*/

#[derive(Debug, Copy, Clone, Hash, PartialEq, Eq)]
pub struct FExternalDependencyArc
{
    pub FromImportIndex: i32,
    pub FromCommandType: EExportCommandType,
    pub ToExportBundleIndex: i32,
}

impl FExternalDependencyArc
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let FromImportIndex = Ar.ReadI32()?;
    let FromCommandType = EExportCommandType::Read(Ar)?;
    let ToExportBundleIndex = Ar.ReadI32()?;

    Ok(Self { FromImportIndex, FromCommandType, ToExportBundleIndex })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteI32(self.FromImportIndex)?;
    self.FromCommandType.Write(Ar)?;
    Ar.WriteI32(self.ToExportBundleIndex)
}

} // impl FExternalDependencyArc

/*
================
FExportBundleHeader (UE 5.0 - 5.2)
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct FExportBundleHeader
{
    pub SerialOffset: u64,
    pub FirstEntryIndex: u32,
    pub EntryCount: u32,
}

impl FExportBundleHeader
{

pub const SIZE: usize = 8 + 4 + 4;

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let SerialOffset = Ar.ReadU64()?;
    let FirstEntryIndex = Ar.ReadU32()?;
    let EntryCount = Ar.ReadU32()?;

    Ok(Self { SerialOffset, FirstEntryIndex, EntryCount })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU64(self.SerialOffset)?;
    Ar.WriteU32(self.FirstEntryIndex)?;
    Ar.WriteU32(self.EntryCount)
}

} // impl FExportBundleHeader
