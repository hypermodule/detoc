use std::borrow::Cow;
use std::collections::HashMap;
use std::io::SeekFrom;
use anyhow::{bail, Result, Context, ensure};
use crate::io::{FBinaryReader, FBinaryWriter};
use crate::common::{EUnrealEngineObjectUE5Version, EEngineVersion, FCustomVersion, FGuid};
use crate::common::{FPackageFileVersion, FPackageIndex, SplitNameWithNumber};

/*
================
FLegacyPackageHeader
================
*/

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FLegacyPackageHeader
{
    pub Summary: FLegacyPackageFileSummary,
    pub NameMap: FLegacyNameMap,
    pub Imports: Vec<FObjectImport>,
    pub Exports: Vec<FObjectExport>,
    // Deliberately left out here: CellImports and CellExports
    pub DependsMap: Vec<Vec<FPackageIndex>>,
    pub PreloadDependencies: Vec<FPackageIndex>,
    pub DataResources: Vec<FObjectDataResource>,
    pub DataResourceVersion: Option<EObjectDataResourceVersion>,
}

impl FLegacyPackageHeader
{

pub fn Read(Ar: &mut FBinaryReader, EngineVersion: EEngineVersion) -> Result<Self>
{
    let PackageFileVersion = EngineVersion.PackageFileVersion();
    let mut Summary = FLegacyPackageFileSummary::Read(Ar, PackageFileVersion)?;

    // Package may be versioned, so let's use the package file version from the summary
    let PackageFileVersion = Summary.VersioningInfo.PackageFileVersion;

    if Summary.CellExports.Count != 0 || Summary.CellImports.Count != 0
    {
        bail!("Packages with Verse cells are unsupported");
    }

    let bUsesUnversionedPropertySerialization =
        (Summary.PackageFlags & EPackageFlags::UsesUnversionedProperties as u32) != 0;

    Ar.Seek(SeekFrom::Start(Summary.Names.Offset.try_into()?))?;
    let NameMap = FLegacyNameMap::Read(Ar, Summary.Names.Count.try_into()?)?;

    Ar.Seek(SeekFrom::Start(Summary.Imports.Offset.try_into()?))?;
    let Imports = Ar.ReadArray(
        Summary.Imports.Count.try_into()?,
        |Reader| FObjectImport::Read(Reader, EngineVersion)
    )?;

    Ar.Seek(SeekFrom::Start(Summary.Exports.Offset.try_into()?))?;
    let mut Exports = Ar.ReadArray(
        Summary.Exports.Count.try_into()?,
        |Reader| FObjectExport::Read(Reader, PackageFileVersion, bUsesUnversionedPropertySerialization)
    )?;

    let mut DependsMap = Vec::new();
    if Summary.DependsOffset > 0 && Summary.Exports.Count > 0
    {
        Ar.Seek(SeekFrom::Start(Summary.DependsOffset.try_into()?))?;

        for _ in 0..Summary.Exports.Count
        {
            let Depends = Ar.ReadTArray(FPackageIndex::Read)?;
            DependsMap.push(Depends);
        }
    }

    let PreloadDependencies: Vec<FPackageIndex>;
    if Summary.PreloadDependencies.Count > 0 && Summary.PreloadDependencies.Offset > 0
    {
        Ar.Seek(SeekFrom::Start(Summary.PreloadDependencies.Offset.try_into()?))?;
        PreloadDependencies = Ar.ReadArray(Summary.PreloadDependencies.Count.try_into()?, FPackageIndex::Read)?;
    }
    else
    {
        PreloadDependencies = Vec::new();
    }

    let mut DataResourceVersion = None;
    let mut DataResources = Vec::new();
    if Summary.DataResourceOffset > 0
    {
        Ar.Seek(SeekFrom::Start(Summary.DataResourceOffset.try_into()?))?;
        let Version = EObjectDataResourceVersion::Read(Ar)?;
        DataResourceVersion = Some(Version);

        if Version > EObjectDataResourceVersion::Invalid
        {
            DataResources = Ar.ReadTArray(|Reader| FObjectDataResource::Read(Reader, Version))?;
        }
    }

    /*
     * Normalize payload offsets to be uexp-relative
     */

    let TotalHeaderSize = i64::from(Summary.VersioningInfo.TotalHeaderSize);
    ensure!(TotalHeaderSize >= 0, "Invalid TotalHeaderSize: {}", TotalHeaderSize);

    if Summary.BulkDataStartOffset >= 0
    {
        ensure!(Summary.BulkDataStartOffset >= TotalHeaderSize, "Invalid BulkDataStartOffset encountered");
        Summary.BulkDataStartOffset -= TotalHeaderSize;
    }

    if Summary.PayloadTocOffset >= 0
    {
        ensure!(Summary.PayloadTocOffset >= TotalHeaderSize, "Invalid PayloadTocOffset encountered");
        Summary.PayloadTocOffset -= TotalHeaderSize;
    }

    for Export in &mut Exports
    {
        ensure!(Export.SerialOffset >= TotalHeaderSize, "Invalid export SerialOffset encountered");
        Export.SerialOffset -= TotalHeaderSize;
    }

    Ok(Self
    {
        Summary,
        NameMap,
        Imports,
        Exports,
        DependsMap,
        PreloadDependencies,
        DataResources,
        DataResourceVersion,
    })
}

pub fn Write(&self, Ar: &mut FBinaryWriter, EngineVersion: EEngineVersion, DesiredHeaderSize: Option<usize>) -> Result<()>
{
    let mut Summary = self.Summary.clone();

    let PackageFileVersion = Summary.VersioningInfo.PackageFileVersion;

    if Summary.CellExports.Count != 0 || Summary.CellImports.Count != 0
    {
        bail!("Packages with Verse cells are unsupported");
    }

    let bUsesUnversionedPropertySerialization =
        (Summary.PackageFlags & EPackageFlags::UsesUnversionedProperties as u32) != 0;

    // Reserve space for summary (we will seek back to it once we have the necessary data)
    Summary.Write(Ar)?;

    Summary.Names = FCountOffsetPair::New(self.NameMap.Num(), Ar.Position())?;
    self.NameMap.Write(Ar)?;

    Summary.SoftObjectPaths = FCountOffsetPair::New(0, Ar.Position())?;

    Summary.Imports = FCountOffsetPair::New(self.Imports.len(), Ar.Position())?;
    Ar.WriteArray(&self.Imports, |Import, Writer| Import.Write(Writer, EngineVersion))?;

    Summary.Exports = FCountOffsetPair::New(self.Exports.len(), Ar.Position())?;
    Ar.WriteArray(
        &self.Exports,
        |Export, Writer| Export.Write(Writer, PackageFileVersion, bUsesUnversionedPropertySerialization)
    )?;

    Summary.CellImports = FCountOffsetPair::New(0, Ar.Position())?;
    Summary.CellExports = FCountOffsetPair::New(0, Ar.Position())?;

    if self.DependsMap.is_empty()
    {
        Summary.DependsOffset = 0;
    }
    else
    {
        ensure!(self.DependsMap.len() == self.Exports.len(), "DependsMap length must match Exports length");
        Summary.DependsOffset = Ar.Position().try_into()?;
        for Depends in &self.DependsMap
        {
            Ar.WriteTArray(&Depends, FPackageIndex::Write)?;
        }
    }

    Summary.AssetRegistryDataOffset = i32::try_from(Ar.Position())?;
    Ar.WriteI32(0)?; // AssetRegistryDataCount

    Summary.WorldTileInfoDataOffset = 0;

    Summary.PreloadDependencies = FCountOffsetPair::New(self.PreloadDependencies.len(), Ar.Position())?;
    Ar.WriteArray(&self.PreloadDependencies, FPackageIndex::Write)?;

    Summary.DataResourceOffset = -1;
    if let Some(Version) = self.DataResourceVersion
    {
        Summary.DataResourceOffset = Ar.Position().try_into()?;
        Version.Write(Ar)?;

        if Version > EObjectDataResourceVersion::Invalid
        {
            Ar.WriteTArray(&self.DataResources, |Resource, Writer| Resource.Write(Writer, Version))?;
        }
    }

    // Add null padding if we haven't reached DesiredHeaderSize
    if let Some(DesiredHeaderSize) = DesiredHeaderSize
    {
        let CurrentHeaderSize = usize::try_from(Ar.Position())?;

        if DesiredHeaderSize > CurrentHeaderSize
        {
            Ar.WriteZeros(DesiredHeaderSize - CurrentHeaderSize)?;
        }
    }

    let TotalHeaderSize = i64::try_from(Ar.Position())?;

    /*
     * Adjust payload offsets to be uasset-relative
     */

    Summary.VersioningInfo.TotalHeaderSize = TotalHeaderSize.try_into()?;

    if Summary.BulkDataStartOffset >= 0
    {
        Summary.BulkDataStartOffset += TotalHeaderSize;
    }

    if Summary.PayloadTocOffset >= 0
    {
        Summary.PayloadTocOffset += TotalHeaderSize;
    }

    Ar.Seek(SeekFrom::Start(Summary.Exports.Offset.try_into()?))?;
    for Export in &self.Exports
    {
        let mut AdjustedExport = Export.clone();
        AdjustedExport.SerialOffset += TotalHeaderSize;
        AdjustedExport.Write(Ar, PackageFileVersion, bUsesUnversionedPropertySerialization)?;
    }

    // Go back and write the now populated summary
    Ar.Seek(SeekFrom::Start(0))?;
    Summary.Write(Ar)?;

    // And finally jump back to the end of the header again
    Ar.Seek(SeekFrom::Start(TotalHeaderSize as u64))?;

    Ok(())
}

} // impl FLegacyPackageHeader

