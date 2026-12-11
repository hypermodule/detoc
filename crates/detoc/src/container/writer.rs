use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use anyhow::{anyhow, Context, Result};
use crate::io::{ECompressionMethod, FAesKey, FileWriter};
use crate::container::{FFilePackageStoreEntry, FIoContainerHeader};
use crate::toc::{FIoOffsetAndLength, FIoStoreTocCompressedBlockEntry, FIoStoreTocEntryMeta};
use crate::toc::{FIoStoreTocEntryMetaFlags, FIoStoreTocResource};
use crate::common::{EIoChunkType, EIoContainerHeaderVersion, EIoStoreTocVersion};
use crate::common::{FIoChunkHash, FIoChunkId, FIoContainerId, FPackageId};

/*
================
FIoStoreWriter
================
*/

pub struct FIoStoreWriter
{
    TocVersion: EIoStoreTocVersion,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
    CompressionBlockSize: u32,
    CompressionMethod: Option<ECompressionMethod>,
    State: Mutex<FWriterState>,
}

impl FIoStoreWriter
{

pub fn New<P: AsRef<Path>>(
    TocPath: P,
    TocVersion: EIoStoreTocVersion,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
    MountPoint: &str,
    CompressionMethod: Option<ECompressionMethod>
) -> Result<Self>
{
    let TocPath = TocPath.as_ref();

    let TocAr = FileWriter::Create(TocPath)?;
    let CasAr = FileWriter::Create(TocPath.with_extension("ucas"))?;

    let Name = TocPath
        .file_stem()
        .context("Failed to determine container name")?
        .to_string_lossy();

    let ContainerId = FIoContainerId::FromName(&Name);
    let Toc = FIoStoreTocResource::New(TocVersion, ContainerId, MountPoint);
    let ContainerHeader = FIoContainerHeader::New(ContainerHeaderVersion, Toc.ContainerId);
    let CompressionBlockSize = Toc.CompressionBlockSize;

    let State = Mutex::new(FWriterState { TocAr, CasAr, Toc, ContainerHeader });

    Ok(Self { TocVersion, ContainerHeaderVersion, CompressionBlockSize, CompressionMethod, State })
}

pub fn WriteChunk(&self, ChunkId: FIoChunkId, Data: &[u8], Path: Option<&str>) -> Result<()>
{
    let Compressed = self.CompressChunk(ChunkId, Data)?;
    let mut State = self.LockState()?;
    State.WriteCompressedChunk(Compressed, Path)
}

pub fn WritePackageChunk(
    &self,
    ChunkId: FIoChunkId,
    Data: &[u8],
    StoreEntry: FFilePackageStoreEntry,
    Path: Option<&str>
) -> Result<()>
{
    let Compressed = self.CompressChunk(ChunkId, Data)?;
    let mut State = self.LockState()?;
    State.WriteCompressedChunk(Compressed, Path)?;
    State.ContainerHeader.AddPackage(ChunkId.PackageId(), StoreEntry);
    Ok(())
}

pub fn Finalize(self) -> Result<()>
{
    let mut State = self.LockState()?;

    // Replace ContainerId with one that doesn't only depend on the file name
    let ContainerId = State.Toc.HashContainerContents();
    State.Toc.ContainerId = ContainerId;
    State.ContainerHeader.ContainerId = ContainerId;

    let ContainerHeaderBytes = State.ContainerHeader.ToBytes()?;
    let ChunkId = FIoChunkId::FromContainerId(State.ContainerHeader.ContainerId);
    let Header = self.CompressChunk(ChunkId, &ContainerHeaderBytes)?;
    State.WriteCompressedChunk(Header, None)?;

    let TocBytes = State.Toc.ToBytes()?;
    State.TocAr.WriteBytes(&TocBytes)?;

    State.CasAr.Flush()?;
    State.TocAr.Flush()?;

    Ok(())
}

pub fn TocVersion(&self) -> EIoStoreTocVersion
{
    self.TocVersion
}

pub fn ContainerHeaderVersion(&self) -> EIoContainerHeaderVersion
{
    self.ContainerHeaderVersion
}

pub fn AddLocalizedPackage(&self, SourcePackageName: &str)
{
    self.State.lock().unwrap().ContainerHeader.AddLocalizedPackage(SourcePackageName);
}

pub fn AddPackageRedirect(&self, SourcePackageName: &str, RedirectPackageId: FPackageId)
{
    self.State.lock().unwrap().ContainerHeader.AddPackageRedirect(SourcePackageName, RedirectPackageId);
}

fn LockState(&self) -> Result<MutexGuard<'_, FWriterState>>
{
    self.State.lock().map_err(|_| anyhow!("FIoStoreWriter lock poisoned"))
}

fn CompressChunk(&self, ChunkId: FIoChunkId, Data: &[u8]) -> Result<FCompressedChunk>
{
    let EffectiveCompressionMethod = match ChunkId.ChunkType()
    {
        EIoChunkType::ContainerHeader | EIoChunkType::MemoryMappedBulkData => None, // Must not compress these!
        _ => self.CompressionMethod,
    };

    let BlockSize = self.CompressionBlockSize as usize;

    let mut Blocks = Vec::with_capacity(Data.len().div_ceil(BlockSize));
    for Block in Data.chunks(BlockSize)
    {
        let UncompressedSize = u32::try_from(Block.len())?;
        let mut BlockData = None;
        let mut BlockCompression = None;

        if let Some(CompressionMethod) = EffectiveCompressionMethod
        {
            let mut Compressed = Vec::with_capacity(Block.len());
            CompressionMethod.Compress(Block, &mut Compressed)?;

            if Compressed.len() < UncompressedSize as usize
            {
                BlockData = Some(Compressed);
                BlockCompression = Some(CompressionMethod);
            }
        }

        Blocks.push(FCompressedBlock
        {
            Data: BlockData.unwrap_or_else(|| Block.to_vec()),
            UncompressedSize,
            CompressionMethod: BlockCompression,
        });
    }

    let Hash = blake3::hash(Data);
    let ChunkHash = FIoChunkHash::FromBlake3(Hash.as_bytes());

    Ok(FCompressedChunk
    {
        ChunkId,
        UncompressedSize: Data.len() as u64,
        ChunkHash,
        Blocks,
    })
}

} // impl FIoStoreWriter

