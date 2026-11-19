use std::borrow::Cow;
use std::collections::HashMap;
use anyhow::{bail, Result, Context};
use crate::io::{BinaryReader, BinaryWriter};
use crate::common::{EUnrealEngineObjectUE5Version, FCustomVersion, FGuid};
use crate::common::{FPackageFileVersion, FPackageIndex, SplitNameWithNumber};

/*
================
FLegacyPackageFileSummary
================
*/

// TODO

/*
================
FLegacyPackageVersioningInfo
================
*/

#[derive(Debug, Clone, Default)]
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

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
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

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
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

#[derive(Debug, Clone, Default)]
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

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    let EngineMajor = Ar.ReadU16()?;
    let EngineMinor = Ar.ReadU16()?;
    let EnginePatch = Ar.ReadU16()?;
    let ChangeList = Ar.ReadU32()?;
    let Branch = Ar.ReadFString()?;

    Ok(Self { EngineMajor, EngineMinor, EnginePatch, ChangeList, Branch })
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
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

#[derive(Debug, Clone, Default)]
pub struct FLegacyNameMap
{
    Names: Vec<String>,
    NameLookup: HashMap<String, usize>,
}

impl FLegacyNameMap
{

pub fn CreateFromNames(Names: Vec<String>) -> Self
{
    let mut NameLookup = HashMap::with_capacity(Names.len());

    for (Index, Name) in Names.iter().cloned().enumerate()
    {
        NameLookup.insert(Name, Index);
    }

    Self { Names, NameLookup }
}

pub fn Num(&self) -> usize
{
    self.Names.len()
}

pub fn Resolve(&self, Name: FMinimalName) -> Result<Cow<'_, str>>
{
    let Text = usize::try_from(Name.Index)
        .ok()
        .and_then(|Index| self.Names.get(Index))
        .with_context(|| format!("Invalid FName index: {}", Name.Index))?;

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

    let Index = self.Names.len();
    self.Names.push(Name.to_string());
    self.NameLookup.insert(Name.to_string(), Index);

    FMinimalName::New(Index as i32, Number as i32)
}

pub fn CopyRawNames(&self) -> Vec<String>
{
    self.Names.clone()
}

pub fn Read(Ar: &mut BinaryReader, NameCount: usize) -> Result<Self>
{
    let mut Names = Vec::with_capacity(NameCount);
    let mut NameLookup = HashMap::with_capacity(NameCount);

    for Index in 0..NameCount
    {
        let Name = Ar.ReadFString()?;
        let _NonCasePreservingHash = Ar.ReadU16()?;
        let _CasePreservingHash = Ar.ReadU16()?;

        Names.push(Name.clone());
        NameLookup.insert(Name, Index);
    }

    Ok(Self { Names, NameLookup })
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
{
    for Name in &self.Names
    {
        Ar.WriteFString(Name)?;
        Ar.WriteU16(0)?; // NonCasePreservingHash
        Ar.WriteU16(0)?; // CasePreservingHash
    }

    Ok(())
}

} // impl FLegacyNameMap


/*
================
FMinimalName
================
*/

#[derive(Debug, Copy, Clone, Default)]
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

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    let Index = Ar.ReadI32()?;
    let Number = Ar.ReadI32()?;

