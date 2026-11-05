use std::collections::HashMap;
use std::io::{Read, Seek, Write};
use anyhow::Result;
use crate::io::{BinaryReader, BinaryWriter, CompressionMethod};
use crate::toc::{FIoStoreTocCompressedBlockEntry, FIoDirectoryIndexResource, FIoOffsetAndLength};
use crate::toc::{FIoStoreTocEntryMeta, FIoStoreTocHeader};
use crate::types::{FIoChunkHash, FIoChunkId, FSHAHash};

/*
================
FIoStoreTocResource
================
*/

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

    // Transient indexes
    pub FileMap: HashMap<String, u32>,
    FileMapLower: HashMap<String, u32>,
    FileMapRev: HashMap<u32, String>,
    ChunkIdMap: HashMap<FIoChunkId, u32>,
}

/*
================
TocSignatures
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocSignatures
{
    HashSize: u32,
    TocSignature: Vec<u8>,
    BlockSignature: Vec<u8>,
    ChunkBlockSignatures: Vec<FSHAHash>,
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
