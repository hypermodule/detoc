use std::io::SeekFrom;
use std::collections::{BTreeMap, HashMap, HashSet};
use anyhow::{bail, Result};
use crate::io::{FBinaryReader, FBinaryWriter};
use crate::common::{EEngineVersion, EIoContainerHeaderVersion, EMappedNameType, FIoContainerId, FMappedName, FNameMap, FPackageId, FShaderMapHash};

/*
================
FIoContainerHeader
================
*/

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FIoContainerHeader
{
    pub Version: EIoContainerHeaderVersion,
    pub ContainerId: FIoContainerId,
    pub Packages: FStoreEntries,
    pub OptionalSegmentPackageIds: Vec<FPackageId>,
    pub OptionalSegmentStoreEntries: Vec<u8>,
    pub RedirectNameMap: FNameMap,
    pub LocalizedPackages: Vec<FIoContainerHeaderLocalizedPackage>,
    pub PackageRedirects: Vec<FIoContainerHeaderPackageRedirect>,
    pub SoftPackageReferences: Option<FIoContainerHeaderSoftPackageReferences>,
    pub LocalizedSourcePackageIds: HashSet<FPackageId>,
    pub PackageRedirectLookup: HashMap<FPackageId, FPackageId>, // SourcePackageId -> RedirectedPackageId
}