/*
================
FLegacyPackageFileSummary
================
*/

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FLegacyPackageFileSummary
{
    pub VersioningInfo: FLegacyPackageVersioningInfo,
    pub PackageName: String,
    pub PackageFlags: u32,
    pub Names: FCountOffsetPair,
    pub SoftObjectPaths: FCountOffsetPair,
    pub GatherableTextData: FCountOffsetPair,
    pub Exports: FCountOffsetPair,
    pub Imports: FCountOffsetPair,
    pub CellExports: FCountOffsetPair,
    pub CellImports: FCountOffsetPair,
    pub MetaDataOffset: i32,
    pub DependsOffset: i32,
    pub SoftPackageReferences: FCountOffsetPair,
    pub SearchableNamesOffset: i32,
    pub ThumbnailTableOffset: i32,
    pub ImportTypeHierarchies: FCountOffsetPair,
    pub PackageGuid: FGuid,
    pub PackageGenerations: Vec<FGenerationInfo>,
    pub SavedByEngineVersion: FEngineVersion,
    pub CompatibleWithEngineVersion: FEngineVersion,
    pub CompressionFlags: u32,
    pub NumCompressedChunks: i32,
    pub PackageSource: u32,
    pub AdditionalPackagesToCook: Vec<String>,
    pub AssetRegistryDataOffset: i32,
    pub BulkDataStartOffset: i64,
    pub WorldTileInfoDataOffset: i32,
    pub ChunkIds: Vec<i32>,
    pub PreloadDependencies: FCountOffsetPair,
    pub NamesReferencedFromExportDataCount: i32,
    pub PayloadTocOffset: i64,
    pub DataResourceOffset: i32,
}

