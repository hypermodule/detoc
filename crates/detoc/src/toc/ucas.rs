use anyhow::Result;
use crate::io::FileReader;
use crate::toc::{FIoStoreTocResource, TocEntryIndex};

impl FIoStoreTocResource
{

pub fn ReadChunkPrefix(
    &self,
    Cas: &FileReader,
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
    Cas: &FileReader,
    EntryIndex: TocEntryIndex
) -> Result<Vec<u8>>
{
    self.ReadChunkPrefix(Cas, EntryIndex, usize::MAX)
}

fn ReadRawBlock<'a>(
    &self,
    CasAr: &FileReader,
    Offset: u64,
    Size: usize,
    Buf: &'a mut [u8],
) -> Result<&'a [u8]>
{
    if let Some(Key) = &self.EncryptionKey
    {
        let AlignedBuf = &mut Buf[..Size.next_multiple_of(16)];
        CasAr.ReadAt(Offset, AlignedBuf)?;
        Key.Decrypt(AlignedBuf);
    }
    else
    {
        CasAr.ReadAt(Offset, &mut Buf[..Size])?;
    }

    Ok(&Buf[..Size])
}

} // impl FIoStoreTocResource
