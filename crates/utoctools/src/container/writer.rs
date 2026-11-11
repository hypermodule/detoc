use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use anyhow::{Context, Result};
use blake3::Hasher as HasherBlake3;
use crate::io::BinaryWriter;
use crate::container::{FFilePackageStoreEntry, FIoContainerHeader};
use crate::toc::{FIoOffsetAndLength, FIoStoreTocCompressedBlockEntry, FIoStoreTocEntryMeta, FIoStoreTocEntryMetaFlags, FIoStoreTocResource};
use crate::types::{EIoContainerHeaderVersion, EIoStoreTocVersion, FIoChunkHash, FIoChunkId, FIoContainerId, FPackageId};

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

    let mut Toc = FIoStoreTocResource::New();
    Toc.CompressionBlockSize = 0x10000;
    Toc.Version = TocVersion;
    Toc.ContainerId = FIoContainerId::FromName(&Name);
    Toc.DirectoryIndex.SetMountPoint(MountPoint);
    Toc.PartitionCount = 1;
    Toc.PartitionSize = u64::MAX;

    let ContainerHeader = FIoContainerHeader::New(ContainerHeaderVersion, Toc.ContainerId);

    Ok(Self { TocAr, CasAr, Toc, ContainerHeader })
}

pub fn WriteChunk(&mut self, ChunkId: FIoChunkId, Data: &[u8], Path: Option<&str>) -> Result<()>
{
    if let Some(Path) = Path
    {
        let DirectoryIndex = &mut self.Toc.DirectoryIndex;

        let MountPoint = DirectoryIndex.MountPoint();
        let RelPath = Path
            .strip_prefix(MountPoint)
            .with_context(|| format!("Path {} does not start with mount point {}", Path, MountPoint))?;

        let EntryIndex: u32 = self.Toc.ChunkIds.len().try_into()?;
        DirectoryIndex.AddFile(RelPath, EntryIndex);
    }

    let StartBlock: u64 = self.Toc.CompressionBlocks.len().try_into()?;
    let CompressionBlockSize = self.Toc.CompressionBlockSize;

    let mut Offset = self.CasAr.Position()?;
    let mut Hasher = HasherBlake3::new();
    for Block in Data.chunks(CompressionBlockSize as usize)
    {
        self.CasAr.WriteBytes(Block)?;
        Hasher.update(Block);

        // TODO: Hardcoding None compression for now
        let CompressedSize: u32 = Block.len().try_into()?;
        let UncompressedSize: u32 = CompressedSize;
        let CompressionMethodIndex = 0; // No compression

        let CompressionBlock = FIoStoreTocCompressedBlockEntry::New(
            Offset, CompressedSize, UncompressedSize, CompressionMethodIndex);
        self.Toc.CompressionBlocks.push(CompressionBlock);

        Offset += CompressedSize as u64;
    }

    let Hash = Hasher.finalize();

    let Meta = FIoStoreTocEntryMeta
    {
        ChunkHash: FIoChunkHash::FromBlake3(Hash.as_bytes()),
        Flags: FIoStoreTocEntryMetaFlags::empty(),
    };

    let OffsetAndLength =
        FIoOffsetAndLength::New(StartBlock * CompressionBlockSize as u64, Data.len() as u64);

    self.Toc.ChunkIds.push(ChunkId);
    self.Toc.ChunkOffsetLengths.push(OffsetAndLength);
    self.Toc.ChunkMetas.push(Meta);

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
    // Generate unique ContainerId that doesn't only depend on the file name
    let mut Hasher = HasherBlake3::new();
    Hasher.update(&self.Toc.ContainerId.Raw().to_le_bytes());
    for Meta in &self.Toc.ChunkMetas
    {
        Hasher.update(Meta.ChunkHash.AsBytes::<20>());
    }
    let ContainerId =
        FIoContainerId::FromRaw(u64::from_le_bytes(Hasher.finalize().as_bytes()[..8].try_into()?));

    // Replace placeholder ContainerId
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

pub fn ContainerVersion(&self) -> EIoStoreTocVersion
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
