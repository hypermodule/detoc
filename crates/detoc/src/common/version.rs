use std::fmt::{Display, Formatter};
use anyhow::{Result, bail};
use crate::common::FGuid;
use crate::io::{FBinaryReader, FBinaryWriter};

/*
================
EEngineVersion
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EEngineVersion
{
    UE5_0,
    UE5_1,
    UE5_2,
    UE5_3,
    UE5_4,
    UE5_5,
    UE5_6,
    UE5_7,
    UE5_8,
}

impl EEngineVersion
{

pub const ALL: [EEngineVersion; 9] = [
    EEngineVersion::UE5_0,
    EEngineVersion::UE5_1,
    EEngineVersion::UE5_2,
    EEngineVersion::UE5_3,
    EEngineVersion::UE5_4,
    EEngineVersion::UE5_5,
    EEngineVersion::UE5_6,
    EEngineVersion::UE5_7,
    EEngineVersion::UE5_8,
];

pub const fn ToString(self) -> &'static str
{
    match self
    {
        EEngineVersion::UE5_0 => "UE5_0",
        EEngineVersion::UE5_1 => "UE5_1",
        EEngineVersion::UE5_2 => "UE5_2",
        EEngineVersion::UE5_3 => "UE5_3",
        EEngineVersion::UE5_4 => "UE5_4",
        EEngineVersion::UE5_5 => "UE5_5",
        EEngineVersion::UE5_6 => "UE5_6",
        EEngineVersion::UE5_7 => "UE5_7",
        EEngineVersion::UE5_8 => "UE5_8",
    }
}

pub fn TocVersion(self) -> EIoStoreTocVersion
{
    use EEngineVersion::*;

    match self
    {
        UE5_0 => EIoStoreTocVersion::PerfectHashWithOverflow,
        UE5_1 => EIoStoreTocVersion::PerfectHashWithOverflow,
        UE5_2 => EIoStoreTocVersion::PerfectHashWithOverflow,
        UE5_3 => EIoStoreTocVersion::PerfectHashWithOverflow,
        UE5_4 => EIoStoreTocVersion::OnDemandMetaData,
        UE5_5 => EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash,
        UE5_6 => EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash,
        UE5_7 => EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash,
        UE5_8 => EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash,
    }
}

pub fn ContainerHeaderVersion(self) -> EIoContainerHeaderVersion
{
    use EEngineVersion::*;

    match self
    {
        UE5_0 => EIoContainerHeaderVersion::LocalizedPackages,
        UE5_1 => EIoContainerHeaderVersion::OptionalSegmentPackages,
        UE5_2 => EIoContainerHeaderVersion::OptionalSegmentPackages,
        UE5_3 => EIoContainerHeaderVersion::NoExportInfo,
        UE5_4 => EIoContainerHeaderVersion::NoExportInfo,
        UE5_5 => EIoContainerHeaderVersion::SoftPackageReferences,
        UE5_6 => EIoContainerHeaderVersion::SoftPackageReferencesOffset,
        UE5_7 => EIoContainerHeaderVersion::SoftPackageReferencesOffset,
        UE5_8 => EIoContainerHeaderVersion::SoftPackageReferencesOffset,
    }
}

pub fn PackageFileVersion(self) -> FPackageFileVersion
{
    use EEngineVersion::*;

    let FileVersionUE5 = match self
    {
        UE5_0 => EUnrealEngineObjectUE5Version::LargeWorldCoordinates,
        UE5_1 => EUnrealEngineObjectUE5Version::AddSoftObjectPathList,
        UE5_2 => EUnrealEngineObjectUE5Version::DataResources,
        UE5_3 => EUnrealEngineObjectUE5Version::DataResources,
        UE5_4 => EUnrealEngineObjectUE5Version::PropertyTagCompleteTypeName,
        UE5_5 => EUnrealEngineObjectUE5Version::AssetRegistryPackageBuildDependencies,
        UE5_6 => EUnrealEngineObjectUE5Version::OsSubObjectShadowSerialization,
        UE5_7 => EUnrealEngineObjectUE5Version::ImportTypeHierarchies,
        UE5_8 => EUnrealEngineObjectUE5Version::ImportTypeHierarchies,
    };

    FPackageFileVersion::New(FileVersionUE5)
}

pub fn FromString(Value: &str) -> Result<Self>
{
    match Value.to_ascii_uppercase().as_str()
    {
        "UE5_0" => Ok(EEngineVersion::UE5_0),
        "UE5_1" => Ok(EEngineVersion::UE5_1),
        "UE5_2" => Ok(EEngineVersion::UE5_2),
        "UE5_3" => Ok(EEngineVersion::UE5_3),
        "UE5_4" => Ok(EEngineVersion::UE5_4),
        "UE5_5" => Ok(EEngineVersion::UE5_5),
        "UE5_6" => Ok(EEngineVersion::UE5_6),
        "UE5_7" => Ok(EEngineVersion::UE5_7),
        "UE5_8" => Ok(EEngineVersion::UE5_8),
        _ => bail!("Unsupported engine version: '{}'", Value),
    }
}

pub fn ShaderMapHashSize(self) -> usize
{
    use EEngineVersion::*;

    match self
    {
        UE5_0 | UE5_1 | UE5_2 | UE5_3 | UE5_4 | UE5_5 | UE5_6 | UE5_7 => 20,
        UE5_8 => 8,
    }
}

} // impl EEngineVersion

impl Display for EEngineVersion
{

fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result
{
    f.write_str(self.ToString())
}

} // impl Display for EEngineVersion

/*
================
EIoStoreTocVersion
================
*/

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum EIoStoreTocVersion
{
    #[default]
    Invalid                      = 0,
    PerfectHashWithOverflow      = 5,
    OnDemandMetaData             = 6,
    RemovedOnDemandMetaData      = 7,
    ReplaceIoChunkHashWithIoHash = 8,
}