    Ok(Self { Index, Number })
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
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

#[derive(Debug, Clone)]
pub struct FObjectImport
{
    pub ClassPackage: FMinimalName,
    pub ClassName: FMinimalName,
    pub OuterIndex: FPackageIndex,
    pub ObjectName: FMinimalName,
    pub bIsOptional: bool,
}

impl FObjectImport
{

pub fn Read(Ar: &mut BinaryReader, PackageFileVersion: FPackageFileVersion) -> Result<Self>
{
    let ClassPackage = FMinimalName::Read(Ar)?;
    let ClassName = FMinimalName::Read(Ar)?;
    let OuterIndex = FPackageIndex::Read(Ar)?;
    let ObjectName = FMinimalName::Read(Ar)?;

    let bIsOptional: bool;
    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::OptionalResources as i32
    {
        bIsOptional = Ar.ReadBoolean32()?;
    }
    else
    {
        bIsOptional = false;
    }

    Ok(Self { ClassPackage, ClassName, OuterIndex, ObjectName, bIsOptional })
}

pub fn Write(&self, Ar: &mut BinaryWriter, PackageFileVersion: FPackageFileVersion) -> Result<()>
{
    self.ClassPackage.Write(Ar)?;
    self.ClassName.Write(Ar)?;
    self.OuterIndex.Write(Ar)?;
    self.ObjectName.Write(Ar)?;

    if PackageFileVersion.FileVersionUE5 >= EUnrealEngineObjectUE5Version::OptionalResources as i32
    {
        Ar.WriteBoolean32(self.bIsOptional)?;
    }

    Ok(())
}

} // impl FObjectImport

/*
================
FObjectExport
================
*/

#[derive(Debug, Clone)]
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
    pub SerializationBeforeSerializationDependencies: i32,
    pub CreateBeforeSerializationDependencies: i32,
    pub SerializationBeforeCreateDependencies: i32,
    pub CreateBeforeCreateDependencies: i32,
    pub ScriptSerializationStartOffset: i64,
    pub ScriptSerializationEndOffset: i64,
}

impl FObjectExport
{

pub fn Read(
    Ar: &mut BinaryReader,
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
        SerializationBeforeSerializationDependencies,
        CreateBeforeSerializationDependencies,
        SerializationBeforeCreateDependencies,
        CreateBeforeCreateDependencies,
        ScriptSerializationStartOffset,
        ScriptSerializationEndOffset,
    })
}

pub fn Write(
    &self,
    Ar: &mut BinaryWriter,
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
    Ar.WriteI32(self.SerializationBeforeSerializationDependencies)?;
    Ar.WriteI32(self.CreateBeforeSerializationDependencies)?;
    Ar.WriteI32(self.SerializationBeforeCreateDependencies)?;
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

#[derive(Debug, Clone)]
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

pub fn Read(Ar: &mut BinaryReader, Version: EObjectDataResourceVersion) -> Result<Self>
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

pub fn Write(&self, Ar: &mut BinaryWriter, Version: EObjectDataResourceVersion) -> Result<()>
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
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum EObjectDataResourceVersion
{
    Invalid          = 0,
    Initial          = 1,
    AddedCookedIndex = 2,
}

impl EObjectDataResourceVersion
{

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    match Ar.ReadU32()?
    {
        0 => Ok(Self::Invalid),
        1 => Ok(Self::Initial),
        2 => Ok(Self::AddedCookedIndex),
        Unknown => bail!("Unsupported EObjectDataResourceVersion: {}", Unknown),
    }
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
{
    Ar.WriteU32(*self as u32)
}

} // impl EObjectDataResourceVersion

/*
================
FCountOffsetPair
================
*/

#[derive(Debug, Copy, Clone, Default)]
pub struct FCountOffsetPair
{
    pub Count: i32,
    pub Offset: i32,
}

impl FCountOffsetPair
{

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    let Count = Ar.ReadI32()?;
    let Offset = Ar.ReadI32()?;

    Ok(Self { Count, Offset })
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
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

#[derive(Debug, Copy, Clone, Default)]
pub struct FGenerationInfo
{
    pub ExportCount: i32,
    pub NameCount: i32,
}

impl FGenerationInfo
{

pub fn Read(Ar: &mut BinaryReader) -> Result<Self>
{
    let ExportCount = Ar.ReadI32()?;
    let NameCount = Ar.ReadI32()?;

    Ok(Self { ExportCount, NameCount })
}

pub fn Write(&self, Ar: &mut BinaryWriter) -> Result<()>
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