impl FLegacyPackageFileSummary
{

pub const MAGIC: u32 = 0x9E2A83C1;

pub fn Read(Ar: &mut FBinaryReader, PackageFileVersion: FPackageFileVersion) -> Result<Self>
{
    let Magic = Ar.ReadU32()?;
    if Magic != Self::MAGIC
    {
        bail!("Unsupported package file magic: 0x{:08X} (expected: 0x{:08X})", Magic, Self::MAGIC);
    }

    let mut VersioningInfo = FLegacyPackageVersioningInfo::Read(Ar)?;
    if VersioningInfo.bIsUnversioned
    {
        VersioningInfo.PackageFileVersion = PackageFileVersion;
    }

    let PackageFileVersion = VersioningInfo.PackageFileVersion;

    if !PackageFileVersion.IsUE5()
    {
        bail!("UE4 packages are unsupported (package has FPackageFileVersion={})", PackageFileVersion);
    }

    let PackageName = Ar.ReadFString()?;
    let PackageFlags = Ar.ReadU32()?;

    let bIsFilterEditorOnly = (PackageFlags & EPackageFlags::FilterEditorOnly as u32) != 0;
    if !bIsFilterEditorOnly
    {
        bail!("Packages with editor-only data are unsupported (EPackageFlags=0x{:08X})", PackageFlags);
    }

    let Names = FCountOffsetPair::Read(Ar)?;

    let SoftObjectPaths: FCountOffsetPair;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::AddSoftObjectPathList as i32
    {
        SoftObjectPaths = FCountOffsetPair::Read(Ar)?;
    }
    else
    {
        SoftObjectPaths = FCountOffsetPair::default();
    }

    let GatherableTextData = FCountOffsetPair::Read(Ar)?;

    let Exports = FCountOffsetPair::Read(Ar)?;
    let Imports = FCountOffsetPair::Read(Ar)?;

    let CellExports: FCountOffsetPair;
    let CellImports: FCountOffsetPair;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::VerseCells as i32
    {
        CellExports = FCountOffsetPair::Read(Ar)?;
        CellImports = FCountOffsetPair::Read(Ar)?;
    }
    else
    {
        CellExports = FCountOffsetPair::default();
        CellImports = FCountOffsetPair::default();
    }

    let MetaDataOffset;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::MetadataSerializationOffset as i32
    {
        MetaDataOffset = Ar.ReadI32()?;
    }
    else
    {
        MetaDataOffset = 0;
    }

    let DependsOffset = Ar.ReadI32()?;
    let SoftPackageReferences = FCountOffsetPair::Read(Ar)?;
    let SearchableNamesOffset = Ar.ReadI32()?;
    let ThumbnailTableOffset = Ar.ReadI32()?;

    let ImportTypeHierarchies: FCountOffsetPair;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::ImportTypeHierarchies as i32
    {
        ImportTypeHierarchies = FCountOffsetPair::Read(Ar)?;
    }
    else
    {
        ImportTypeHierarchies = FCountOffsetPair::default();
    }

    let PackageGuid: FGuid;
    if PackageFileVersion.FileVersionUE5 < EUnrealEngineObjectUE5Version::PackageSavedHash as i32
    {
        PackageGuid = FGuid::Read(Ar)?;
    }
    else
    {
        PackageGuid = FGuid::default();
    }

    let PackageGenerations = Ar.ReadTArray(FGenerationInfo::Read)?;

    let SavedByEngineVersion = FEngineVersion::Read(Ar)?;
    let CompatibleWithEngineVersion = FEngineVersion::Read(Ar)?;

    let CompressionFlags = Ar.ReadU32()?;
    if CompressionFlags != 0
    {
        bail!("Expected CompressionFlags = 0 but got {}", CompressionFlags);
    }

    let NumCompressedChunks = Ar.ReadI32()?;
    if NumCompressedChunks != 0
    {
        bail!("Expected NumCompressedChunks = 0 but got {}", NumCompressedChunks);
    }

    let PackageSource = Ar.ReadU32()?;
    let AdditionalPackagesToCook = Ar.ReadTArray(FBinaryReader::ReadFString)?;
    let AssetRegistryDataOffset = Ar.ReadI32()?;
    let BulkDataStartOffset = Ar.ReadI64()?;
    let WorldTileInfoDataOffset = Ar.ReadI32()?;
    let ChunkIds = Ar.ReadTArray(FBinaryReader::ReadI32)?;
    let PreloadDependencies = FCountOffsetPair::Read(Ar)?;

    let NamesReferencedFromExportDataCount: i32;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::NamesReferencedFromExportData as i32
    {
        NamesReferencedFromExportDataCount = Ar.ReadI32()?;
    }
    else
    {
        NamesReferencedFromExportDataCount = Names.Count; // Assume all names are referenced
    }

    let PayloadTocOffset: i64;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::PayloadTOC as i32
    {
        PayloadTocOffset = Ar.ReadI64()?;
    }
    else
    {
        PayloadTocOffset = -1;
    }

    let DataResourceOffset: i32;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::DataResources as i32
    {
        DataResourceOffset = Ar.ReadI32()?;
    }
    else
    {
        DataResourceOffset = -1;
    }

    Ok(Self
    {
        VersioningInfo,
        PackageName,
        PackageFlags,
        Names,
        SoftObjectPaths,
        GatherableTextData,
        Exports,
        Imports,
        CellExports,
        CellImports,
        MetaDataOffset,
        DependsOffset,
        SoftPackageReferences,
        SearchableNamesOffset,
        ThumbnailTableOffset,
        ImportTypeHierarchies,
        PackageGuid,
        PackageGenerations,
        SavedByEngineVersion,
        CompatibleWithEngineVersion,
        CompressionFlags,
        NumCompressedChunks,
        PackageSource,
        AdditionalPackagesToCook,
        AssetRegistryDataOffset,
        BulkDataStartOffset,
        WorldTileInfoDataOffset,
        ChunkIds,
        PreloadDependencies,
        NamesReferencedFromExportDataCount,
        PayloadTocOffset,
        DataResourceOffset,
    })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    let PackageFileVersion = self.VersioningInfo.PackageFileVersion;
    if !PackageFileVersion.IsUE5()
    {
        bail!("UE4 packages are unsupported (package has FPackageFileVersion={})", PackageFileVersion);
    }

    let bIsFilterEditorOnly = (self.PackageFlags & EPackageFlags::FilterEditorOnly as u32) != 0;
    if !bIsFilterEditorOnly
    {
        bail!("Packages with editor-only data are unsupported (EPackageFlags=0x{:08X})", self.PackageFlags);
    }

    if self.CompressionFlags != 0 || self.NumCompressedChunks != 0
    {
        bail!("Packages with compression are unsupported");
    }

    Ar.WriteU32(Self::MAGIC)?;
    self.VersioningInfo.Write(Ar)?;
    Ar.WriteFString(&self.PackageName)?;
    Ar.WriteU32(self.PackageFlags)?;
    self.Names.Write(Ar)?;

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::AddSoftObjectPathList as i32
    {
        self.SoftObjectPaths.Write(Ar)?;
    }

    self.GatherableTextData.Write(Ar)?;

    self.Exports.Write(Ar)?;
    self.Imports.Write(Ar)?;

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::VerseCells as i32
    {
        self.CellExports.Write(Ar)?;
        self.CellImports.Write(Ar)?;
    }

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::MetadataSerializationOffset as i32
    {
        Ar.WriteI32(self.MetaDataOffset)?;
    }

    Ar.WriteI32(self.DependsOffset)?;

    self.SoftPackageReferences.Write(Ar)?;
    Ar.WriteI32(self.SearchableNamesOffset)?;
    Ar.WriteI32(self.ThumbnailTableOffset)?;

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::ImportTypeHierarchies as i32
    {
        self.ImportTypeHierarchies.Write(Ar)?;
    }

    if PackageFileVersion.FileVersionUE5 < EUnrealEngineObjectUE5Version::PackageSavedHash as i32
    {
        self.PackageGuid.Write(Ar)?;
    }

    Ar.WriteTArray(&self.PackageGenerations, FGenerationInfo::Write)?;
    self.SavedByEngineVersion.Write(Ar)?;
    self.CompatibleWithEngineVersion.Write(Ar)?;
    Ar.WriteU32(self.CompressionFlags)?;
    Ar.WriteI32(self.NumCompressedChunks)?;
    Ar.WriteU32(self.PackageSource)?;
    Ar.WriteTArray(&self.AdditionalPackagesToCook, |Str, Writer| Writer.WriteFString(Str))?;
    Ar.WriteI32(self.AssetRegistryDataOffset)?;
    Ar.WriteI64(self.BulkDataStartOffset)?;
    Ar.WriteI32(self.WorldTileInfoDataOffset)?;
    Ar.WriteTArray(&self.ChunkIds, |&ChunkId, Writer| Writer.WriteI32(ChunkId))?;
    self.PreloadDependencies.Write(Ar)?;

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::NamesReferencedFromExportData as i32
    {
        Ar.WriteI32(self.NamesReferencedFromExportDataCount)?;
    }

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::PayloadTOC as i32
    {
        Ar.WriteI64(self.PayloadTocOffset)?;
    }

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::DataResources as i32
    {
        Ar.WriteI32(self.DataResourceOffset)?;
    }

    Ok(())
}

} // impl FLegacyPackageFileSummary


