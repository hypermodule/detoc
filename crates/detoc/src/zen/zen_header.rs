use std::borrow::Cow;
use std::io::SeekFrom;
use std::ops::Range;
use anyhow::{bail, Result, ensure};
use crate::common::{EIoContainerHeaderVersion, EMappedNameType, EUnrealEngineObjectUE5Version};
use crate::common::{EZenPackageVersion, FCustomVersion, FMappedName, SplitNameWithNumber};
use crate::common::{FNameMap, FPackageFileVersion, FPackageId, FPackageIndex, FShaderMapHash};
use crate::container::FFilePackageStoreEntry;
use crate::io::{FBinaryReader, FBinaryWriter};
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
    pub ShaderMapHashes: Vec<FShaderMapHash>,
    pub bIsUnversioned: bool,
    pub InternalDependencyArcs: Vec<FInternalDependencyArc>,
    pub ExternalPackageDependencies: Vec<FExternalPackageDependency>,
    pub ContainerHeaderVersion: EIoContainerHeaderVersion,
    // Left out: CellImportMap and CellExportMap
}

impl FZenPackageHeader
{

pub fn PackageName(&self) -> Cow<'_, str>
{
    self.NameMap.Resolve(self.Summary.Name)
}

pub fn Read(
    Ar: &mut FBinaryReader,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
    PackageFileVersion: FPackageFileVersion,
    StoreEntry: Option<&FFilePackageStoreEntry>
) -> Result<Self>
{
    let PackageStartOffset = Ar.Position();

    /*
     * Sequential prefix (Summary, VersioningInfo, NameMap, BulkData)
     */

    let Summary = FZenPackageSummary::Read(Ar, ContainerHeaderVersion)?;

    let bIsUnversioned = !Summary.bHasVersioningInfo;

    let VersioningInfo = if Summary.bHasVersioningInfo
    {
        FZenPackageVersioningInfo::Read(Ar)?
    }
    else
    {
        let ZenVersion = EZenPackageVersion::Infer(ContainerHeaderVersion, PackageFileVersion);
        FZenPackageVersioningInfo::New(ZenVersion, PackageFileVersion)
    };

    let PackageFileVersion = VersioningInfo.PackageFileVersion;

    let CellImportMapOffset: i32;
    let _CellExportMapOffset: i32;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::VerseCells as i32
    {
        CellImportMapOffset = Ar.ReadI32()?;
        _CellExportMapOffset = Ar.ReadI32()?;

        if CellImportMapOffset != Summary.ExportBundleEntriesOffset ||
            _CellExportMapOffset != Summary.ExportBundleEntriesOffset
        {
            bail!("Packages with Verse cells are unsupported");
        }
    }
    else
    {
        CellImportMapOffset = Summary.ExportBundleEntriesOffset;
        _CellExportMapOffset = Summary.ExportBundleEntriesOffset;
    }

    let NameMap = FNameMap::Read(Ar, EMappedNameType::Package)?;

    let bHasBulkData = PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::DataResources as i32;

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

    /*
     * Contiguous fixed-size tables
     */

    let ImportedPublicExportHashes = Ar.ReadSection(
        PackageStartOffset,
        Summary.ImportedPublicExportHashesOffset..Summary.ImportMapOffset,
        size_of::<u64>(),
        FBinaryReader::ReadU64,
    )?;

    let ImportMap = Ar.ReadSection(
        PackageStartOffset,
        Summary.ImportMapOffset..Summary.ExportMapOffset,
        FPackageObjectIndex::SIZE,
        FPackageObjectIndex::Read,
    )?;

    let ExportMap = Ar.ReadSection(
        PackageStartOffset,
        Summary.ExportMapOffset..CellImportMapOffset,
        FExportMapEntry::SIZE,
        FExportMapEntry::Read,
    )?;

    // Skipping cell maps here...

    let ExportBundleEntriesEndOffset = if Summary.DependencyBundleHeadersOffset > 0
    {
        Summary.DependencyBundleHeadersOffset
    }
    else
    {
        Summary.GraphDataOffset
    };

    let ExportBundleEntries = Ar.ReadSection(
        PackageStartOffset,
        Summary.ExportBundleEntriesOffset..ExportBundleEntriesEndOffset,
        FExportBundleEntry::SIZE,
        FExportBundleEntry::Read,
    )?;
    ensure!(ExportBundleEntries.len() == 2 * ExportMap.len(), "Unexpected ExportBundleEntriesCount");

    /*
     * Version-specific dependency data
     */

    let mut DependencyBundleHeaders: Vec<FDependencyBundleHeader> = Vec::new();
    let mut DependencyBundleEntries: Vec<FDependencyBundleEntry> = Vec::new();

    let mut ExportBundleHeaders: Vec<FExportBundleHeader> = Vec::new();
    let mut InternalDependencyArcs: Vec<FInternalDependencyArc> = Vec::new();
    let mut ExternalPackageDependencies: Vec<FExternalPackageDependency> = Vec::new();

    if Summary.DependencyBundleHeadersOffset > 0 && Summary.DependencyBundleEntriesOffset > 0
    {
        DependencyBundleHeaders = Ar.ReadSection(
            PackageStartOffset,
            Summary.DependencyBundleHeadersOffset..Summary.DependencyBundleEntriesOffset,
            FDependencyBundleHeader::SIZE,
            FDependencyBundleHeader::Read,
        )?;
        ensure!(DependencyBundleHeaders.len() == ExportMap.len(), "Unexpected DependencyBundleHeadersCount");

        DependencyBundleEntries = Ar.ReadSection(
            PackageStartOffset,
            Summary.DependencyBundleEntriesOffset..Summary.ImportedPackageNamesOffset,
            FDependencyBundleEntry::SIZE,
            FDependencyBundleEntry::Read,
        )?;
    }
    else if Summary.GraphDataOffset > 0
    {
        let StoreEntry = match &StoreEntry
        {
            Some(Entry) => Entry,
            None => bail!("StoreEntry must be supplied to parse Zen package with version < ImportedPackageNames"),
        };

        let ExportBundleCount = usize::try_from(StoreEntry.ExportBundleCount)?;
        Ar.SeekRelativeTo(PackageStartOffset, Summary.GraphDataOffset)?;
        ExportBundleHeaders = Ar.ReadArray(ExportBundleCount, FExportBundleHeader::Read)?;

        InternalDependencyArcs = Ar.ReadTArray(FInternalDependencyArc::Read)?;

        for &ImportedPackageId in &StoreEntry.ImportedPackages
        {
            let ExternalArcs = Ar.ReadTArray(FExternalDependencyArc::Read)?;
            ExternalPackageDependencies.push(FExternalPackageDependency::New(ImportedPackageId, ExternalArcs));
        }
    }

    let ImportedPackageNames: Vec<String>;
    if Summary.ImportedPackageNamesOffset > 0
    {
        Ar.SeekRelativeTo(PackageStartOffset, Summary.ImportedPackageNamesOffset)?;
        ImportedPackageNames = FZenPackageImportedPackageNames::Read(Ar)?;
    }
    else
    {
        ImportedPackageNames = vec![];
    }

    let (ImportedPackages, ShaderMapHashes) = if let Some(StoreEntry) = StoreEntry
    {
        (StoreEntry.ImportedPackages.clone(), StoreEntry.ShaderMapHashes.clone())
    }
    else if Summary.ImportedPackageNamesOffset > 0
    {
        let Packages = ImportedPackageNames.iter().map(|Name| FPackageId::FromName(Name)).collect();
        (Packages, Vec::new())
    }
    else
    {
        bail!("StoreEntry must be supplied to parse Zen package with version < ImportedPackageNames");
    };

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
        ImportedPackageNames,
        ImportedPackages,
        ShaderMapHashes,
        bIsUnversioned,
        InternalDependencyArcs,
        ExternalPackageDependencies,
        ContainerHeaderVersion,
    })
}

