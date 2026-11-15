use std::io::{Read, Seek, SeekFrom, Write};
use anyhow::{bail, Result, ensure};
use crate::common::{EIoContainerHeaderVersion, EMappedNameType, EUnrealEngineObjectUE5Version, EZenPackageVersion, FCustomVersion, FMappedName, SplitNameWithNumber};
use crate::common::{FNameMap, FPackageFileVersion, FPackageId, FPackageIndex, FSHAHash};
use crate::container::FFilePackageStoreEntry;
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
    pub bIsUnversioned: bool,
    pub InternalDependencyArcs: Vec<FInternalDependencyArc>,
    pub ExternalPackageDependencies: Vec<ExternalPackageDependency>,
    pub ContainerHeaderVersion: EIoContainerHeaderVersion,
    // Left out: CellImportMap and CellExportMap
}

impl FZenPackageHeader
{

pub fn Read<R: Read + Seek>(
    Ar: &mut BinaryReader<R>,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
    PackageFileVersion: FPackageFileVersion,
    StoreEntry: Option<FFilePackageStoreEntry>
) -> Result<Self>
{
    let PackageStartOffset = Ar.Position();

    let Summary = FZenPackageSummary::Read(Ar, ContainerHeaderVersion)?;

    let OptionalVersioningInfo: Option<FZenPackageVersioningInfo>;
    if Summary.bHasVersioningInfo
    {
        OptionalVersioningInfo = Some(FZenPackageVersioningInfo::Read(Ar)?);
    }
    else
    {
        OptionalVersioningInfo = None;
    }

    let CellImportMapOffset: i32;
    let _CellExportMapOffset: i32;
    if ContainerHeaderVersion >= EIoContainerHeaderVersion::SoftPackageReferencesOffset
    {
        CellImportMapOffset = Ar.ReadI32()?;
        _CellExportMapOffset = Ar.ReadI32()?;
    }
    else
    {
        CellImportMapOffset = Summary.ExportBundleEntriesOffset;
        _CellExportMapOffset = Summary.ExportBundleEntriesOffset;
    }

    let NameMap = FNameMap::Read(Ar, EMappedNameType::Package)?;

    let PackageFileVersion = OptionalVersioningInfo
        .as_ref()
        .map(|Info| Info.PackageFileVersion)
        .unwrap_or(PackageFileVersion);

    let bHasBulkData = PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::DataResources as i32;

    let bIsUnversioned = OptionalVersioningInfo.is_none();

    let VersioningInfo: FZenPackageVersioningInfo;
    if let Some(Info) = OptionalVersioningInfo
    {
        VersioningInfo = Info;
    }
    else
    {
        let ZenVersion = EZenPackageVersion::Infer(ContainerHeaderVersion, PackageFileVersion);
        VersioningInfo = FZenPackageVersioningInfo::New(ZenVersion, PackageFileVersion);
    };

    let BulkData: Vec<FBulkDataMapEntry>;
    if bHasBulkData
    {
        if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::PropertyTagCompleteTypeName as i32
        {
            let Padding = Ar.ReadU64()?;
            Ar.Seek(SeekFrom::Current(Padding.try_into()?))?;
        }

        let BulkDataMapSize = Ar.ReadI64()?;
        let BulkDataCount = usize::try_from(BulkDataMapSize)? / FBulkDataMapEntry::SIZE;
        BulkData = Ar.ReadArray(BulkDataCount, FBulkDataMapEntry::Read)?;
    }
    else
    {
        BulkData = vec![];
    }

    let ElemCount = |StartOffset: i32, EndOffset: i32, ElemSize: usize| -> Result<usize>
    {
        Ok(usize::try_from(EndOffset - StartOffset)? / ElemSize)
    };

    let AbsOffset = |Offset: i32| -> Result<u64>
    {
        Ok(PackageStartOffset + u64::try_from(Offset)?)
    };

    // ImportedPublicExportHashes
    let ImportedPublicExportHashesCount =
        ElemCount(Summary.ImportedPublicExportHashesOffset, Summary.ImportMapOffset, size_of::<u64>())?;
    let ImportedPublicExportHashesStartOffset = AbsOffset(Summary.ImportedPublicExportHashesOffset)?;
    Ar.Seek(SeekFrom::Start(ImportedPublicExportHashesStartOffset))?;
    let ImportedPublicExportHashes = Ar.ReadArray(ImportedPublicExportHashesCount, BinaryReader::ReadU64)?;

    // ImportMap
    let ImportMapCount = ElemCount(Summary.ImportMapOffset, Summary.ExportMapOffset, FPackageObjectIndex::SIZE)?;
    let ImportMapStartOffset = AbsOffset(Summary.ImportMapOffset)?;
    Ar.Seek(SeekFrom::Start(ImportMapStartOffset))?;
    let ImportMap = Ar.ReadArray(ImportMapCount, FPackageObjectIndex::Read)?;

    // ExportMap
    let ExportMapCount = ElemCount(Summary.ExportMapOffset, CellImportMapOffset, FExportMapEntry::SIZE)?;
    let ExportMapStartOffset = AbsOffset(Summary.ExportMapOffset)?;
    Ar.Seek(SeekFrom::Start(ExportMapStartOffset))?;
    let ExportMap = Ar.ReadArray(ExportMapCount, FExportMapEntry::Read)?;

    // Skipping cell maps here...

    let ExportBundleEntriesEndOffset = if Summary.DependencyBundleHeadersOffset > 0
    {
        Summary.DependencyBundleHeadersOffset
    }
    else
    {
        Summary.GraphDataOffset
    };

    // ExportBundleEntries
    let ExportBundleEntriesCount =
        ElemCount(Summary.ExportBundleEntriesOffset, ExportBundleEntriesEndOffset, FExportBundleEntry::SIZE)?;
    ensure!(ExportBundleEntriesCount == 2 * ExportMapCount, "Unexpected ExportBundleEntriesCount");
    let ExportBundleEntriesStartOffset = AbsOffset(Summary.ExportBundleEntriesOffset)?;
    Ar.Seek(SeekFrom::Start(ExportBundleEntriesStartOffset))?;
    let ExportBundleEntries = Ar.ReadArray(ExportBundleEntriesCount, FExportBundleEntry::Read)?;


    let mut DependencyBundleHeaders: Vec<FDependencyBundleHeader> = Vec::new();
    let mut DependencyBundleEntries: Vec<FDependencyBundleEntry> = Vec::new();

    let mut ExportBundleHeaders: Vec<FExportBundleHeader> = Vec::new();
    let mut InternalDependencyArcs: Vec<FInternalDependencyArc> = Vec::new();
    let mut ExternalPackageDependencies: Vec<ExternalPackageDependency> = Vec::new();

    if Summary.DependencyBundleHeadersOffset > 0 && Summary.DependencyBundleEntriesOffset > 0
    {
        let DependencyBundleHeadersCount = ElemCount(
            Summary.DependencyBundleHeadersOffset,
            Summary.DependencyBundleEntriesOffset,
            FDependencyBundleHeader::SIZE
        )?;
        ensure!(DependencyBundleHeadersCount == ExportMapCount, "Unexpected DependencyBundleHeadersCount");
        let DependencyBundleHeadersStartOffset = AbsOffset(Summary.DependencyBundleHeadersOffset)?;
        Ar.Seek(SeekFrom::Start(DependencyBundleHeadersStartOffset))?;
        DependencyBundleHeaders = Ar.ReadArray(DependencyBundleHeadersCount, FDependencyBundleHeader::Read)?;

        let DependencyBundleEntriesCount = ElemCount(
            Summary.DependencyBundleEntriesOffset,
            Summary.ImportedPackageNamesOffset,
            FDependencyBundleEntry::SIZE
        )?;
        let DependencyBundleEntriesStartOffset = AbsOffset(Summary.DependencyBundleEntriesOffset)?;
        Ar.Seek(SeekFrom::Start(DependencyBundleEntriesStartOffset))?;
        DependencyBundleEntries = Ar.ReadArray(DependencyBundleEntriesCount, FDependencyBundleEntry::Read)?;
    }
    else if Summary.GraphDataOffset > 0
    {
        let StoreEntry = match &StoreEntry
        {
            Some(Entry) => Entry,
            None => bail!("StoreEntry must be supplied to parse Zen package with version < ImportedPackageNames"),
        };

        let ExportBundleCount = usize::try_from(StoreEntry.ExportBundleCount)?;
        let GraphDataStartOffset = AbsOffset(Summary.GraphDataOffset)?;
        Ar.Seek(SeekFrom::Start(GraphDataStartOffset))?;
        ExportBundleHeaders = Ar.ReadArray(ExportBundleCount, FExportBundleHeader::Read)?;

        InternalDependencyArcs = Ar.ReadTArray(FInternalDependencyArc::Read)?;

        for &ImportedPackageId in &StoreEntry.ImportedPackages
        {
            let ExternalArcs = Ar.ReadTArray(FExternalDependencyArc::Read)?;
            let ExternalDependency = ExternalPackageDependency::New(ImportedPackageId, ExternalArcs);
            ExternalPackageDependencies.push(ExternalDependency);
        }
    }

    let ImportedPackageNames: FZenPackageImportedPackageNamesContainer;
    if Summary.ImportedPackageNamesOffset > 0
    {
        let ImportedPackageNamesStartOffset = AbsOffset(Summary.ImportedPackageNamesOffset)?;
        Ar.Seek(SeekFrom::Start(ImportedPackageNamesStartOffset))?;
        ImportedPackageNames = FZenPackageImportedPackageNamesContainer::Read(Ar)?;
    }
    else
    {
        ImportedPackageNames = FZenPackageImportedPackageNamesContainer::default();
    }

    let ImportedPackages: Vec<FPackageId>;
    let mut ShaderMapHashes = Vec::new();

    if let Some(StoreEntry) = StoreEntry
    {
        ImportedPackages = StoreEntry.ImportedPackages;
        ShaderMapHashes = StoreEntry.ShaderMapHashes;
    }
    else if Summary.ImportedPackageNamesOffset > 0
    {
        ImportedPackages = ImportedPackageNames.ImportedPackageNames
            .iter()
            .map(|Name| FPackageId::FromName(&Name))
            .collect();
    }
    else
    {
        bail!("StoreEntry must be supplied to parse Zen package with version < ImportedPackageNames");
    }

    Ok(Self
    {
        Summary,
        VersioningInfo,
        NameMap,
        BulkData,
        ImportedPublicExportHashes,
        ImportMap,
        ExportMap,
        ExportBundleHeaders,
        ExportBundleEntries,
        DependencyBundleHeaders,
        DependencyBundleEntries,
        ImportedPackageNames: ImportedPackageNames.ImportedPackageNames,
        ImportedPackages,
        ShaderMapHashes,
        bIsUnversioned,
        InternalDependencyArcs,
        ExternalPackageDependencies,
        ContainerHeaderVersion,
    })
}

// TODO: Write method

} // impl FZenPackageHeader

