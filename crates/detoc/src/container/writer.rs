use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use anyhow::{Context, Result};
use crate::io::{ECompressionMethod, FAesKey, FStagedFile, FileWriter};
use crate::container::{FFilePackageStoreEntry, FIoContainerHeader};
use crate::toc::{FIoOffsetAndLength, FIoStoreTocCompressedBlockEntry, FIoStoreTocEntryMeta};
use crate::toc::{FIoStoreTocEntryMetaFlags, FIoStoreTocResource};
use crate::common::{EEngineVersion, EIoChunkType};
use crate::common::{FIoChunkHash, FIoChunkId, FIoContainerId, FPackageId};

/*
================
FIoStoreWriter
================
*/

pub struct FIoStoreWriter
{
    TocPath: PathBuf,
    EngineVersion: EEngineVersion,
    CompressionMethod: Option<ECompressionMethod>,
    State: Mutex<FWriterState>,
}

impl FIoStoreWriter
{

pub fn New<P: AsRef<Path>>(
    TocPath: P,
    EngineVersion: EEngineVersion,
    MountPoint: &str,
    CompressionMethod: Option<ECompressionMethod>
) -> Result<Self>
{
    let TocPath = TocPath.as_ref().to_path_buf();

    let Name = TocPath
        .file_stem()
        .context("Failed to determine container name")?
        .to_string_lossy();

    let StagedCas = FStagedFile::Create(TocPath.with_extension("ucas"))?;
    let Cas = FileWriter::FromWriter(StagedCas);

    let ContainerId = FIoContainerId::FromName(&Name);
    let Toc = FIoStoreTocResource::New(EngineVersion.TocVersion(), ContainerId, MountPoint);
    let ContainerHeader = FIoContainerHeader::New(EngineVersion.ContainerHeaderVersion(), ContainerId);
    let State = Mutex::new(FWriterState { Cas, Toc, ContainerHeader });

    Ok(Self { TocPath, EngineVersion, CompressionMethod, State })
}

pub fn WriteChunk(&self, ChunkId: FIoChunkId, Data: &[u8], Path: Option<&str>) -> Result<()>
{
    let Compressed = CompressChunk(ChunkId, Data, self.CompressionMethod)?;
    let mut State = self.State.lock().unwrap();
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
    let Compressed = CompressChunk(ChunkId, Data, self.CompressionMethod)?;
    let mut State = self.State.lock().unwrap();
    State.WriteCompressedChunk(Compressed, Path)?;
    State.ContainerHeader.AddPackage(ChunkId.PackageId(), StoreEntry);
    Ok(())
}

pub fn Finalize(self) -> Result<()>
{
    let mut State = self.State.into_inner()?;
    State.FinalizeHeader(self.EngineVersion)?;

    let CasPath = self.TocPath.with_extension("ucas");
    let StagedCas = State.Cas.IntoInner()
        .with_context(|| format!("Failed to flush '{}'", CasPath.display()))?;

    let StagedToc = FStagedFile::StageBytes(self.TocPath, &State.Toc.ToBytes()?)?;

    StagedCas.Commit()?;
    StagedToc.Commit()?;

    Ok(())
}

pub fn AddLocalizedPackage(&self, SourcePackageName: &str)
{
    self.State.lock().unwrap().ContainerHeader.AddLocalizedPackage(SourcePackageName);
}

pub fn AddPackageRedirect(&self, SourcePackageName: &str, RedirectPackageId: FPackageId)
{
    self.State.lock().unwrap().ContainerHeader.AddPackageRedirect(SourcePackageName, RedirectPackageId);
}

} // impl FIoStoreWriter

/*
================
FWriterState
================
*/

struct FWriterState
{
    Cas: FileWriter<FStagedFile>,
    Toc: FIoStoreTocResource,
    ContainerHeader: FIoContainerHeader,
}

