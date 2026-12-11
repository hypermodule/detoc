use std::collections::HashMap;
use std::fs;
use std::path::Path;
use anyhow::{Result, Context};
use blake3::Hasher as Blake3;
use crate::io::{FAesKey, FBinaryReader, FBinaryWriter, ECompressionMethod};
use crate::toc::{FIoStoreTocCompressedBlockEntry, FIoDirectoryIndexResource, FIoOffsetAndLength};
use crate::toc::{FIoStoreTocEntryMeta, FIoStoreTocHeader, EIoContainerFlags};
use crate::common::{EIoStoreTocVersion, FGuid, FIoChunkHash, FIoChunkId, FIoContainerId, FSHAHash};

/*
================
FIoStoreTocResource
================
*/

pub type TocEntryIndex = usize; // u32

#[derive(Debug, Default)]
pub struct FIoStoreTocResource
{
    // Serialized members
    //pub Header: FIoStoreTocHeader, // Don't store, because we need to reconstruct it at write time
    pub ChunkIds: Vec<FIoChunkId>,
    pub ChunkOffsetLengths: Vec<FIoOffsetAndLength>,
    pub ChunkPerfectHashSeeds: Vec<i32>,
    pub ChunkIndicesWithoutPerfectHash: Vec<i32>,
    pub CompressionBlocks: Vec<FIoStoreTocCompressedBlockEntry>,
    pub CompressionMethods: Vec<ECompressionMethod>,
    pub Signatures: Option<FTocSignatures>,
    pub DirectoryIndex: FIoDirectoryIndexResource,
    pub ChunkMetas: Vec<FIoStoreTocEntryMeta>,
    pub OnDemandMeta: Option<FTocOnDemandMeta>,

    // Serialized in header (extrinsic fields)
    pub Version: EIoStoreTocVersion,
    pub ContainerId: FIoContainerId,
    pub CompressionBlockSize: u32,
    pub PartitionSize: u64,
    pub PartitionCount: u32,
    pub EncryptionKeyGuid: FGuid,
    pub ContainerFlags: EIoContainerFlags,

    // Not serialized
    pub FileMap: HashMap<TocEntryIndex, String>,
    pub ChunkIdMap: HashMap<FIoChunkId, TocEntryIndex>,
    pub EncryptionKey: Option<FAesKey>,
}