/*
================
FZenPackageSummary
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct FZenPackageSummary
{
    pub bHasVersioningInfo: bool, // u32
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

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>, ContainerHeaderVersion: EIoContainerHeaderVersion) -> Result<Self>
{
    let bHasVersioningInfo = Ar.ReadBoolean32()?;
    let HeaderSize = Ar.ReadU32()?;
    let Name = FMappedName::Read(Ar)?;
    let PackageFlags = Ar.ReadU32()?;
    let CookedHeaderSize = Ar.ReadU32()?;
    let ImportedPublicExportHashesOffset = Ar.ReadI32()?;

    let ImportMapOffset = Ar.ReadI32()?;
    let ExportMapOffset = Ar.ReadI32()?;
    let ExportBundleEntriesOffset = Ar.ReadI32()?;

    let mut GraphDataOffset = -1;
    let mut DependencyBundleHeadersOffset = -1;
    let mut DependencyBundleEntriesOffset = -1;
    let mut ImportedPackageNamesOffset = -1;

    if ContainerHeaderVersion >= EIoContainerHeaderVersion::NoExportInfo
    {
        DependencyBundleHeadersOffset = Ar.ReadI32()?;
        DependencyBundleEntriesOffset = Ar.ReadI32()?;
        ImportedPackageNamesOffset = Ar.ReadI32()?;
    }
    else
    {
        GraphDataOffset = Ar.ReadI32()?;
    }

    Ok(Self
    {
        bHasVersioningInfo,
        HeaderSize,
        Name,
        PackageFlags,
        CookedHeaderSize,
        ImportedPublicExportHashesOffset,
        ImportMapOffset,
        ExportMapOffset,
        ExportBundleEntriesOffset,
        GraphDataOffset,
        DependencyBundleHeadersOffset,
        DependencyBundleEntriesOffset,
        ImportedPackageNamesOffset,
    })
}

pub fn Write<W: Write + Seek>(
    &self,
    Ar: &mut BinaryWriter<W>,
    ContainerHeaderVersion: EIoContainerHeaderVersion
) -> Result<()>
{
    Ar.WriteBoolean32(self.bHasVersioningInfo)?;
    Ar.WriteU32(self.HeaderSize)?;
    self.Name.Write(Ar)?;
    Ar.WriteU32(self.PackageFlags)?;
    Ar.WriteU32(self.CookedHeaderSize)?;
    Ar.WriteI32(self.ImportedPublicExportHashesOffset)?;
    Ar.WriteI32(self.ImportMapOffset)?;
    Ar.WriteI32(self.ExportMapOffset)?;
    Ar.WriteI32(self.ExportBundleEntriesOffset)?;

    if ContainerHeaderVersion >= EIoContainerHeaderVersion::NoExportInfo
    {
        Ar.WriteI32(self.DependencyBundleHeadersOffset)?;
        Ar.WriteI32(self.DependencyBundleEntriesOffset)?;
        Ar.WriteI32(self.ImportedPackageNamesOffset)?;
    }
    else
    {
        Ar.WriteI32(self.GraphDataOffset)?;
    }

    Ok(())
}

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

pub fn New(ZenVersion: EZenPackageVersion, PackageFileVersion: FPackageFileVersion) -> Self
{
    Self
    {
        ZenVersion,
        PackageFileVersion,
        LicenseeVersion: 0,
        CustomVersions: vec![]
    }
}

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

pub const SIZE: usize = 8;

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let LocalExportIndex = Ar.ReadU32()?;

    let CommandTypeInt = Ar.ReadU32()?;
    let CommandType = EExportCommandType::FromU8(CommandTypeInt.try_into()?)?;

    Ok(Self { LocalExportIndex, CommandType })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU32(self.LocalExportIndex)?;
    Ar.WriteU32(self.CommandType as u32)
}

} // impl FExportBundleEntry

/*
================
EExportCommandType
================
*/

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

