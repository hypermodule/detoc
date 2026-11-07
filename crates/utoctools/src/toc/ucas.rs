use std::io::{Read, Seek, SeekFrom};
use anyhow::Result;
use crate::io::{BinaryReader};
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
    let Offset = OffsetAndLength.Offset();
    let Length = OffsetAndLength.Length();

    if Length == 0
    {
        return Ok(Vec::new());
    }

    let CompressionBlockSize = self.CompressionBlockSize as u64;
    let FirstBlockIndex = (Offset / CompressionBlockSize) as usize;
    let LastBlockIndex = ((Offset + Length - 1) / CompressionBlockSize) as usize;

    let Blocks = &self.CompressionBlocks[FirstBlockIndex..=LastBlockIndex];

    let MaxBlockSize = Blocks
        .iter()
        .map(|Block| Block.CompressedSize().next_multiple_of(16))
        .max()
        .unwrap_or(0);

    let mut Data = vec![0; Length.next_multiple_of(16) as usize];
    let mut Buffer = vec![0; MaxBlockSize as usize];

    let mut Curr = 0;
    for Block in Blocks
    {
        let CompressedSize = Block.CompressedSize() as usize;
        let UncompressedSize = Block.UncompressedSize() as usize;
        let Out = &mut Data[Curr..];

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

        Curr += UncompressedSize;
    }

    Data.truncate(Length as usize);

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