impl FIoStoreTocResource
{

pub const DEFAULT_BLOCK_SIZE: u32 = 0x10000; // 64 KiB

pub const DEFAULT_MOUNT_POINT: &str = "../../../";

pub fn New(Version: EIoStoreTocVersion, ContainerId: FIoContainerId, MountPoint: &str) -> Self
{
    Self
    {
        Version,
        ContainerId,
        CompressionBlockSize: Self::DEFAULT_BLOCK_SIZE,
        PartitionCount: 1,
        PartitionSize: u64::MAX,
        DirectoryIndex: FIoDirectoryIndexResource::New(MountPoint),
        ..Default::default()
    }
}

pub fn HashContainerContents(&self) -> FIoContainerId
{
    let mut Hasher = Blake3::new();
    Hasher.update(&self.ContainerId.Raw().to_le_bytes());

    for Meta in &self.ChunkMetas
    {
        Hasher.update(Meta.ChunkHash.AsBytes::<20>());
    }

    let mut ContentHash = [0u8; 8];
    Hasher.finalize_xof().fill(&mut ContentHash);
    FIoContainerId::FromRaw(u64::from_le_bytes(ContentHash))
}

pub fn AddChunkEntry(
    &mut self,
    ChunkId: FIoChunkId,
    OffsetAndLength: FIoOffsetAndLength,
    Meta: FIoStoreTocEntryMeta,
    Path: Option<&str>
) -> Result<TocEntryIndex>
{
    let EntryIndex = self.ChunkIds.len();

    if let Some(Path) = Path
    {
        let MountPoint = self.DirectoryIndex.MountPoint();
        let RelPath = Path
            .strip_prefix(MountPoint)
            .with_context(|| format!("Path {} does not start with mount point {}", Path, MountPoint))?;

        self.DirectoryIndex.AddFile(RelPath, EntryIndex.try_into()?);
        self.FileMap.insert(EntryIndex, RelPath.to_string());
    }

    self.ChunkIds.push(ChunkId);
    self.ChunkOffsetLengths.push(OffsetAndLength);
    self.ChunkMetas.push(Meta);
    self.ChunkIdMap.insert(ChunkId, EntryIndex);

    Ok(EntryIndex)
}

pub fn AddCompressionMethod(&mut self, Method: ECompressionMethod) -> Result<u8>
{
    if let Some(Index) = self.CompressionMethods.iter().position(|&Existing| Existing == Method)
    {
        return Ok((Index + 1).try_into()?);
    }

    self.CompressionMethods.push(Method);
    Ok(self.CompressionMethods.len().try_into()?)
}

pub fn ReadFromFile<P: AsRef<Path>>(Path: P, AesKeys: &HashMap<FGuid, FAesKey>) -> Result<Self>
{
    let Bytes = fs::read(&Path)
        .with_context(|| format!("Failed to read file '{}'", Path.as_ref().display()))?;
    
    Self::FromBytes(&Bytes, AesKeys)
}

pub fn FromBytes(Bytes: &[u8], AesKeys: &HashMap<FGuid, FAesKey>) -> Result<Self>
{
    let mut Reader = FBinaryReader::New(Bytes);
    Self::Read(&mut Reader, AesKeys)
}

pub fn ToBytes(&self) -> Result<Vec<u8>>
{
    let mut Writer = FBinaryWriter::New();
    self.Write(&mut Writer)?;
    Ok(Writer.IntoBytes())
}

pub fn MountedPath(&self, ChunkId: &FIoChunkId) -> Option<String>
{
    let Index = self.ChunkIdMap.get(ChunkId)?;
    let Path = self.FileMap.get(Index)?;
    let MountPoint = self.DirectoryIndex.MountPoint();

    let mut Result = String::with_capacity(MountPoint.len() + Path.len() + 1);
    Result.push_str(MountPoint);
    if !Result.is_empty() && !Result.ends_with('/')
    {
        Result.push('/');
    }
    Result.push_str(Path);

    Some(Result)
}

pub fn CompressionMethod(&self, CompressionMethodIndex: usize) -> Option<ECompressionMethod>
{
    if CompressionMethodIndex == 0
    {
        None
    }
    else
    {
        Some(self.CompressionMethods[CompressionMethodIndex - 1])
    }
}

pub fn Read(Ar: &mut FBinaryReader, AesKeys: &HashMap<FGuid, FAesKey>) -> Result<Self>
{
    let Header = FIoStoreTocHeader::Read(Ar)?;

    let ChunkIds = Ar.ReadArray(Header.TocEntryCount as usize, FIoChunkId::Read)?;

    let ChunkOffsetLengths = Ar.ReadArray(Header.TocEntryCount as usize, FIoOffsetAndLength::Read)?;

    let ChunkPerfectHashSeeds =
        Ar.ReadArray(Header.TocChunkPerfectHashSeedsCount as usize, FBinaryReader::ReadI32)?;

    let ChunkIndicesWithoutPerfectHash =
        Ar.ReadArray(Header.TocChunksWithoutPerfectHashCount as usize, FBinaryReader::ReadI32)?;

    let CompressionBlocks =
        Ar.ReadArray(Header.TocCompressedBlockEntryCount as usize, FIoStoreTocCompressedBlockEntry::Read)?;

    let CompressionMethods = Ar.ReadArray(Header.CompressionMethodNameCount as usize, |Reader| {
        let Name = Reader.ReadNullPaddedUtf8String(Header.CompressionMethodNameLength as usize)?;
        ECompressionMethod::FromString(&Name)
    })?;

    let mut Signatures = None;
    if Header.ContainerFlags.contains(EIoContainerFlags::Signed)
    {
        Signatures = Some(FTocSignatures::Read(Ar, Header.TocCompressedBlockEntryCount)?);
    }

    // TODO: Make DirectoryIndex read conditional on EIoContainerFlags::Indexed

    let mut EncryptionKey = None;
    let mut DirectoryIndexBytes = Ar.ReadBytes(Header.DirectoryIndexSize as usize)?;
    if Header.ContainerFlags.contains(EIoContainerFlags::Encrypted)
    {
        if let Some(AesKey) = AesKeys.get(&Header.EncryptionKeyGuid)
        {
            AesKey.Decrypt(&mut DirectoryIndexBytes);
            EncryptionKey = Some(AesKey.clone());
        }
    }

    let DirectoryIndex = FIoDirectoryIndexResource::FromBytes(&DirectoryIndexBytes).with_context(|| {
        if Header.ContainerFlags.contains(EIoContainerFlags::Encrypted) && EncryptionKey.is_none()
        {
            format!(
                "Failed to parse directory index (missing AES key for GUID {})",
                Header.EncryptionKeyGuid
            )
        }
        else
        {
            "Failed to parse directory index".to_string()
        }
    })?;

    let ChunkMetas = Ar.ReadArray(Header.TocEntryCount as usize, |R| {
        FIoStoreTocEntryMeta::Read(R, Header.Version)
    })?;

    let mut OnDemandMeta = None;
    if Header.Version == EIoStoreTocVersion::OnDemandMetaData &&
        Header.ContainerFlags.contains(EIoContainerFlags::OnDemand)
    {
        OnDemandMeta =
            Some(FTocOnDemandMeta::Read(Ar, Header.TocEntryCount, Header.TocCompressedBlockEntryCount)?);
    }

    let mut FileMap = HashMap::new();
    DirectoryIndex.ForEachFile(|Path, UserData| { FileMap.insert(UserData as TocEntryIndex, Path); });

    let ChunkIdMap: HashMap<FIoChunkId, TocEntryIndex> =
        ChunkIds.iter().enumerate().map(|(Index, &ChunkId)| (ChunkId, Index)).collect();

    Ok(Self
    {
        ChunkIds,
        ChunkOffsetLengths,
        ChunkPerfectHashSeeds,
        ChunkIndicesWithoutPerfectHash,
        CompressionBlocks,
        CompressionMethods,
        Signatures,
        DirectoryIndex,
        ChunkMetas,
        OnDemandMeta,

        Version: Header.Version,
        ContainerId: Header.ContainerId,
        CompressionBlockSize: Header.CompressionBlockSize,
        PartitionSize: Header.PartitionSize,
        PartitionCount: Header.PartitionCount,
        EncryptionKeyGuid: Header.EncryptionKeyGuid,
        ContainerFlags: Header.ContainerFlags,

        FileMap,
        ChunkIdMap,
        EncryptionKey,
    })
}

pub fn Write(&self, Ar: &mut FBinaryWriter) -> Result<()>
{
    let mut ContainerFlags = EIoContainerFlags::Indexed;
    if !self.CompressionMethods.is_empty()
    {
        ContainerFlags |= EIoContainerFlags::Compressed;
    }

    let DirectoryIndexBytes = self.DirectoryIndex.ToBytes()?;

    let Header = FIoStoreTocHeader
    {
        TocMagic: FIoStoreTocHeader::MAGIC,
        Version: self.Version,
        Reserved0: 0,
        Reserved1: 0,
        TocHeaderSize: FIoStoreTocHeader::TOC_HEADER_SIZE,
        TocEntryCount: self.ChunkIds.len().try_into()?,
        TocCompressedBlockEntryCount: self.CompressionBlocks.len().try_into()?,
        TocCompressedBlockEntrySize: FIoStoreTocCompressedBlockEntry::SIZE,
        CompressionMethodNameCount: self.CompressionMethods.len().try_into()?,
        CompressionMethodNameLength: ECompressionMethod::NAME_LENGTH.try_into()?,
        CompressionBlockSize: self.CompressionBlockSize,
        DirectoryIndexSize: DirectoryIndexBytes.len().try_into()?,
        PartitionCount: self.PartitionCount,
        ContainerId: self.ContainerId,
        EncryptionKeyGuid: FGuid::default(),
        ContainerFlags,
        Reserved3: 0,
        Reserved4: 0,
        TocChunkPerfectHashSeedsCount: self.ChunkPerfectHashSeeds.len().try_into()?,
        PartitionSize: self.PartitionSize,
        TocChunksWithoutPerfectHashCount: self.ChunkIndicesWithoutPerfectHash.len().try_into()?,
        Reserved7: 0,
        Reserved8: [0, 0, 0, 0, 0],
    };

    Header.Write(Ar)?;
    Ar.WriteArray(&self.ChunkIds, FIoChunkId::Write)?;
    Ar.WriteArray(&self.ChunkOffsetLengths, FIoOffsetAndLength::Write)?;
    Ar.WriteArray(&self.ChunkPerfectHashSeeds, |&Seed, Writer| Writer.WriteI32(Seed))?;
    Ar.WriteArray(&self.ChunkIndicesWithoutPerfectHash, |&Index, Writer| Writer.WriteI32(Index))?;

    Ar.WriteArray(&self.CompressionBlocks, FIoStoreTocCompressedBlockEntry::Write)?;
    for CompressionMethod in &self.CompressionMethods
    {
        Ar.WriteNullPaddedUtf8String(CompressionMethod.ToString(), ECompressionMethod::NAME_LENGTH)?;
    }

    // We don't write Signatures here because we only support unsigned containers

    Ar.WriteBytes(&DirectoryIndexBytes)?;

    Ar.WriteArray(&self.ChunkMetas, |Meta, Writer| Meta.Write(Writer, Header.Version))?;

    // We don't write on-demand metadata here because we only support EIoContainerFlags::Indexed

    Ok(())
}

} // impl FIoStoreTocResource