impl FIoContainerHeader
{

pub const MAGIC: u32 = 0x496f436e;

pub fn New(Version: EIoContainerHeaderVersion, ContainerId: FIoContainerId) -> Self
{
    Self
    {
        Version,
        ContainerId,
        RedirectNameMap: FNameMap::Create(EMappedNameType::Container),
        ..Default::default()
    }
}

pub fn FromBytes(Bytes: &[u8], EngineVersion: EEngineVersion) -> Result<Self>
{
    let mut Reader = FBinaryReader::New(Bytes);
    Self::Read(&mut Reader, EngineVersion)
}

pub fn ToBytes(&self, EngineVersion: EEngineVersion) -> Result<Vec<u8>>
{
    let mut Writer = FBinaryWriter::New();
    self.Write(&mut Writer, EngineVersion)?;
    Ok(Writer.IntoBytes())
}

pub fn GetStoreEntry(&self, PackageId: FPackageId) -> Option<&FFilePackageStoreEntry>
{
    self.Packages.Get(PackageId)
}

pub fn LookupPackageRedirect(&self, SourcePackageId: FPackageId) -> Option<FPackageId>
{
    self.PackageRedirectLookup.get(&SourcePackageId).copied()
}

pub fn PackageIds(&self) -> impl Iterator<Item = FPackageId>
{
    self.Packages.PackageIds().copied()
}

pub fn AddPackage(&mut self, PackageId: FPackageId, StoreEntry: FFilePackageStoreEntry)
{
    self.Packages.Add(PackageId, StoreEntry);
}

pub fn AddLocalizedPackage(&mut self, SourcePackageName: &str)
{
    let SourcePackageId = FPackageId::FromName(SourcePackageName);

    if self.LocalizedSourcePackageIds.insert(SourcePackageId)
    {
        let SourcePackageMappedName = self.RedirectNameMap.Store(SourcePackageName);

        let LocalizedPackage = FIoContainerHeaderLocalizedPackage
        {
            SourcePackageId,
            SourcePackageName: SourcePackageMappedName,
        };

        self.LocalizedPackages.push(LocalizedPackage);
    }
}

pub fn AddPackageRedirect(&mut self, SourcePackageName: &str, RedirectPackageId: FPackageId)
{
    let SourcePackageId = FPackageId::FromName(SourcePackageName);
    let SourcePackageMappedName = self.RedirectNameMap.Store(SourcePackageName);

    let Redirect = FIoContainerHeaderPackageRedirect
    {
        SourcePackageId,
        SourcePackageName: SourcePackageMappedName,
        TargetPackageId: RedirectPackageId,
    };

    self.PackageRedirects.push(Redirect);
    self.PackageRedirectLookup.insert(SourcePackageId, RedirectPackageId);
}

pub fn Read(Ar: &mut FBinaryReader, EngineVersion: EEngineVersion) -> Result<Self>
{
    let Signature = Ar.ReadU32()?;
    if Signature != Self::MAGIC
    {
        bail!("Unsupported container header magic: 0x{:08x}", Signature);
    }

    let Version = EIoContainerHeaderVersion::Read(Ar)?;
    let ContainerId = FIoContainerId::Read(Ar)?;

    if Version < EIoContainerHeaderVersion::OptionalSegmentPackages
    {
        let _PackageCount = Ar.ReadU32()?;
    }

    let mut Header = Self::New(Version, ContainerId);

    Header.Packages = FStoreEntries::Read(Ar, Version, EngineVersion)?;

    if Version >= EIoContainerHeaderVersion::OptionalSegmentPackages
    {
        Header.OptionalSegmentPackageIds = Ar.ReadTArray(FPackageId::Read)?;
        Header.OptionalSegmentStoreEntries = Ar.ReadByteTArray()?;
    }

    Header.RedirectNameMap = FNameMap::Read(Ar, EMappedNameType::Container)?;
    Header.LocalizedPackages = Ar.ReadTArray(FIoContainerHeaderLocalizedPackage::Read)?;
    Header.PackageRedirects = Ar.ReadTArray(FIoContainerHeaderPackageRedirect::Read)?;

    Header.LocalizedSourcePackageIds = Header.LocalizedPackages
        .iter()
        .map(|Package| Package.SourcePackageId)
        .collect();

    Header.PackageRedirectLookup = Header.PackageRedirects
        .iter()
        .map(|Redirect| (Redirect.SourcePackageId, Redirect.TargetPackageId))
        .collect();

    if Version >= EIoContainerHeaderVersion::SoftPackageReferences
    {
        let mut bHasSoftPackageReferences = false;

        if Version >= EIoContainerHeaderVersion::SoftPackageReferencesOffset
        {
            let SerialInfo = FIoContainerHeaderSerialInfo::Read(Ar)?;

            if SerialInfo.Size > 0
            {
                bHasSoftPackageReferences = Ar.ReadBoolean32()?;
            }
        }
        else
        {
            bHasSoftPackageReferences = Ar.ReadBoolean32()?;
        }

        if bHasSoftPackageReferences
        {
            let SoftPackageReferences = FIoContainerHeaderSoftPackageReferences::Read(Ar)?;
            Header.SoftPackageReferences = Some(SoftPackageReferences);
        }
    }

    Ok(Header)
}

pub fn Write(&self, Ar: &mut FBinaryWriter, EngineVersion: EEngineVersion) -> Result<()>
{
    Ar.WriteU32(Self::MAGIC)?;
    self.Version.Write(Ar)?;
    self.ContainerId.Write(Ar)?;

    if self.Version < EIoContainerHeaderVersion::OptionalSegmentPackages
    {
        let PackageCount: u32 = self.Packages.PackageCount().try_into()?;
        Ar.WriteU32(PackageCount)?;
    }

    self.Packages.Write(Ar, self.Version, EngineVersion)?;

    if self.Version >= EIoContainerHeaderVersion::OptionalSegmentPackages
    {
        Ar.WriteTArray(&self.OptionalSegmentPackageIds, FPackageId::Write)?;
        Ar.WriteByteTArray(&self.OptionalSegmentStoreEntries)?;
    }

    self.RedirectNameMap.Write(Ar)?;

    Ar.WriteTArray(&self.LocalizedPackages, FIoContainerHeaderLocalizedPackage::Write)?;
    Ar.WriteTArray(&self.PackageRedirects, FIoContainerHeaderPackageRedirect::Write)?;

    if self.Version >= EIoContainerHeaderVersion::SoftPackageReferences
    {
        let bHasOffset = self.Version >= EIoContainerHeaderVersion::SoftPackageReferencesOffset;

        let SerialInfoPos = Ar.Position();
        if bHasOffset
        {
            FIoContainerHeaderSerialInfo::default().Write(Ar)?; // Write placeholder SerialInfo
        }

        let DataPos = Ar.Position();
        Ar.WriteBoolean32(self.SoftPackageReferences.is_some())?;
        if let Some(SoftPackageReferences) = &self.SoftPackageReferences
        {
            SoftPackageReferences.Write(Ar)?;
        }

        // Go back and fill out placeholder SerialInfo
        if bHasOffset
        {
            let EndPos = Ar.Position();
            let SerialInfo = FIoContainerHeaderSerialInfo
            {
                Offset: DataPos.try_into()?,
                Size: (EndPos - DataPos).try_into()?,
            };
            Ar.Seek(SeekFrom::Start(SerialInfoPos))?;
            SerialInfo.Write(Ar)?;
            Ar.Seek(SeekFrom::Start(EndPos))?;
        }
    }

    Ok(())
}

} // impl FIoContainerHeader

/*
================
FStoreEntries
================
*/

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FStoreEntries(BTreeMap<FPackageId, FFilePackageStoreEntry>);