/*
================
FLegacyPackageVersioningInfo
================
*/

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FLegacyPackageVersioningInfo
{
    pub LegacyFileVersion: i32,
    pub PackageFileVersion: FPackageFileVersion,
    pub LicenseeVersion: i32,
    pub SavedHash: [u8; 20],
    pub CustomVersions: Vec<FCustomVersion>,
    pub TotalHeaderSize: i32,
    pub bIsUnversioned: bool,
}

impl FLegacyPackageVersioningInfo
{

pub const VER_UE3_LATEST: i32 = 864;

/// UE 5.0–5.5
pub const LEGACY_FILE_VERSION_UE5_INITIAL: i32 = -8;

/// UE 5.6+ (moved SavedHash and TotalHeaderSize before CustomVersions)
pub const LEGACY_FILE_VERSION_PACKAGE_SAVED_HASH: i32 = -9;

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    const CurrentLegacyFileVersion: i32 = FLegacyPackageVersioningInfo::LEGACY_FILE_VERSION_PACKAGE_SAVED_HASH;

    let LegacyFileVersion = Ar.ReadI32()?;
    if LegacyFileVersion > Self::LEGACY_FILE_VERSION_UE5_INITIAL
    {
        bail!("Expected UE5 package but got LegacyFileVersion {}", LegacyFileVersion);
    }
    else if LegacyFileVersion < CurrentLegacyFileVersion
    {
        bail!("Unsupported LegacyFileVersion: {}", LegacyFileVersion);
    }

    let LegacyUE3Version = Ar.ReadI32()?;
    if LegacyUE3Version != 0 && LegacyUE3Version != Self::VER_UE3_LATEST
    {
        bail!("Unsupported LegacyUE3Version: {}", LegacyUE3Version);
    }

    let PackageFileVersion = FPackageFileVersion::Read(Ar)?;
    
    let LicenseeVersion = Ar.ReadI32()?;
    
    let mut SavedHash = [0u8; 20];
    let mut TotalHeaderSize = -1;
    
    let bHasPackageSavedHash = LegacyFileVersion <= Self::LEGACY_FILE_VERSION_PACKAGE_SAVED_HASH;

    if bHasPackageSavedHash
    {
        SavedHash = Ar.ReadFixedBytes::<20>()?;
        TotalHeaderSize = Ar.ReadI32()?;
    }

    let CustomVersions = Ar.ReadTArray(FCustomVersion::Read)?;

    if !bHasPackageSavedHash
    {
        TotalHeaderSize = Ar.ReadI32()?;
    }

