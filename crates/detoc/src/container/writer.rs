use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use anyhow::{Context, Result};
use blake3::Hasher as Blake3;
use crate::io::BinaryWriter;
use crate::container::{FFilePackageStoreEntry, FIoContainerHeader};
use crate::toc::{FIoOffsetAndLength, FIoStoreTocCompressedBlockEntry, FIoStoreTocEntryMeta};
use crate::toc::{FIoStoreTocEntryMetaFlags, FIoStoreTocResource};
use crate::common::{EIoContainerHeaderVersion, EIoStoreTocVersion, FIoChunkHash, FIoChunkId, FIoContainerId, FPackageId};

/*
================
FIoStoreWriter
================
*/

pub struct FIoStoreWriter
{
    TocAr: BinaryWriter<BufWriter<File>>,
    CasAr: BinaryWriter<BufWriter<File>>,
    Toc: FIoStoreTocResource,
    ContainerHeader: FIoContainerHeader,
}

impl FIoStoreWriter
{

pub fn New<P: AsRef<Path>>(
    TocPath: P,
    TocVersion: EIoStoreTocVersion,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
    MountPoint: &str
) -> Result<Self>
{
    let TocPath = TocPath.as_ref();

    let TocAr = BinaryWriter::New(BufWriter::new(File::create(TocPath)?));
    let CasAr = BinaryWriter::New(BufWriter::new(File::create(TocPath.with_extension("ucas"))?));

    let Name = TocPath
        .file_stem()
        .context("Failed to determine container name")?
        .to_string_lossy();

    let ContainerId = FIoContainerId::FromName(&Name);
    let Toc = FIoStoreTocResource::New(TocVersion, ContainerId, MountPoint);
    let ContainerHeader = FIoContainerHeader::New(ContainerHeaderVersion, Toc.ContainerId);

    Ok(Self { TocAr, CasAr, Toc, ContainerHeader })
}

pub fn WriteChunk(&mut self, ChunkId: FIoChunkId, Data: &[u8], Path: Option<&str>) -> Result<()>
{
    let StartBlock: u64 = self.Toc.CompressionBlocks.len().try_into()?;
    let CompressionBlockSize = self.Toc.CompressionBlockSize;

    let mut Hasher = Blake3::new();

    let mut Offset = self.CasAr.Position()?;
    for Block in Data.chunks(CompressionBlockSize as usize)
    {
        self.CasAr.WriteBytes(Block)?;
        Hasher.update(Block);

        // TODO: Hardcoding no compression for now
        let CompressedSize: u32 = Block.len().try_into()?;
        let UncompressedSize: u32 = CompressedSize;
        let CompressionMethodIndex = 0; // No compression

        let CompressionBlock =
            FIoStoreTocCompressedBlockEntry::New(Offset, CompressedSize, UncompressedSize, CompressionMethodIndex);

        self.Toc.CompressionBlocks.push(CompressionBlock);

        Offset += CompressedSize as u64;
    }

    let Hash = Hasher.finalize();

    let Meta = FIoStoreTocEntryMeta::New(FIoChunkHash::FromBlake3(Hash.as_bytes()), FIoStoreTocEntryMetaFlags::empty());
    let OffsetAndLength = FIoOffsetAndLength::New(StartBlock * CompressionBlockSize as u64, Data.len() as u64);

    self.Toc.AddChunkEntry(ChunkId, OffsetAndLength, Meta, Path)?;

    Ok(())
}

pub fn WritePackageChunk(
    &mut self,
    ChunkId: FIoChunkId,
    Data: &[u8],
    StoreEntry: FFilePackageStoreEntry,
    Path: Option<&str>
) -> Result<()>
{
    self.ContainerHeader.AddPackage(ChunkId.PackageId(), StoreEntry);
    self.WriteChunk(ChunkId, Data, Path)
}

pub fn Finalize(mut self) -> Result<()>
{
    // Replace ContainerId with one that doesn't only depend on the file name
    let ContainerId = self.Toc.HashContainerContents();
    self.Toc.ContainerId = ContainerId;
    self.ContainerHeader.ContainerId = ContainerId;

    let ContainerHeaderBytes = self.ContainerHeader.ToBytes()?;
    let ChunkId = FIoChunkId::FromContainerId(self.ContainerHeader.ContainerId);
    self.WriteChunk(ChunkId, &ContainerHeaderBytes, None)?;
    self.Toc.Write(&mut self.TocAr)?;

    self.CasAr.Flush()?;
    self.TocAr.Flush()?;

    Ok(())
}

pub fn TocVersion(&self) -> EIoStoreTocVersion
{
    self.Toc.Version
}

pub fn ContainerHeaderVersion(&self) -> EIoContainerHeaderVersion
{
    self.ContainerHeader.Version
}

pub fn AddLocalizedPackage(&mut self, SourcePackageName: &str)
{
    self.ContainerHeader.AddLocalizedPackage(SourcePackageName)
}

pub fn AddPackageRedirect(&mut self, SourcePackageName: &str, RedirectPackageId: FPackageId)
{
    self.ContainerHeader.AddPackageRedirect(SourcePackageName, RedirectPackageId)
}

} // impl FIoStoreWriter