impl FStoreEntries
{

pub fn Get(&self, PackageId: FPackageId) -> Option<&FFilePackageStoreEntry>
{
    self.0.get(&PackageId)
}

pub fn Add(&mut self, PackageId: FPackageId, StoreEntry: FFilePackageStoreEntry)
{
    self.0.insert(PackageId, StoreEntry);
}

pub fn PackageIds(&self) -> impl Iterator<Item = &FPackageId>
{
    self.0.keys()
}

pub fn PackageCount(&self) -> usize
{
    self.0.len()
}

pub fn Read(Ar: &mut FBinaryReader, Version: EIoContainerHeaderVersion, EngineVersion: EEngineVersion) -> Result<Self>
{
    let PackageIds = Ar.ReadTArray(FPackageId::Read)?;

    let BytesCount = Ar.ReadU32()? as usize;
    let mut EntriesAr = FBinaryReader::New(Ar.ReadByteSlice(BytesCount)?);

    let mut Entries = BTreeMap::new();

    for PackageId in PackageIds
    {
        let mut ExportCount = 0;
        let mut ExportBundleCount = 0;

        if Version < EIoContainerHeaderVersion::NoExportInfo
        {
            ExportCount = EntriesAr.ReadI32()?;
            ExportBundleCount = EntriesAr.ReadI32()?;
        }

        let ImportedPackages = EntriesAr.ReadCArrayView(FPackageId::Read)?;
        let ShaderMapHashes = EntriesAr.ReadCArrayView(|Reader| FShaderMapHash::Read(Reader, EngineVersion))?;

        let Entry = FFilePackageStoreEntry
        {
            ExportCount,
            ExportBundleCount,
            ImportedPackages,
            ShaderMapHashes,
        };

        Entries.insert(PackageId, Entry);
    }

    Ok(Self(Entries))
}

pub fn Write(
    &self,
    Ar: &mut FBinaryWriter,
    Version: EIoContainerHeaderVersion,
    EngineVersion: EEngineVersion,
) -> Result<()>
{
    let Entries = &self.0;

    Ar.WriteU32(Entries.len().try_into()?)?;
    for PackageId in Entries.keys()
    {
        PackageId.Write(Ar)?;
    }

    let mut EntriesAr = FBinaryWriter::New();

    // Pass 1: Reserve entry header table
    for Entry in Entries.values()
    {
        if Version < EIoContainerHeaderVersion::NoExportInfo
        {
            EntriesAr.WriteI32(Entry.ExportCount)?;
            EntriesAr.WriteI32(Entry.ExportBundleCount)?;
        }

        EntriesAr.WriteU64(0)?; // Placeholder for ImportedPackages pointer
        EntriesAr.WriteU64(0)?; // Placeholder for ShaderMapHashes pointer
    }

    // Pass 2: Append array payloads and fill in entry headers
    EntriesAr.Seek(SeekFrom::Start(0))?;
    for Entry in Entries.values()
    {
        if Version < EIoContainerHeaderVersion::NoExportInfo
        {
            EntriesAr.Seek(SeekFrom::Current(8))?;
        }

        EntriesAr.WriteCArrayView(&Entry.ImportedPackages, FPackageId::Write)?;
        EntriesAr.WriteCArrayView(&Entry.ShaderMapHashes, |Hash, Writer| Hash.Write(Writer, EngineVersion))?;
    }

    Ar.WriteByteTArray(&EntriesAr.IntoBytes())?;

    Ok(())
}

} // impl FStoreEntries

/*
================
FFilePackageStoreEntry
================
*/

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FFilePackageStoreEntry
{
    // version < EIoContainerHeaderVersion::NoExportInfo
    pub ExportCount: i32,
    pub ExportBundleCount: i32,

    pub ImportedPackages: Vec<FPackageId>,
    pub ShaderMapHashes: Vec<FShaderMapHash>,
}

/*
================
FIoContainerHeaderLocalizedPackage
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FIoContainerHeaderLocalizedPackage
{
    pub SourcePackageId: FPackageId,
    pub SourcePackageName: FMappedName,
}

impl FIoContainerHeaderLocalizedPackage
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let SourcePackageId = FPackageId::Read(Ar)?;
    let SourcePackageName = FMappedName::Read(Ar)?;

    Ok(Self { SourcePackageId, SourcePackageName })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    self.SourcePackageId.Write(Ar)?;
    self.SourcePackageName.Write(Ar)?;

    Ok(())
}

} // impl FIoContainerHeaderLocalizedPackage

/*
================
FIoContainerHeaderPackageRedirect
================
*/

#[derive(Debug, PartialEq, Eq)]
pub struct FIoContainerHeaderPackageRedirect
{
    pub SourcePackageId: FPackageId,
    pub TargetPackageId: FPackageId,
    pub SourcePackageName: FMappedName,
}