pub fn Write(
    &self,
    Ar: &mut FBinaryWriter,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
    StoreEntry: &mut FFilePackageStoreEntry
) -> Result<()>
{
    let mut Summary = self.Summary;
    Summary.bHasVersioningInfo = !self.bIsUnversioned;

    // Reserve space for summary (we will seek back to it once we have the necessary data)
    let SummaryOffset = Ar.Position();
    Summary.Write(Ar, ContainerHeaderVersion)?;

    if Summary.bHasVersioningInfo
    {
        self.VersioningInfo.Write(Ar)?;
    }

    let PackageFileVersion = self.VersioningInfo.PackageFileVersion;

    let CellImportExportMapDataOffset = Ar.Position();
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::VerseCells as i32
    {
        // Reserve space for offsets so that we can seek back and fill them in later
        Ar.WriteI32(0)?; // CellImportMapOffset
        Ar.WriteI32(0)?; // CellExportMapOffset
    }

    self.NameMap.Write(Ar)?;

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::DataResources as i32
    {
        // Write padding for UE 5.4+
        if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::PropertyTagCompleteTypeName as i32
        {
            let RelPos = Ar.Position() - SummaryOffset;
            let PadSize = RelPos.next_multiple_of(8) - RelPos;
            Ar.WriteU64(PadSize)?;
            Ar.WriteZeros(PadSize as usize)?;
        }

        let BulkDataMapSize = i64::try_from(self.BulkData.len() * FBulkDataMapEntry::SIZE)?;
        Ar.WriteI64(BulkDataMapSize)?;
        Ar.WriteArray(&self.BulkData, FBulkDataMapEntry::Write)?;
    }

    Summary.ImportedPublicExportHashesOffset = Ar.PositionRelativeTo(SummaryOffset)?;
    Ar.WriteArray(&self.ImportedPublicExportHashes, |&Hash, Writer| Writer.WriteU64(Hash))?;

    Summary.ImportMapOffset = Ar.PositionRelativeTo(SummaryOffset)?;
    Ar.WriteArray(&self.ImportMap, FPackageObjectIndex::Write)?;

    Summary.ExportMapOffset = Ar.PositionRelativeTo(SummaryOffset)?;
    Ar.WriteArray(&self.ExportMap, FExportMapEntry::Write)?;

    Summary.ExportBundleEntriesOffset = Ar.PositionRelativeTo(SummaryOffset)?;
    Ar.WriteArray(&self.ExportBundleEntries, FExportBundleEntry::Write)?;

    StoreEntry.ImportedPackages = self.ImportedPackages.clone();
    StoreEntry.ShaderMapHashes = self.ShaderMapHashes.clone();

    if ContainerHeaderVersion >= EIoContainerHeaderVersion::NoExportInfo
    {
        Summary.DependencyBundleHeadersOffset = Ar.PositionRelativeTo(SummaryOffset)?;
        Ar.WriteArray(&self.DependencyBundleHeaders, FDependencyBundleHeader::Write)?;

        Summary.DependencyBundleEntriesOffset = Ar.PositionRelativeTo(SummaryOffset)?;
        Ar.WriteArray(&self.DependencyBundleEntries, FDependencyBundleEntry::Write)?;

        Summary.ImportedPackageNamesOffset = Ar.PositionRelativeTo(SummaryOffset)?;
        FZenPackageImportedPackageNames::Write(Ar, &self.ImportedPackageNames)?;
    }
    else
    {
        StoreEntry.ExportCount = i32::try_from(self.ExportMap.len())?;

        Summary.GraphDataOffset = Ar.PositionRelativeTo(SummaryOffset)?;

        StoreEntry.ExportBundleCount = i32::try_from(self.ExportBundleHeaders.len())?;
        Ar.WriteArray(&self.ExportBundleHeaders, FExportBundleHeader::Write)?;

        Ar.WriteTArray(&self.InternalDependencyArcs, FInternalDependencyArc::Write)?;

        for ImportedPackageId in &self.ImportedPackages
        {
            // Find all arcs that map to this package
            let ImportedPackageArcs: Vec<FExternalDependencyArc> = self.ExternalPackageDependencies
                .iter()
                .filter(|Dep| &Dep.FromPackageId == ImportedPackageId)
                .flat_map(|Dep| Dep.ExternalDependencyArcs.iter().cloned())
                .collect();

            Ar.WriteTArray(&ImportedPackageArcs, FExternalDependencyArc::Write)?;
        }
    }

    let PackageHeaderEndOffset = Ar.Position();
    Summary.HeaderSize = u32::try_from(PackageHeaderEndOffset - SummaryOffset)?;

    // Go back and write the now populated summary
    Ar.Seek(SeekFrom::Start(SummaryOffset))?;
    Summary.Write(Ar, ContainerHeaderVersion)?;

    // Go back and patch Cell offsets
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::VerseCells as i32
    {
        Ar.Seek(SeekFrom::Start(CellImportExportMapDataOffset))?;
        Ar.WriteI32(Summary.ExportBundleEntriesOffset)?;
        Ar.WriteI32(Summary.ExportBundleEntriesOffset)?;
    }

    // And finally jump back to the end of the header again
    Ar.Seek(SeekFrom::Start(PackageHeaderEndOffset))?;

    Ok(())
}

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