pub fn FromU8(Value: u8) -> Result<Self>
{
    match Value
    {
        0 => Ok(EExportCommandType::Create),
        1 => Ok(EExportCommandType::Serialize),
        2 => Ok(EExportCommandType::Count),
        Unknown => bail!("Unknown EExportCommandType value: {}", Unknown),
    }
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

pub const SIZE: usize = 20;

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

    let FromCommandByte = Ar.ReadU8()?;
    let FromCommandType = EExportCommandType::FromU8(FromCommandByte)?;

    let ToExportBundleIndex = Ar.ReadI32()?;

    Ok(Self { FromImportIndex, FromCommandType, ToExportBundleIndex })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteI32(self.FromImportIndex)?;
    Ar.WriteU8(self.FromCommandType as u8)?;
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

/*
================
FZenPackageImportedPackageNamesContainer
================
*/

#[derive(Debug, Clone, Default)]
struct FZenPackageImportedPackageNamesContainer
{
    pub ImportedPackageNames: Vec<String>,
}

impl FZenPackageImportedPackageNamesContainer
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let mut ImportedPackageNames = FNameMap::ReadNameBatch(Ar)?;
    let ImportedPackageNameNumbers = Ar.ReadArray(ImportedPackageNames.len(), BinaryReader::ReadI32)?;

    for (Name, Number) in ImportedPackageNames.iter_mut().zip(ImportedPackageNameNumbers)
    {
        if Number != 0
        {
            *Name = format!("{Name}_{}", Number - 1);
        }
    }

    Ok(Self { ImportedPackageNames })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    let mut ImportedPackageNames = Vec::with_capacity(self.ImportedPackageNames.len());
    let mut ImportedPackageNameNumbers = Vec::with_capacity(self.ImportedPackageNames.len());

    for ImportedPackageName in &self.ImportedPackageNames
    {
        let (NameWithoutNumber, Number) = SplitNameWithNumber(ImportedPackageName);

        ImportedPackageNames.push(NameWithoutNumber.to_string());
        ImportedPackageNameNumbers.push(Number);
    }

    FNameMap::WriteNameBatch(Ar, &ImportedPackageNames)?;
    Ar.WriteArray(&ImportedPackageNameNumbers, |&Number, Writer| Writer.WriteU32(Number))?;

    Ok(())
}

} // impl FZenPackageImportedPackageNamesContainer
