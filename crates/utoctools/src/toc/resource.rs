use std::collections::HashMap;
use std::io::{Read, Seek, Write};
use anyhow::{Result, Context};
use crate::io::{AesKey, BinaryReader, BinaryWriter, CompressionMethod};
use crate::toc::{FIoStoreTocCompressedBlockEntry, FIoDirectoryIndexResource, FIoOffsetAndLength, EIoContainerFlags};
use crate::toc::{FIoStoreTocEntryMeta, FIoStoreTocHeader};
use crate::types::{EIoStoreTocVersion, FGuid, FIoChunkHash, FIoChunkId, FSHAHash};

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
    pub Header: FIoStoreTocHeader,
    pub ChunkIds: Vec<FIoChunkId>,
    pub ChunkOffsetLengths: Vec<FIoOffsetAndLength>,
    pub ChunkPerfectHashSeeds: Vec<i32>,
    pub ChunkIndicesWithoutPerfectHash: Vec<i32>,
    pub CompressionBlocks: Vec<FIoStoreTocCompressedBlockEntry>,
    pub CompressionMethods: Vec<CompressionMethod>,
    pub Signatures: Option<TocSignatures>,
    pub DirectoryIndex: FIoDirectoryIndexResource,
    pub ChunkMetas: Vec<FIoStoreTocEntryMeta>,
    pub OnDemandMeta: Option<TocOnDemandMeta>,

    // Not serialized
    pub FileMap: HashMap<TocEntryIndex, String>,
    pub ChunkIdMap: HashMap<FIoChunkId, TocEntryIndex>,
    pub EncryptionKey: Option<AesKey>,
}

impl FIoStoreTocResource
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>, AesKeys: &HashMap<FGuid, AesKey>) -> Result<Self>
{
    let Header = FIoStoreTocHeader::Read(Ar)?;

    let ChunkIds = Ar.ReadArray(Header.TocEntryCount as usize, FIoChunkId::Read)?;

    let ChunkOffsetLengths = Ar.ReadArray(Header.TocEntryCount as usize, FIoOffsetAndLength::Read)?;

    let ChunkPerfectHashSeeds =
        Ar.ReadArray(Header.TocChunkPerfectHashSeedsCount as usize, BinaryReader::ReadI32)?;

    let ChunkIndicesWithoutPerfectHash =
        Ar.ReadArray(Header.TocChunksWithoutPerfectHashCount as usize, BinaryReader::ReadI32)?;

    let CompressionBlocks =
        Ar.ReadArray(Header.TocCompressedBlockEntryCount as usize, FIoStoreTocCompressedBlockEntry::Read)?;

    let mut CompressionMethods = Vec::with_capacity(Header.CompressionMethodNameCount as usize);
    for _ in 0..Header.CompressionMethodNameCount
    {
        let Name = Ar.ReadNullPaddedUtf8String(Header.CompressionMethodNameLength as usize)?;
        let Method = CompressionMethod::FromString(&Name)?;
        CompressionMethods.push(Method);
    }

    let mut Signatures = None;
    if Header.ContainerFlags.contains(EIoContainerFlags::Signed)
    {
        Signatures = Some(TocSignatures::Read(Ar, Header.TocCompressedBlockEntryCount)?);
    }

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
            Some(TocOnDemandMeta::Read(Ar, Header.TocEntryCount, Header.TocCompressedBlockEntryCount)?);
    }

    let mut FileMap = HashMap::new();
    DirectoryIndex.ForEachFile(|Path, UserData| { FileMap.insert(UserData as TocEntryIndex, Path); });

    let ChunkIdMap: HashMap<FIoChunkId, TocEntryIndex> =
        ChunkIds.iter().enumerate().map(|(Index, &ChunkId)| (ChunkId, Index)).collect();

    Ok(Self
    {
        Header,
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
        FileMap,
        ChunkIdMap,
        EncryptionKey,
    })
}

} // impl FIoStoreTocResource

/*
================
TocSignatures
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocSignatures
{
    pub HashSize: u32,
    pub TocSignature: Vec<u8>,
    pub BlockSignature: Vec<u8>,
    pub ChunkBlockSignatures: Vec<FSHAHash>,
}

impl TocSignatures
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>, TocCompressedBlockEntryCount: u32) -> Result<Self>
{
    let HashSize = Ar.ReadU32()?;
    let TocSignature = Ar.ReadBytes(HashSize as usize)?;
    let BlockSignature = Ar.ReadBytes(HashSize as usize)?;
    let ChunkBlockSignatures = Ar.ReadArray(TocCompressedBlockEntryCount as usize, FSHAHash::Read)?;

    Ok(Self { HashSize, TocSignature, BlockSignature, ChunkBlockSignatures })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU32(self.HashSize)?;
    Ar.WriteBytes(&self.TocSignature)?;
    Ar.WriteBytes(&self.BlockSignature)?;
    Ar.WriteArray(&self.ChunkBlockSignatures, FSHAHash::Write)?;

    Ok(())
}

} // impl TocSignatures

/*
================
TocOnDemandMeta
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocOnDemandMeta
{
    pub ChunkMetas: Vec<FIoChunkHash>,
    pub CompressedBlockMetas: Vec<FIoChunkHash>,
}

impl TocOnDemandMeta
{

pub fn Read<R: Read + Seek>(
    Ar: &mut BinaryReader<R>,
    TocEntryCount: u32,
    TocCompressedBlockEntryCount: u32,
) -> Result<Self>
{
    let mut ChunkMetas = Vec::with_capacity(TocEntryCount as usize);
    for _ in 0..TocEntryCount
    {
        let Hash = Ar.ReadFixedBytes::<20>()?;
        ChunkMetas.push(FIoChunkHash::FromBytes(Hash));
    }

    let mut CompressedBlockMetas = Vec::with_capacity(TocCompressedBlockEntryCount as usize);
    for _ in 0..TocCompressedBlockEntryCount
    {
        let Hash = Ar.ReadFixedBytes::<20>()?;
        CompressedBlockMetas.push(FIoChunkHash::FromBytes(Hash));
    }

    Ok(Self { ChunkMetas, CompressedBlockMetas })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    for Meta in &self.ChunkMetas
    {
        Ar.WriteBytes(Meta.AsBytes::<20>())?;
    }

    for Meta in &self.CompressedBlockMetas
    {
        Ar.WriteBytes(Meta.AsBytes::<20>())?;
    }

    Ok(())
}

} // impl TocOnDemandMeta