impl FIoContainerHeaderPackageRedirect
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let SourcePackageId = FPackageId::Read(Ar)?;
    let TargetPackageId = FPackageId::Read(Ar)?;
    let SourcePackageName = FMappedName::Read(Ar)?;

    Ok(Self { SourcePackageId, TargetPackageId, SourcePackageName })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    self.SourcePackageId.Write(Ar)?;
    self.TargetPackageId.Write(Ar)?;
    self.SourcePackageName.Write(Ar)?;

    Ok(())
}

} // impl FIoContainerHeaderPackageRedirect

/*
================
FIoContainerHeaderSoftPackageReferences
================
*/

#[derive(Debug, PartialEq, Eq)]
pub struct FIoContainerHeaderSoftPackageReferences
{
    pub PackageIds: Vec<FPackageId>,
    pub PackageIndices: Vec<u8>,
}

impl FIoContainerHeaderSoftPackageReferences
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let PackageIds = Ar.ReadTArray(FPackageId::Read)?;
    let PackageIndices = Ar.ReadByteTArray()?;

    Ok(Self { PackageIds, PackageIndices })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteTArray(&self.PackageIds, FPackageId::Write)?;
    Ar.WriteByteTArray(&self.PackageIndices)?;

    Ok(())
}

} // impl FIoContainerHeaderSoftPackageReferences

/*
================
FIoContainerHeaderSerialInfo
================
*/

#[derive(Debug, PartialEq, Default)]
struct FIoContainerHeaderSerialInfo
{
    pub Offset: i64,
    pub Size: i64,
}

impl FIoContainerHeaderSerialInfo
{

pub fn Read(Ar: &mut FBinaryReader) -> Result<Self>
{
    let Offset = Ar.ReadI64()?;
    let Size = Ar.ReadI64()?;

    Ok(Self { Offset, Size })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    Ar.WriteI64(self.Offset)?;
    Ar.WriteI64(self.Size)?;

    Ok(())
}

} // impl FIoContainerHeaderSerialInfo

/*
================
Serialization helpers
================
*/

impl FBinaryReader<'_>
{

fn ReadCArrayView<T, F>(&mut self, ReadElem: F) -> Result<Vec<T>>
where
    F: FnMut(&mut Self) -> Result<T>
{
    let ViewPos = self.Position();
    let ArrayNum = self.ReadU32()? as usize;
    let OffsetFromThis = self.ReadU32()? as u64;

    if ArrayNum == 0
    {
        return Ok(Vec::new());
    }

    let SavedPos = self.Position();
    self.Seek(SeekFrom::Start(ViewPos + OffsetFromThis))?;
    let Elements = self.ReadArray(ArrayNum, ReadElem)?;
    self.Seek(SeekFrom::Start(SavedPos))?;
    Ok(Elements)
}

} // impl BinaryReader<'_>

impl FBinaryWriter
{

fn WriteCArrayView<T, F>(&mut self, Slice: &[T], WriteElem: F) -> Result<()>
where
    F: FnMut(&T, &mut Self) -> Result<()>,
{
    if Slice.is_empty()
    {
        self.WriteU32(0)?;
        self.WriteU32(0)?;
        return Ok(());
    }

    let ViewPos = self.Position();
    let DataPos = self.Seek(SeekFrom::End(0))?;
    self.WriteArray(Slice, WriteElem)?;
    self.Seek(SeekFrom::Start(ViewPos))?;
    self.WriteU32(Slice.len().try_into()?)?;
    self.WriteU32((DataPos - ViewPos).try_into()?)?;

    Ok(())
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
use rstest::rstest;
use super::*;

#[rstest]
#[case(EEngineVersion::UE5_0, "tests/UE5_0/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_2, "tests/UE5_2/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_3, "tests/UE5_3/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_4, "tests/UE5_4/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_5, "tests/UE5_5/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_6, "tests/UE5_6/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_7, "tests/UE5_7/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/ContainerHeader_1.bin")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/ContainerHeader_2.bin")]
fn TestContainerHeaderRoundTrip(
    #[case] EngineVersion: EEngineVersion,
    #[case] ContainerHeaderPath: &str
) -> Result<()>
{
    let OriginalContainerHeaderBytes = fs::read(ContainerHeaderPath)?;
    let Header = FIoContainerHeader::FromBytes(&OriginalContainerHeaderBytes, EngineVersion)?;
    let NewContainerHeaderBytes = Header.ToBytes(EngineVersion)?;

    assert_eq!(OriginalContainerHeaderBytes, NewContainerHeaderBytes);

    Ok(())
}

} // mod Tests