    let bIsUnversioned =
        PackageFileVersion.FileVersionUE4 == 0 &&
        PackageFileVersion.FileVersionUE5 == 0 &&
        LicenseeVersion == 0;

    Ok(Self
    {
        LegacyFileVersion,
        PackageFileVersion,
        LicenseeVersion,
        SavedHash,
        CustomVersions,
        TotalHeaderSize,
        bIsUnversioned,
    })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    let PackageFileVersion = self.PackageFileVersion;

    if PackageFileVersion.FileVersionUE4 == 0 || PackageFileVersion.FileVersionUE5 == 0
    {
        bail!("Package file version is missing");
    }

    let LegacyFileVersion: i32;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::PackageSavedHash as i32
    {
        LegacyFileVersion = Self::LEGACY_FILE_VERSION_PACKAGE_SAVED_HASH;
    }
    else
    {
        LegacyFileVersion = Self::LEGACY_FILE_VERSION_UE5_INITIAL;
    }

    Ar.WriteI32(LegacyFileVersion)?;

    let LegacyUE3Version: i32;
    let FileVersionUE4: i32;
    let FileVersionUE5: i32;
    let LicenseeVersion: i32;
    if self.bIsUnversioned
    {
        LegacyUE3Version = 0;
        FileVersionUE4 = 0;
        FileVersionUE5 = 0;
        LicenseeVersion = 0;
    }
    else
    {
        LegacyUE3Version = Self::VER_UE3_LATEST;
        FileVersionUE4 = PackageFileVersion.FileVersionUE4;
        FileVersionUE5 = PackageFileVersion.FileVersionUE5;
        LicenseeVersion = self.LicenseeVersion;
    }

    Ar.WriteI32(LegacyUE3Version)?;
    Ar.WriteI32(FileVersionUE4)?;
    Ar.WriteI32(FileVersionUE5)?;
    Ar.WriteI32(LicenseeVersion)?;

    let bHasPackageSavedHash = LegacyFileVersion <= Self::LEGACY_FILE_VERSION_PACKAGE_SAVED_HASH;

    if bHasPackageSavedHash
    {
        Ar.WriteBytes(&self.SavedHash)?;
        Ar.WriteI32(self.TotalHeaderSize)?;
    }

    if self.bIsUnversioned
    {
        Ar.WriteTArray(&[], FCustomVersion::Write)?;
    }
    else
    {
        Ar.WriteTArray(&self.CustomVersions, FCustomVersion::Write)?;
    }

    if !bHasPackageSavedHash
    {
        Ar.WriteI32(self.TotalHeaderSize)?;
    }

    Ok(())
}

} // impl FLegacyPackageVersioningInfo

/*
================
FEngineVersion
================
*/

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FEngineVersion
{
    pub EngineMajor: u16,
    pub EngineMinor: u16,
    pub EnginePatch: u16,
    pub ChangeList: u32,
    pub Branch: String,
}

impl FEngineVersion
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let EngineMajor = Ar.ReadU16()?;
    let EngineMinor = Ar.ReadU16()?;
    let EnginePatch = Ar.ReadU16()?;
    let ChangeList = Ar.ReadU32()?;
    let Branch = Ar.ReadFString()?;

    Ok(Self { EngineMajor, EngineMinor, EnginePatch, ChangeList, Branch })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU16(self.EngineMajor)?;
    Ar.WriteU16(self.EngineMinor)?;
    Ar.WriteU16(self.EnginePatch)?;
    Ar.WriteU32(self.ChangeList)?;
    Ar.WriteFString(&self.Branch)?;

    Ok(())
}

} // impl FEngineVersion

/*
================
FLegacyNameMap
================
*/

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FLegacyNameMap
{
    Entries: Vec<FNameEntrySerialized>,
    NameLookup: HashMap<String, usize>,
}

impl FLegacyNameMap
{

pub fn CreateFromNames(Names: Vec<String>) -> Self
{
    let mut Entries = Vec::with_capacity(Names.len());
    let mut NameLookup = HashMap::with_capacity(Names.len());

    for (Index, Name) in Names.into_iter().enumerate()
    {
        Entries.push(FNameEntrySerialized::New(&Name));
        NameLookup.insert(Name, Index);
    }

    Self { Entries, NameLookup }
}

pub fn Num(&self) -> usize
{
    self.Entries.len()
}

pub fn Resolve(&self, Name: FMinimalName) -> Result<Cow<'_, str>>
{
    let Entry = usize::try_from(Name.Index)
        .ok()
        .and_then(|Index| self.Entries.get(Index))
        .with_context(|| format!("Invalid FName index: {}", Name.Index))?;

    let Text = &Entry.Name;

    if Name.Number == 0
    {
        Ok(Text.into())
    }
    else
    {
        Ok(format!("{Text}_{}", Name.Number - 1).into())
    }
}

pub fn Store(&mut self, NameWithNumber: &str) -> FMinimalName
{
    let (Name, Number) = SplitNameWithNumber(NameWithNumber);

    // Don't extend name map if Name is already present
    if let Some(&ExistingIndex) = self.NameLookup.get(Name)
    {
        return FMinimalName::New(ExistingIndex as i32, Number as i32);
    }

    let Index = self.Entries.len();
    let Entry = FNameEntrySerialized::New(Name);
    self.Entries.push(Entry);
    self.NameLookup.insert(Name.to_string(), Index);

    FMinimalName::New(Index as i32, Number as i32)
}

pub fn CopyRawNames(&self) -> Vec<String>
{
    self.Entries.iter().map(|Entry| Entry.Name.clone()).collect()
}

pub fn Read(Ar: &mut FBinaryReader, NameCount: usize) -> Result<Self>
{
    let Entries = Ar.ReadArray(NameCount, FNameEntrySerialized::Read)?;
    let NameLookup = Entries.iter().enumerate().map(|(Index, Entry)| (Entry.Name.clone(), Index)).collect();

    Ok(Self { Entries, NameLookup })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteArray(&self.Entries, FNameEntrySerialized::Write)
}

} // impl FLegacyNameMap

