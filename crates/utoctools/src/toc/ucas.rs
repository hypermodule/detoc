use std::io::{Read, Seek, SeekFrom};
use anyhow::Result;
use crate::io::BinaryReader;
use crate::toc::{FIoStoreTocResource, TocEntryIndex};

impl FIoStoreTocResource
{

pub fn ReadChunk<R: Read + Seek>(
    &self,
    CasAr: &mut BinaryReader<R>,
    EntryIndex: TocEntryIndex
) -> Result<Vec<u8>>
{
    let OffsetAndLength = &self.ChunkOffsetLengths[EntryIndex];
    let Offset: usize = OffsetAndLength.Offset().try_into()?;
    let Length: usize = OffsetAndLength.Length().try_into()?;

    if Length == 0
    {
        return Ok(Vec::new());
    }

    let CompressionBlockSize = self.CompressionBlockSize as usize;
    let FirstBlockIndex = Offset / CompressionBlockSize;
    let LastBlockIndex = (Offset + Length - 1) / CompressionBlockSize;

    let Blocks = &self.CompressionBlocks[FirstBlockIndex..=LastBlockIndex];

    let MaxBlockSize = Blocks
        .iter()
        .map(|Block| Block.CompressedSize().next_multiple_of(16))
        .max()
        .unwrap_or(0);

    let mut Data = vec![0; Length.next_multiple_of(16)];
    let mut Buffer = vec![0; MaxBlockSize as usize];

    for (Block, Out) in Blocks.iter().zip(Data.chunks_mut(CompressionBlockSize))
    {
        let CompressedSize = Block.CompressedSize() as usize;
        let UncompressedSize = Block.UncompressedSize() as usize;

        match self.CompressionMethod(Block.CompressionMethodIndex() as usize)
        {
            None =>
            {
                self.ReadRawBlock(CasAr, Block.Offset(), UncompressedSize, Out)?;
            }
            Some(Method) =>
            {
                let Compressed = self.ReadRawBlock(CasAr, Block.Offset(), CompressedSize, &mut Buffer)?;
                Method.Decompress(Compressed, &mut Out[..UncompressedSize])?;
            }
        }
    }

    Data.truncate(Length);

    Ok(Data)
}

fn ReadRawBlock<'a, R: Read + Seek>(
    &self,
    CasAr: &mut BinaryReader<R>,
    Offset: u64,
    Size: usize,
    Buf: &'a mut [u8],
) -> Result<&'a [u8]>
{
    CasAr.Seek(SeekFrom::Start(Offset))?;

    if let Some(Key) = &self.EncryptionKey
    {
        let AlignedBuf = &mut Buf[..Size.next_multiple_of(16)];
        CasAr.ReadSlice(AlignedBuf)?;
        Key.Decrypt(AlignedBuf);
    }
    else
    {
        CasAr.ReadSlice(&mut Buf[..Size])?;
    }

    Ok(&Buf[..Size])
}

} // impl FIoStoreTocResource
