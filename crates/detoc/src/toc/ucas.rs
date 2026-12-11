use std::ffi::OsString;
use std::path::{Path, PathBuf};
use anyhow::{ensure, Context, Result};
use crate::io::FileReader;
use crate::toc::{FIoStoreTocResource, TocEntryIndex};

/*
================
FCasReader
================
*/

#[derive(Debug)]
pub struct FCasReader
{
    Partitions: Vec<FileReader>,
    PartitionSize: u64,
}

impl FCasReader
{

pub fn Open(TocPath: &Path, PartitionCount: u32, PartitionSize: u64) -> Result<Self>
{
    ensure!(PartitionSize > 0, "Partition size zero is invalid");

    let mut Partitions = Vec::new();
    for PartitionIndex in 0..PartitionCount
    {
        let PartitionPath = PartitionPath(TocPath, PartitionIndex)?;
        let Partition = FileReader::Open(&PartitionPath)
            .with_context(|| format!("Failed to open partition: '{}'", PartitionPath.display()))?;
        Partitions.push(Partition);
    }

    Ok(Self { Partitions, PartitionSize })
}

pub fn ReadAt(&self, Offset: u64, Buffer: &mut [u8]) -> Result<()>
{
    let PartitionIndex = usize::try_from(Offset / self.PartitionSize)?;
    let PartitionOffset = Offset % self.PartitionSize;

    let Partition = self.Partitions.get(PartitionIndex)
        .with_context(|| format!("Partition index {PartitionIndex} out of bounds"))?;

    Partition.ReadAt(PartitionOffset, Buffer)
}

} // impl FCasReader

fn PartitionPath(TocPath: &Path, PartitionIndex: u32) -> Result<PathBuf>
{
    if PartitionIndex == 0
    {
        return Ok(TocPath.with_extension("ucas"));
    }

    let Stem = TocPath.file_stem()
        .with_context(|| format!("Failed to get file stem for: '{}'", TocPath.display()))?;

    let mut FileName = OsString::from(Stem);
    FileName.push(format!("_s{}.ucas", PartitionIndex));

    Ok(TocPath.with_file_name(FileName))
}

impl FIoStoreTocResource
{

pub fn ReadChunkPrefix(
    &self,
    Cas: &FCasReader,
    EntryIndex: TocEntryIndex,
    MaxBytes: usize
) -> Result<Vec<u8>>
{
    let OffsetAndLength = &self.ChunkOffsetLengths[EntryIndex];
    let Offset: usize = OffsetAndLength.Offset().try_into()?;
    let Length: usize = OffsetAndLength.Length().try_into()?;

    let EffectiveLength = MaxBytes.min(Length);
    if EffectiveLength == 0
    {
        return Ok(Vec::new());
    }

    let CompressionBlockSize = self.CompressionBlockSize as usize;
    debug_assert_eq!(Offset % CompressionBlockSize, 0);

    let FirstBlockIndex = Offset / CompressionBlockSize;
    let LastBlockIndex = (Offset + EffectiveLength - 1) / CompressionBlockSize;

    let Blocks = &self.CompressionBlocks[FirstBlockIndex..=LastBlockIndex];

    let MaxBlockSize = Blocks
        .iter()
        .map(|Block| Block.CompressedSize().next_multiple_of(16))
        .max()
        .unwrap_or(0);

    let TotalUncompressedSize = (Blocks.len() - 1) * CompressionBlockSize +
        Blocks.last().unwrap().UncompressedSize() as usize;

    let mut Data = vec![0u8; TotalUncompressedSize.next_multiple_of(16)];
    let mut Buffer = vec![0u8; MaxBlockSize as usize];

    for (Block, Out) in Blocks.iter().zip(Data.chunks_mut(CompressionBlockSize))
    {
        let CompressedSize = Block.CompressedSize() as usize;
        let UncompressedSize = Block.UncompressedSize() as usize;

        match self.CompressionMethod(Block.CompressionMethodIndex() as usize)
        {
            None =>
            {
                self.ReadRawBlock(Cas, Block.Offset(), UncompressedSize, Out)?;
            }
            Some(Method) =>
            {
                let Compressed = self.ReadRawBlock(Cas, Block.Offset(), CompressedSize, &mut Buffer)?;
                Method.Decompress(Compressed, &mut Out[..UncompressedSize])?;
            }
        }
    }

    Data.truncate(EffectiveLength);

    Ok(Data)
}

pub fn ReadChunk(
    &self,
    Cas: &FCasReader,
    EntryIndex: TocEntryIndex
) -> Result<Vec<u8>>
{
    self.ReadChunkPrefix(Cas, EntryIndex, usize::MAX)
}

fn ReadRawBlock<'a>(
    &self,
    Cas: &FCasReader,
    Offset: u64,
    Size: usize,
    Buf: &'a mut [u8],
) -> Result<&'a [u8]>
{
    if let Some(Key) = &self.EncryptionKey
    {
        let AlignedBuf = &mut Buf[..Size.next_multiple_of(16)];
        Cas.ReadAt(Offset, AlignedBuf)?;
        Key.Decrypt(AlignedBuf);
    }
    else
    {
        Cas.ReadAt(Offset, &mut Buf[..Size])?;
    }

    Ok(&Buf[..Size])
}

} // impl FIoStoreTocResource