pub const MIN_PEEK_BYTES: usize = 8;

pub fn PeekHeaderSize(Bytes: &[u8]) -> Result<usize>
{
    ensure!(
        Bytes.len() >= Self::MIN_PEEK_BYTES,
        "Zen package chunk is too small to read HeaderSize ({} bytes)", Bytes.len()
    );

    let HeaderSizeBytes = [Bytes[4], Bytes[5], Bytes[6], Bytes[7]];
    Ok(u32::from_le_bytes(HeaderSizeBytes) as usize)
}

pub fn Read(Ar: &mut FBinaryReader, ContainerHeaderVersion: EIoContainerHeaderVersion) -> Result<Self>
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

pub fn Write(
    &self,
    Ar: &mut FBinaryWriter,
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
FExternalPackageDependency
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FExternalPackageDependency
{
    pub FromPackageId: FPackageId,
    pub ExternalDependencyArcs: Vec<FExternalDependencyArc>,
}

impl FExternalPackageDependency
{

pub fn New(FromPackageId: FPackageId, ExternalDependencyArcs: Vec<FExternalDependencyArc>) -> Self
{
    Self { FromPackageId, ExternalDependencyArcs }
}

} // impl FExternalPackageDependency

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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let ZenVersion = EZenPackageVersion::Read(Ar)?;
    let PackageFileVersion = FPackageFileVersion::Read(Ar)?;
    let LicenseeVersion = Ar.ReadI32()?;
    let CustomVersions = Ar.ReadTArray(FCustomVersion::Read)?;

    Ok(Self { ZenVersion, PackageFileVersion, LicenseeVersion, CustomVersions })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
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

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn IsPublicExport(&self) -> bool
{
    self.PublicExportHash != 0
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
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

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    match Ar.ReadU8()?
    {
        0 => Ok(EExportFilterFlags::None),
        1 => Ok(EExportFilterFlags::NotForClient),
        2 => Ok(EExportFilterFlags::NotForServer),
        Unknown => bail!("Unsupported EExportFilterFlags value: {}", Unknown),
    }
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let LocalExportIndex = Ar.ReadU32()?;

    let CommandTypeInt = Ar.ReadU32()?;
    let CommandType = EExportCommandType::FromU8(CommandTypeInt.try_into()?)?;

    Ok(Self { LocalExportIndex, CommandType })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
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

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn New(LocalImportOrExportIndex: FPackageIndex) -> Self
{
    Self { LocalImportOrExportIndex }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let LocalImportOrExportIndex = FPackageIndex::Read(Ar)?;
    Ok(Self { LocalImportOrExportIndex })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn New(FromExportBundleIndex: i32, ToExportBundleIndex: i32) -> Self
{
    Self { FromExportBundleIndex, ToExportBundleIndex }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let FromExportBundleIndex = Ar.ReadI32()?;
    let ToExportBundleIndex = Ar.ReadI32()?;

    Ok(Self { FromExportBundleIndex, ToExportBundleIndex })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn New(FromImportIndex: i32, FromCommandType: EExportCommandType, ToExportBundleIndex: i32) -> Self
{
    Self { FromImportIndex, FromCommandType, ToExportBundleIndex }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let FromImportIndex = Ar.ReadI32()?;

    let FromCommandByte = Ar.ReadU8()?;
    let FromCommandType = EExportCommandType::FromU8(FromCommandByte)?;

    let ToExportBundleIndex = Ar.ReadI32()?;

    Ok(Self { FromImportIndex, FromCommandType, ToExportBundleIndex })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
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

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let SerialOffset = Ar.ReadU64()?;
    let FirstEntryIndex = Ar.ReadU32()?;
    let EntryCount = Ar.ReadU32()?;

    Ok(Self { SerialOffset, FirstEntryIndex, EntryCount })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU64(self.SerialOffset)?;
    Ar.WriteU32(self.FirstEntryIndex)?;
    Ar.WriteU32(self.EntryCount)
}

} // impl FExportBundleHeader

/*
================
FZenPackageImportedPackageNames
================
*/

struct FZenPackageImportedPackageNames;

impl FZenPackageImportedPackageNames
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Vec<String>>
{
    let mut ImportedPackageNames = FNameMap::ReadNameBatch(Ar)?;
    let ImportedPackageNameNumbers = Ar.ReadArray(ImportedPackageNames.len(), FBinaryReader::ReadU32)?;

    for (Name, Number) in ImportedPackageNames.iter_mut().zip(ImportedPackageNameNumbers)
    {
        if Number != 0
        {
            *Name = format!("{Name}_{}", Number - 1);
        }
    }

    Ok(ImportedPackageNames)
}

pub fn Write(Ar: &mut FBinaryWriter, PackageNames: &[String]) -> Result<()>
{
    let mut ImportedPackageNames = Vec::with_capacity(PackageNames.len());
    let mut ImportedPackageNameNumbers = Vec::with_capacity(PackageNames.len());

    for ImportedPackageName in PackageNames
    {
        let (NameWithoutNumber, Number) = SplitNameWithNumber(ImportedPackageName);
        ImportedPackageNames.push(NameWithoutNumber);
        ImportedPackageNameNumbers.push(Number);
    }

    FNameMap::WriteNameBatch(Ar, &ImportedPackageNames)?;
    Ar.WriteArray(&ImportedPackageNameNumbers, |&Number, Writer| Writer.WriteU32(Number))?;

    Ok(())
}

} // impl FZenPackageImportedPackageNames

/*
================
EObjectFlags
================
*/

#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum EObjectFlags
{
    Public             = 0x00000001,
    Standalone         = 0x00000002,
    Transactional      = 0x00000008,
    ClassDefaultObject = 0x00000010,
    ArchetypeObject    = 0x00000020,
}

/*
================
Serialization helpers
================
*/

impl FBinaryReader<'_>
{

fn SeekRelativeTo(&mut self, BaseOffset: u64, RelOffset: i32) -> Result<u64>
{
    let AbsOffset = BaseOffset + u64::try_from(RelOffset)?;
    self.Seek(SeekFrom::Start(AbsOffset))
}

fn ReadSection<T, F>(
    &mut self,
    BaseOffset: u64,
    SectionRange: Range<i32>,
    ElemSize: usize,
    ReadElem: F,
) -> Result<Vec<T>>
where
    F: FnMut(&mut Self) -> Result<T>,
{
    let ByteSize = usize::try_from(SectionRange.end - SectionRange.start)?;
    let ElemCount = ByteSize / ElemSize;
    self.SeekRelativeTo(BaseOffset, SectionRange.start)?;
    self.ReadArray(ElemCount, ReadElem)
}

} // impl BinaryReader<'_>

impl FBinaryWriter
{

fn PositionRelativeTo(&self, BaseOffset: u64) -> Result<i32>
{
    Ok(i32::try_from(self.Position() - BaseOffset)?)
}

} // impl BinaryWriter

/*
================
Tests
================
*/

#[cfg(test)]
mod Tests
{

use std::fs;
use anyhow::Context;
use rstest::rstest;
use crate::common::EEngineVersion;
use super::*;

#[rstest]
#[case(EEngineVersion::UE5_4, "tests/UE5_4/EFruit.uheader")]
#[case(EEngineVersion::UE5_4, "tests/UE5_4/BP_ThirdPersonCharacter.uheader")]
#[case(EEngineVersion::UE5_5, "tests/UE5_5/BP_ThirdPersonCharacter.uheader")]
#[case(EEngineVersion::UE5_6, "tests/UE5_6/BP_ThirdPersonCharacter.uheader")]
#[case(EEngineVersion::UE5_7, "tests/UE5_7/BP_ThirdPersonCharacter.uheader")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/BP_CubeActor.uheader")]
fn TestZenPackageHeaderRoundTrip(#[case] EngineVersion: EEngineVersion, #[case] ZenHeaderPath: &str) -> Result<()>
{
    let ContainerHeaderVersion = EngineVersion.ContainerHeaderVersion();
    let PackageFileVersion = EngineVersion.PackageFileVersion();

    let OriginalHeaderBytes = fs::read(ZenHeaderPath).with_context(|| format!("Failed to open {:?}", ZenHeaderPath))?;
    let mut Reader = FBinaryReader::New(&OriginalHeaderBytes);
    let ZenHeader = FZenPackageHeader::Read(&mut Reader, ContainerHeaderVersion, PackageFileVersion, None)?;

    let mut Writer = FBinaryWriter::New();
    let mut StoreEntry = FFilePackageStoreEntry::default();
    ZenHeader.Write(&mut Writer, ContainerHeaderVersion, &mut StoreEntry)?;
    let NewHeaderBytes = Writer.IntoBytes();

    assert_eq!(OriginalHeaderBytes, NewHeaderBytes);

    Ok(())
}

#[rstest]
#[case("tests/UE5_4/EFruit.uheader", 480)]
#[case("tests/UE5_4/BP_ThirdPersonCharacter.uheader", 6031)]
#[case("tests/UE5_5/BP_ThirdPersonCharacter.uheader", 6043)]
#[case("tests/UE5_6/BP_ThirdPersonCharacter.uheader", 6039)]
#[case("tests/UE5_7/BP_ThirdPersonCharacter.uheader", 6551)]
#[case("tests/UE5_8/BP_CubeActor.uheader", 1810)]
fn TestPeekHeaderSize(#[case] ZenHeaderPath: &str, #[case] ExpectedHeaderSize: usize) -> Result<()>
{
    let HeaderBytes = fs::read(ZenHeaderPath)
        .with_context(|| format!("Failed to open {:?}", ZenHeaderPath))?;
    let HeaderSize = FZenPackageSummary::PeekHeaderSize(&HeaderBytes)?;

    assert_eq!(HeaderSize, ExpectedHeaderSize);

    Ok(())
}

} // mod Tests