/*
================
FNameEntrySerialized
================
*/

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FNameEntrySerialized
{
    pub Name: String,
    pub NonCasePreservingHash: u16,
    pub CasePreservingHash: u16,
}

impl FNameEntrySerialized
{

pub fn New(Name: &str) -> Self
{
    // TODO: Calculate hashes?
    Self { Name: Name.to_string(), NonCasePreservingHash: 0, CasePreservingHash: 0 }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let Name = Ar.ReadFString()?;
    let NonCasePreservingHash = Ar.ReadU16()?;
    let CasePreservingHash = Ar.ReadU16()?;

    Ok(Self { Name, NonCasePreservingHash, CasePreservingHash })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteFString(&self.Name)?;
    Ar.WriteU16(self.NonCasePreservingHash)?;
    Ar.WriteU16(self.CasePreservingHash)?;

    Ok(())
}

} // impl FNameEntrySerialized

/*
================
FMinimalName
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Hash)]
pub struct FMinimalName
{
    pub Index: i32,
    pub Number: i32,
}

impl FMinimalName
{

pub fn New(Index: i32, Number: i32) -> Self
{
    Self { Index, Number }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let Index = Ar.ReadI32()?;
    let Number = Ar.ReadI32()?;

    Ok(Self { Index, Number })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteI32(self.Index)?;
    Ar.WriteI32(self.Number)?;

    Ok(())
}

} // impl FMinimalName

/*
================
FObjectImport
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FObjectImport
{
    pub ClassPackage: FMinimalName,
    pub ClassName: FMinimalName,
    pub OuterIndex: FPackageIndex,
    pub ObjectName: FMinimalName,
    pub PackageName: FMinimalName,
    pub bIsOptional: bool,
}

impl FObjectImport
{

pub fn IsPackage(&self) -> bool
{
    self.OuterIndex.IsNull()
}

pub fn Read(Ar: &mut FBinaryReader, EngineVersion: EEngineVersion) -> Result<Self>
{
    let ClassPackage = FMinimalName::Read(Ar)?;
    let ClassName = FMinimalName::Read(Ar)?;
    let OuterIndex = FPackageIndex::Read(Ar)?;
    let ObjectName = FMinimalName::Read(Ar)?;

    let PackageName: FMinimalName;
    if EngineVersion >= EEngineVersion::UE5_8
    {
        PackageName = FMinimalName::Read(Ar)?;
    }
    else
    {
        PackageName = FMinimalName::default();
    }

    let bIsOptional = Ar.ReadBoolean32()?;

    Ok(Self { ClassPackage, ClassName, OuterIndex, ObjectName, bIsOptional, PackageName })
}

pub fn Write(&self, Ar: &mut FBinaryWriter, EngineVersion: EEngineVersion) -> Result<()>
{
    self.ClassPackage.Write(Ar)?;
    self.ClassName.Write(Ar)?;
    self.OuterIndex.Write(Ar)?;
    self.ObjectName.Write(Ar)?;

    if EngineVersion >= EEngineVersion::UE5_8
    {
        self.PackageName.Write(Ar)?;
    }

    Ar.WriteBoolean32(self.bIsOptional)?;

    Ok(())
}

} // impl FObjectImport

/*
================
FObjectExport
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FObjectExport
{
    pub ClassIndex: FPackageIndex,
    pub SuperIndex: FPackageIndex,
    pub TemplateIndex: FPackageIndex,
    pub OuterIndex: FPackageIndex,
    pub ObjectName: FMinimalName,
    pub ObjectFlags: u32,
    pub SerialSize: i64,
    pub SerialOffset: i64,
    pub bForcedExport: bool,
    pub bNotForClient: bool,
    pub bNotForServer: bool,
    pub PackageGuid: FGuid,
    pub bIsInheritedInstance: bool,
    pub PackageFlags: u32,
    pub bNotAlwaysLoadedForEditorGame: bool,
    pub bIsAsset: bool,
    pub bGeneratePublicHash: bool,
    pub FirstExportDependencyIndex: i32,
    pub SerializeBeforeSerializeDependencies: i32,
    pub CreateBeforeSerializeDependencies: i32,
    pub SerializeBeforeCreateDependencies: i32,
    pub CreateBeforeCreateDependencies: i32,
    pub ScriptSerializationStartOffset: i64,
    pub ScriptSerializationEndOffset: i64,
}

impl FObjectExport
{

pub fn Read(
    Ar: &mut FBinaryReader,
    PackageFileVersion: FPackageFileVersion,
    bUsesUnversionedPropertySerialization: bool
) -> Result<Self>
{
    use EUnrealEngineObjectUE5Version::*;

    let ClassIndex = FPackageIndex::Read(Ar)?;
    let SuperIndex = FPackageIndex::Read(Ar)?;
    let TemplateIndex = FPackageIndex::Read(Ar)?;
    let OuterIndex = FPackageIndex::Read(Ar)?;
    let ObjectName = FMinimalName::Read(Ar)?;
    let ObjectFlags = Ar.ReadU32()?;
    let SerialSize = Ar.ReadI64()?;
    let SerialOffset = Ar.ReadI64()?;

    let bForcedExport = Ar.ReadBoolean32()?;
    let bNotForClient = Ar.ReadBoolean32()?;
    let bNotForServer = Ar.ReadBoolean32()?;

    let PackageGuid: FGuid;
    if PackageFileVersion.FileVersionUE5 < RemoveObjectExportPackageGUID as i32
    {
        PackageGuid = FGuid::Read(Ar)?;
    }
    else
    {
        PackageGuid = FGuid::default();
    }

    let bIsInheritedInstance: bool;
    if PackageFileVersion.FileVersionUE5 >= TrackObjectExportIsInherited as i32
    {
        bIsInheritedInstance = Ar.ReadBoolean32()?;
    }
    else
    {
        bIsInheritedInstance = false;
    }

    let PackageFlags = Ar.ReadU32()?;

    let bNotAlwaysLoadedForEditorGame = Ar.ReadBoolean32()?;
    let bIsAsset = Ar.ReadBoolean32()?;

    let bGeneratePublicHash: bool;
    if PackageFileVersion.FileVersionUE5 >= OptionalResources as i32
    {
        bGeneratePublicHash = Ar.ReadBoolean32()?;
    }
    else
    {
        bGeneratePublicHash = false;
    }

    let FirstExportDependencyIndex = Ar.ReadI32()?;
    let SerializationBeforeSerializationDependencies = Ar.ReadI32()?;
    let CreateBeforeSerializationDependencies = Ar.ReadI32()?;
    let SerializationBeforeCreateDependencies = Ar.ReadI32()?;
    let CreateBeforeCreateDependencies = Ar.ReadI32()?;

    let ScriptSerializationStartOffset: i64;
    let ScriptSerializationEndOffset: i64;
    if PackageFileVersion.FileVersionUE5 >= ScriptSerializationOffset as i32 && !bUsesUnversionedPropertySerialization
    {
        ScriptSerializationStartOffset = Ar.ReadI64()?;
        ScriptSerializationEndOffset = Ar.ReadI64()?;
    }
    else
    {
        ScriptSerializationStartOffset = 0;
        ScriptSerializationEndOffset = 0;
    }

    Ok(Self
    {
        ClassIndex,
        SuperIndex,
        TemplateIndex,
        OuterIndex,
        ObjectName,
        ObjectFlags,
        SerialSize,
        SerialOffset,
        bForcedExport,
        bNotForClient,
        bNotForServer,
        PackageGuid,
        bIsInheritedInstance,
        PackageFlags,
        bNotAlwaysLoadedForEditorGame,
        bIsAsset,
        bGeneratePublicHash,
        FirstExportDependencyIndex,
        SerializeBeforeSerializeDependencies: SerializationBeforeSerializationDependencies,
        CreateBeforeSerializeDependencies: CreateBeforeSerializationDependencies,
        SerializeBeforeCreateDependencies: SerializationBeforeCreateDependencies,
        CreateBeforeCreateDependencies,
        ScriptSerializationStartOffset,
        ScriptSerializationEndOffset,
    })
}

pub fn Write(
    &self,
    Ar: &mut FBinaryWriter,
    PackageFileVersion: FPackageFileVersion,
    bUsesUnversionedPropertySerialization: bool
) -> Result<()>
{
    use EUnrealEngineObjectUE5Version::*;

    self.ClassIndex.Write(Ar)?;
    self.SuperIndex.Write(Ar)?;
    self.TemplateIndex.Write(Ar)?;
    self.OuterIndex.Write(Ar)?;
    self.ObjectName.Write(Ar)?;
    Ar.WriteU32(self.ObjectFlags)?;
    Ar.WriteI64(self.SerialSize)?;
    Ar.WriteI64(self.SerialOffset)?;

    Ar.WriteBoolean32(self.bForcedExport)?;
    Ar.WriteBoolean32(self.bNotForClient)?;
    Ar.WriteBoolean32(self.bNotForServer)?;

    if PackageFileVersion.FileVersionUE5 < RemoveObjectExportPackageGUID as i32
    {
        self.PackageGuid.Write(Ar)?;
    }

    if PackageFileVersion.FileVersionUE5 >= TrackObjectExportIsInherited as i32
    {
        Ar.WriteBoolean32(self.bIsInheritedInstance)?;
    }

    Ar.WriteU32(self.PackageFlags)?;

    Ar.WriteBoolean32(self.bNotAlwaysLoadedForEditorGame)?;
    Ar.WriteBoolean32(self.bIsAsset)?;

    if PackageFileVersion.FileVersionUE5 >= OptionalResources as i32
    {
        Ar.WriteBoolean32(self.bGeneratePublicHash)?;
    }

    Ar.WriteI32(self.FirstExportDependencyIndex)?;
    Ar.WriteI32(self.SerializeBeforeSerializeDependencies)?;
    Ar.WriteI32(self.CreateBeforeSerializeDependencies)?;
    Ar.WriteI32(self.SerializeBeforeCreateDependencies)?;
    Ar.WriteI32(self.CreateBeforeCreateDependencies)?;

    if PackageFileVersion.FileVersionUE5 >= ScriptSerializationOffset as i32 && !bUsesUnversionedPropertySerialization
    {
        Ar.WriteI64(self.ScriptSerializationStartOffset)?;
        Ar.WriteI64(self.ScriptSerializationEndOffset)?;
    }

    Ok(())
}

} // impl FObjectExport

/*
================
FObjectDataResource
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FObjectDataResource
{
    pub Flags: u32,
    pub CookedIndex: u8,
    pub SerialOffset: i64,
    pub DuplicateSerialOffset: i64,
    pub SerialSize: i64,
    pub RawSize: i64,
    pub OuterIndex: FPackageIndex,
    pub LegacyBulkDataFlags: u32,
}

impl FObjectDataResource
{

pub fn Read(Ar: &mut FBinaryReader, Version: EObjectDataResourceVersion) -> Result<Self>
{
    let Flags = Ar.ReadU32()?;

    let CookedIndex: u8;
    if Version >= EObjectDataResourceVersion::AddedCookedIndex
    {
        CookedIndex = Ar.ReadU8()?;
    }
    else
    {
        CookedIndex = 0;
    }

    let SerialOffset = Ar.ReadI64()?;
    let DuplicateSerialOffset = Ar.ReadI64()?;
    let SerialSize = Ar.ReadI64()?;
    let RawSize = Ar.ReadI64()?;
    let OuterIndex = FPackageIndex::Read(Ar)?;
    let LegacyBulkDataFlags = Ar.ReadU32()?;

    Ok(Self
    {
        Flags,
        CookedIndex,
        SerialOffset,
        DuplicateSerialOffset,
        SerialSize,
        RawSize,
        OuterIndex,
        LegacyBulkDataFlags,
    })
}

pub fn Write(&self, Ar: &mut FBinaryWriter, Version: EObjectDataResourceVersion) -> Result<()>
{
    Ar.WriteU32(self.Flags)?;

    if Version >= EObjectDataResourceVersion::AddedCookedIndex
    {
        Ar.WriteU8(self.CookedIndex)?;
    }

    Ar.WriteI64(self.SerialOffset)?;
    Ar.WriteI64(self.DuplicateSerialOffset)?;
    Ar.WriteI64(self.SerialSize)?;
    Ar.WriteI64(self.RawSize)?;
    self.OuterIndex.Write(Ar)?;
    Ar.WriteU32(self.LegacyBulkDataFlags)?;

    Ok(())
}

} // impl FObjectDataResource

/*
================
EObjectDataResourceVersion
================
*/