impl EIoStoreTocVersion
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    match Ar.ReadU8()?
    {
        0 => Ok(EIoStoreTocVersion::Invalid),
        5 => Ok(EIoStoreTocVersion::PerfectHashWithOverflow),
        6 => Ok(EIoStoreTocVersion::OnDemandMetaData),
        7 => Ok(EIoStoreTocVersion::RemovedOnDemandMetaData),
        8 => Ok(EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash),
        Unknown => bail!("Unsupported EIoStoreTocVersion: {Unknown}"),
    }
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU8(*self as u8)
}

} // impl EIoStoreTocVersion

/*
================
EIoContainerHeaderVersion
================
*/

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum EIoContainerHeaderVersion
{
    #[default]
    Invalid                     = -1,
    LocalizedPackages           = 1,
    OptionalSegmentPackages     = 2,
    NoExportInfo                = 3,
    SoftPackageReferences       = 4,
    SoftPackageReferencesOffset = 5,
}

impl EIoContainerHeaderVersion
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    match Ar.ReadI32()?
    {
        1 => Ok(EIoContainerHeaderVersion::LocalizedPackages),
        2 => Ok(EIoContainerHeaderVersion::OptionalSegmentPackages),
        3 => Ok(EIoContainerHeaderVersion::NoExportInfo),
        4 => Ok(EIoContainerHeaderVersion::SoftPackageReferences),
        5 => Ok(EIoContainerHeaderVersion::SoftPackageReferencesOffset),
        Unknown => bail!("Unsupported EIoContainerHeaderVersion: {Unknown}"),
    }
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteI32(*self as i32)
}

} // impl EIoContainerHeaderVersion

/*
================
EZenPackageVersion
================
*/

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum EZenPackageVersion
{
    #[default]
    Initial              = 0,
    DataResourceTable    = 1,
    ImportedPackageNames = 2,
    ExportDependencies   = 3,
}