/*
================
FTocSignatures
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FTocSignatures
{
    pub HashSize: u32,
    pub TocSignature: Vec<u8>,
    pub BlockSignature: Vec<u8>,
    pub ChunkBlockSignatures: Vec<FSHAHash>,
}

impl FTocSignatures
{

pub fn Read(Ar: &mut FBinaryReader, TocCompressedBlockEntryCount: u32) -> Result<Self>
{
    let HashSize = Ar.ReadU32()?;
    let TocSignature = Ar.ReadBytes(HashSize as usize)?;
    let BlockSignature = Ar.ReadBytes(HashSize as usize)?;
    let ChunkBlockSignatures = Ar.ReadArray(TocCompressedBlockEntryCount as usize, FSHAHash::Read)?;

    Ok(Self { HashSize, TocSignature, BlockSignature, ChunkBlockSignatures })
}

} // impl FTocSignatures

/*
================
FTocOnDemandMeta
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FTocOnDemandMeta
{
    pub ChunkMetas: Vec<FIoChunkHash>,
    pub CompressedBlockMetas: Vec<FIoChunkHash>,
}

impl FTocOnDemandMeta
{

pub fn Read(
    Ar: &mut FBinaryReader,
    TocEntryCount: u32,
    TocCompressedBlockEntryCount: u32,
) -> Result<Self>
{
    let mut ChunkMetas = Vec::with_capacity(TocEntryCount as usize);
    for _ in 0..TocEntryCount
    {
        let Hash = Ar.ReadFixedBytes::<20>()?;
        ChunkMetas.push(FIoChunkHash::FromBytes(&Hash));
    }

    let mut CompressedBlockMetas = Vec::with_capacity(TocCompressedBlockEntryCount as usize);
    for _ in 0..TocCompressedBlockEntryCount
    {
        let Hash = Ar.ReadFixedBytes::<20>()?;
        CompressedBlockMetas.push(FIoChunkHash::FromBytes(&Hash));
    }

    Ok(Self { ChunkMetas, CompressedBlockMetas })
}

} // impl FTocOnDemandMeta