/*
================
FWriterState
================
*/

struct FWriterState
{
    TocAr: FileWriter,
    CasAr: FileWriter,
    Toc: FIoStoreTocResource,
    ContainerHeader: FIoContainerHeader,
}

impl FWriterState
{

fn WriteCompressedChunk(&mut self, Chunk: FCompressedChunk, Path: Option<&str>) -> Result<()>
{
    let StartBlock = u64::try_from(self.Toc.CompressionBlocks.len())?;
    let CompressionBlockSize = self.Toc.CompressionBlockSize;

    let mut Flags = FIoStoreTocEntryMetaFlags::empty();
    if Chunk.ChunkId.ChunkType() == EIoChunkType::MemoryMappedBulkData
    {
        Flags |= FIoStoreTocEntryMetaFlags::MemoryMapped;
    }

    for Block in Chunk.Blocks
    {
        let Offset = self.CasAr.Position();

        self.CasAr.WriteBytes(&Block.Data)?;

        let PaddingSize = Block.Data.len().next_multiple_of(FAesKey::BLOCK_SIZE) - Block.Data.len();
        if PaddingSize > 0
        {
            let Zeros = [0u8; FAesKey::BLOCK_SIZE];
            self.CasAr.WriteBytes(&Zeros[..PaddingSize])?;
        }

        let CompressedSize = u32::try_from(Block.Data.len())?;

        let mut CompressionMethodIndex = 0;
        if let Some(CompressionMethod) = Block.CompressionMethod
        {
            Flags |= FIoStoreTocEntryMetaFlags::Compressed;
            CompressionMethodIndex = self.Toc.AddCompressionMethod(CompressionMethod)?;
        }

        let CompressionBlock = FIoStoreTocCompressedBlockEntry::New(
            Offset,
            CompressedSize,
            Block.UncompressedSize,
            CompressionMethodIndex
        );

        self.Toc.CompressionBlocks.push(CompressionBlock);
    }

    let Meta = FIoStoreTocEntryMeta::New(Chunk.ChunkHash, Flags);
    let OffsetAndLength = FIoOffsetAndLength::New(StartBlock * CompressionBlockSize as u64, Chunk.UncompressedSize);
    self.Toc.AddChunkEntry(Chunk.ChunkId, OffsetAndLength, Meta, Path)?;

    Ok(())
}

} // impl FWriterState

/*
================
FCompressedChunk
================
*/

struct FCompressedChunk
{
    ChunkId: FIoChunkId,
    UncompressedSize: u64,
    ChunkHash: FIoChunkHash,
    Blocks: Vec<FCompressedBlock>,
}

struct FCompressedBlock
{
    Data: Vec<u8>,
    UncompressedSize: u32,
    CompressionMethod: Option<ECompressionMethod>,
}