impl EZenPackageVersion
{

pub fn Infer(ContainerHeaderVersion: EIoContainerHeaderVersion, PackageFileVersion: FPackageFileVersion) -> Self
{
    // UE 5.0 and 5.1
    if PackageFileVersion.FileVersionUE5 <=  EUnrealEngineObjectUE5Version::AddSoftObjectPathList as i32
    {
        EZenPackageVersion::Initial
    }
    else if PackageFileVersion.FileVersionUE5 <= EUnrealEngineObjectUE5Version::DataResources as i32
    {
        if ContainerHeaderVersion < EIoContainerHeaderVersion::NoExportInfo // UE 5.2
        {
            EZenPackageVersion::DataResourceTable
        }
        else // UE 5.3
        {
            EZenPackageVersion::ExportDependencies
        }
    }
    else // UE 5.4+
    {
        EZenPackageVersion::ExportDependencies
    }
}

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    match Ar.ReadU32()?
    {
        0 => Ok(EZenPackageVersion::Initial),
        1 => Ok(EZenPackageVersion::DataResourceTable),
        2 => Ok(EZenPackageVersion::ImportedPackageNames),
        3 => Ok(EZenPackageVersion::ExportDependencies),
        Unknown => bail!("Unsupported EZenPackageVersion: {Unknown}"),
    }
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteU32(*self as u32)
}

} // impl EZenPackageVersion

/*
================
FPackageFileVersion
================
*/

#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub struct FPackageFileVersion
{
    pub FileVersionUE4: i32,
    pub FileVersionUE5: i32,
}

impl FPackageFileVersion
{

fn New(FileVersionUE5: EUnrealEngineObjectUE5Version) -> Self
{
    Self
    {
        FileVersionUE4: EUnrealEngineObjectUE4Version::CorrectLicenseeFlag as i32,
        FileVersionUE5: FileVersionUE5 as i32,
    }
}

pub fn IsUE5(&self) -> bool
{
    self.FileVersionUE4 == EUnrealEngineObjectUE4Version::CorrectLicenseeFlag as i32 &&
        self.FileVersionUE5 >= EUnrealEngineObjectUE5Version::InitialVersion as i32
}
    
pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let FileVersionUE4 = Ar.ReadI32()?;
    let FileVersionUE5 = Ar.ReadI32()?;

    Ok(Self { FileVersionUE4, FileVersionUE5 })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteI32(self.FileVersionUE4)?;
    Ar.WriteI32(self.FileVersionUE5)?;

    Ok(())
}

} // impl FPackageFileVersion

impl Display for FPackageFileVersion
{

fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "(UE4: {}, UE5: {})", self.FileVersionUE4, self.FileVersionUE5)
}

} // impl Display for FPackageFileVersion

/*
================
EUnrealEngineObjectUE5Version
================
*/

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EUnrealEngineObjectUE5Version
{
    InitialVersion                                  = 1000,
    NamesReferencedFromExportData                   = 1001,
    PayloadTOC                                      = 1002,
    OptionalResources                               = 1003,
    LargeWorldCoordinates                           = 1004,
    RemoveObjectExportPackageGUID                   = 1005,
    TrackObjectExportIsInherited                    = 1006,
    FSoftObjectPathRemoveAssetPathNames             = 1007,
    AddSoftObjectPathList                           = 1008,
    DataResources                                   = 1009,
    ScriptSerializationOffset                       = 1010,
    PropertyTagExtensionAndOverridableSerialization = 1011,
    PropertyTagCompleteTypeName                     = 1012,
    AssetRegistryPackageBuildDependencies           = 1013,
    MetadataSerializationOffset                     = 1014,
    VerseCells                                      = 1015,
    PackageSavedHash                                = 1016,
    OsSubObjectShadowSerialization                  = 1017,
    ImportTypeHierarchies                           = 1018,
}

/*
================
EUnrealEngineObjectUE4Version
================
*/

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EUnrealEngineObjectUE4Version
{
    CorrectLicenseeFlag = 522,
}

/*
================
FCustomVersion
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FCustomVersion
{
    pub Key: FGuid,
    pub Version: i32,
}

impl FCustomVersion
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let Key = FGuid::Read(Ar)?;
    let Version = Ar.ReadI32()?;

    Ok(Self { Key, Version })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    self.Key.Write(Ar)?;
    Ar.WriteI32(self.Version)?;

    Ok(())
}

} // impl FCustomVersion