#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum EObjectDataResourceVersion
{
    #[default]
    Invalid          = 0,
    Initial          = 1,
    AddedCookedIndex = 2,
}

impl EObjectDataResourceVersion
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    match Ar.ReadU32()?
    {
        0 => Ok(Self::Invalid),
        1 => Ok(Self::Initial),
        2 => Ok(Self::AddedCookedIndex),
        Unknown => bail!("Unsupported EObjectDataResourceVersion: {}", Unknown),
    }
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU32(*self as u32)
}

} // impl EObjectDataResourceVersion

/*
================
FCountOffsetPair
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct FCountOffsetPair
{
    pub Count: i32,
    pub Offset: i32,
}

impl FCountOffsetPair
{

pub fn New(Count: usize, Offset: u64) -> Result<Self>
{
    let Count = i32::try_from(Count)?;
    let Offset = i32::try_from(Offset)?;

    Ok(Self { Count, Offset })
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let Count = Ar.ReadI32()?;
    let Offset = Ar.ReadI32()?;

    Ok(Self { Count, Offset })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteI32(self.Count)?;
    Ar.WriteI32(self.Offset)?;

    Ok(())
}

} // impl FCountOffsetPair

/*
================
FGenerationInfo
================
*/

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct FGenerationInfo
{
    pub ExportCount: i32,
    pub NameCount: i32,
}