impl FWriterState
{

fn FinalizeHeader(&mut self, EngineVersion: EEngineVersion) -> Result<()>
{
    // Replace ContainerId with one that doesn't only depend on the file name
    let ContainerId = self.Toc.HashContainerContents();
    self.Toc.ContainerId = ContainerId;
    self.ContainerHeader.ContainerId = ContainerId;

    let ContainerHeaderBytes = self.ContainerHeader.ToBytes(EngineVersion)?;
    let ChunkId = FIoChunkId::FromContainerId(ContainerId);
    let HeaderChunk = CompressChunk(ChunkId, &ContainerHeaderBytes, None)?;
    self.WriteCompressedChunk(HeaderChunk, None)
}

fn WriteCompressedChunk(&mut self, Chunk: FCompressedChunk<'_>, Path: Option<&str>) -> Result<()>
{
    let StartBlock = self.Toc.CompressionBlocks.len() as u64;
    let CompressionBlockSize = self.Toc.CompressionBlockSize;

    let mut Flags = FIoStoreTocEntryMetaFlags::empty();
    if Chunk.ChunkId.ChunkType() == EIoChunkType::MemoryMappedBulkData
    {
        Flags |= FIoStoreTocEntryMetaFlags::MemoryMapped;
    }

    for Block in Chunk.Blocks
    {
        let Offset = self.Cas.Position();

        self.Cas.WriteBytes(&Block.Data)?;

        let PaddingSize = Block.Data.len().next_multiple_of(FAesKey::BLOCK_SIZE) - Block.Data.len();
        if PaddingSize > 0
        {
            let Zeros = [0u8; FAesKey::BLOCK_SIZE];
            self.Cas.WriteBytes(&Zeros[..PaddingSize])?;
        }

        let CompressedSize = Block.Data.len() as u32;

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
Compressed chunks and blocks
================
*/

struct FCompressedChunk<'a>
{
    ChunkId: FIoChunkId,
    UncompressedSize: u64,
    ChunkHash: FIoChunkHash,
    Blocks: Vec<FCompressedBlock<'a>>,
}

struct FCompressedBlock<'a>
{
    Data: Cow<'a, [u8]>,
    UncompressedSize: u32,
    CompressionMethod: Option<ECompressionMethod>,
}

fn CompressChunk(
    ChunkId: FIoChunkId,
    Data: &[u8],
    CompressionMethod: Option<ECompressionMethod>
) -> Result<FCompressedChunk<'_>>
{
    let EffectiveCompressionMethod = match ChunkId.ChunkType()
    {
        EIoChunkType::ContainerHeader | EIoChunkType::MemoryMappedBulkData => None, // Must not compress these!
        _ => CompressionMethod,
    };

    let BlockSize = FIoStoreTocResource::DEFAULT_BLOCK_SIZE as usize;

    let mut Blocks = Vec::with_capacity(Data.len().div_ceil(BlockSize));
    for Block in Data.chunks(BlockSize)
    {
        Blocks.push(CompressBlock(Block, EffectiveCompressionMethod)?);
    }

    Ok(FCompressedChunk
    {
        ChunkId,
        UncompressedSize: Data.len() as u64,
        ChunkHash: FIoChunkHash::HashSlice(Data),
        Blocks,
    })
}

fn CompressBlock(Block: &[u8], Method: Option<ECompressionMethod>) -> Result<FCompressedBlock<'_>>
{
    let UncompressedSize = Block.len() as u32;

    if let Some(Method) = Method
    {
        let mut Compressed = Vec::with_capacity(Block.len());
        Method.Compress(Block, &mut Compressed)?;

        if Compressed.len() < Block.len()
        {
            return Ok(FCompressedBlock
            {
                Data: Cow::Owned(Compressed),
                UncompressedSize,
                CompressionMethod: Some(Method),
            });
        }
    }

    Ok(FCompressedBlock
    {
        Data: Cow::Borrowed(Block),
        UncompressedSize,
        CompressionMethod: None,
    })
}