impl FGenerationInfo
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let ExportCount = Ar.ReadI32()?;
    let NameCount = Ar.ReadI32()?;

    Ok(Self { ExportCount, NameCount })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteI32(self.ExportCount)?;
    Ar.WriteI32(self.NameCount)?;

    Ok(())
}

} // impl FGenerationInfo

/*
================
EPackageFlags
================
*/

#[repr(u32)]
#[derive(Debug, PartialEq)]
pub enum EPackageFlags
{
    Cooked                    = 0x00000200,
    FilterEditorOnly          = 0x80000000,
    UsesUnversionedProperties = 0x00002000,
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
use anyhow::Context;
use rstest::rstest;
use pretty_assertions::assert_eq;
use crate::common::EEngineVersion;
use super::*;

#[rstest]
#[case(EEngineVersion::UE5_2, "tests/UE5_2/M_Flat.uasset")]
#[case(EEngineVersion::UE5_2, "tests/UE5_2/BP_ThirdPersonCharacter.uasset")]
#[case(EEngineVersion::UE5_2, "tests/UE5_2/SM_Test.uasset")]
#[case(EEngineVersion::UE5_3, "tests/UE5_3/T_Blocks_BC1_BC.uasset")]
#[case(EEngineVersion::UE5_3, "tests/UE5_3/BP_ThirdPersonCharacter.uasset")]
#[case(EEngineVersion::UE5_4, "tests/UE5_4/BP_ThirdPersonCharacter.uasset")]
#[case(EEngineVersion::UE5_5, "tests/UE5_5/BP_ThirdPersonCharacter.uasset")]
#[case(EEngineVersion::UE5_6, "tests/UE5_6/BP_ThirdPersonCharacter.uasset")]
#[case(EEngineVersion::UE5_7, "tests/UE5_7/BP_ThirdPersonCharacter.uasset")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/BP_CubeActor.uasset")]
fn TestLegacyPackageHeaderRoundTrip(#[case] EngineVersion: EEngineVersion, #[case] Path: &str) -> Result<()>
{
    let OriginalBytes =  fs::read(Path).with_context(|| format!("Failed to open {:?}", Path))?;
    let mut Reader = FBinaryReader::New(&OriginalBytes);
    let Header = FLegacyPackageHeader::Read(&mut Reader, EngineVersion)?;

    let mut Writer = FBinaryWriter::New();
    Header.Write(&mut Writer, EngineVersion, None)?;
    let NewBytes = Writer.IntoBytes();

    let RoundTripped = FLegacyPackageHeader::Read(&mut FBinaryReader::New(&NewBytes), EngineVersion)?;
    assert_eq!(Header.NameMap, RoundTripped.NameMap);
    assert_eq!(Header.Imports, RoundTripped.Imports);
    assert_eq!(Header.Exports, RoundTripped.Exports);
    assert_eq!(Header.DependsMap, RoundTripped.DependsMap);
    assert_eq!(Header.PreloadDependencies, RoundTripped.PreloadDependencies);
    assert_eq!(Header.DataResources, RoundTripped.DataResources);
    assert_eq!(Header.Summary, RoundTripped.Summary);

    for (Index, (&Byte1, &Byte2)) in OriginalBytes.iter().zip(&NewBytes).enumerate()
    {
        assert_eq!(Byte1, Byte2, "Byte mismatch at index {}", Index);
    }

    assert_eq!(OriginalBytes.len(), NewBytes.len());

    Ok(())
}

} // mod Tests
