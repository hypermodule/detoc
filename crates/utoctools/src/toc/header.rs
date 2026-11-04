use std::io::{Read, Seek, Write};
use anyhow::{bail, Result, Context, ensure};
use bitflags::bitflags;
use crate::io::{BinaryReader, BinaryWriter};
use crate::types::{EIoStoreTocVersion, FGuid, FIoChunkHash, FIoContainerId, FSHAHash};

/*
================
FIoStoreTocHeader
================
*/

#[derive(Debug, Default)]
pub struct FIoStoreTocHeader
{
    pub TocMagic: [u8; 16],
    pub Version: EIoStoreTocVersion,
    pub Reserved0: u8,
    pub Reserved1: u16,
    pub TocHeaderSize: u32,
    pub TocEntryCount: u32,
    pub TocCompressedBlockEntryCount: u32,
    pub TocCompressedBlockEntrySize: u32,
    pub CompressionMethodNameCount: u32,
    pub CompressionMethodNameLength: u32,
    pub CompressionBlockSize: u32,
    pub DirectoryIndexSize: u32,
    pub PartitionCount: u32,
    pub ContainerId: FIoContainerId,
    pub EncryptionKeyGuid: FGuid,
    pub ContainerFlags: EIoContainerFlags,
    pub Reserved3: u8,
    pub Reserved4: u16,
    pub TocChunkPerfectHashSeedsCount: u32,
    pub PartitionSize: u64,
    pub TocChunksWithoutPerfectHashCount: u32,
    pub Reserved7: u32,
    pub Reserved8: [u64; 5],
}

impl FIoStoreTocHeader
{
const MAGIC: &[u8; 16] = b"-==--==--==--==-";
const TOC_HEADER_SIZE: u32 = 144;

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let TocMagic = Ar.ReadFixedBytes::<16>()?;
    if TocMagic != *Self::MAGIC
    {
        bail!("Unsupported TOC magic: {:?}", TocMagic.escape_ascii().to_string());
    }

    let Version = EIoStoreTocVersion::Read(Ar)?;
    let Reserved0 = Ar.ReadU8()?;
    let Reserved1 = Ar.ReadU16()?;
    let TocHeaderSize = Ar.ReadU32()?;
    ensure!(
        TocHeaderSize == Self::TOC_HEADER_SIZE,
        "Unexpected TocHeaderSize: got {} but expected {}", TocHeaderSize, Self::TOC_HEADER_SIZE
    );
    let TocEntryCount = Ar.ReadU32()?;
    let TocCompressedBlockEntryCount = Ar.ReadU32()?;
    let TocCompressedBlockEntrySize = Ar.ReadU32()?;
    let CompressionMethodNameCount = Ar.ReadU32()?;
    let CompressionMethodNameLength = Ar.ReadU32()?;
    let CompressionBlockSize = Ar.ReadU32()?;
    let DirectoryIndexSize = Ar.ReadU32()?;
    let PartitionCount = Ar.ReadU32()?;
    let ContainerId = FIoContainerId::Read(Ar)?;
    let EncryptionKeyGuid = FGuid::Read(Ar)?;
    let ContainerFlags = EIoContainerFlags::Read(Ar)?;
    let Reserved3 = Ar.ReadU8()?;
    let Reserved4 = Ar.ReadU16()?;
    let TocChunkPerfectHashSeedsCount = Ar.ReadU32()?;
    let PartitionSize = Ar.ReadU64()?;
    let TocChunksWithoutPerfectHashCount = Ar.ReadU32()?;
    let Reserved7 = Ar.ReadU32()?;
    let Reserved8 = [
        Ar.ReadU64()?,
        Ar.ReadU64()?,
        Ar.ReadU64()?,
        Ar.ReadU64()?,
        Ar.ReadU64()?,
    ];

    Ok(Self
    {
        TocMagic,
        Version,
        Reserved0,
        Reserved1,
        TocHeaderSize,
        TocEntryCount,
        TocCompressedBlockEntryCount,
        TocCompressedBlockEntrySize,
        CompressionMethodNameCount,
        CompressionMethodNameLength,
        CompressionBlockSize,
        DirectoryIndexSize,
        PartitionCount,
        ContainerId,
        EncryptionKeyGuid,
        ContainerFlags,
        Reserved3,
        Reserved4,
        TocChunkPerfectHashSeedsCount,
        PartitionSize,
        TocChunksWithoutPerfectHashCount,
        Reserved7,
        Reserved8,
    })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteBytes(&self.TocMagic)?;
    self.Version.Write(Ar)?;
    Ar.WriteU8(self.Reserved0)?;
    Ar.WriteU16(self.Reserved1)?;
    Ar.WriteU32(self.TocHeaderSize)?;
    Ar.WriteU32(self.TocEntryCount)?;
    Ar.WriteU32(self.TocCompressedBlockEntryCount)?;
    Ar.WriteU32(self.TocCompressedBlockEntrySize)?;
    Ar.WriteU32(self.CompressionMethodNameCount)?;
    Ar.WriteU32(self.CompressionMethodNameLength)?;
    Ar.WriteU32(self.CompressionBlockSize)?;
    Ar.WriteU32(self.DirectoryIndexSize)?;
    Ar.WriteU32(self.PartitionCount)?;
    self.ContainerId.Write(Ar)?;
    self.EncryptionKeyGuid.Write(Ar)?;
    self.ContainerFlags.Write(Ar)?;
    Ar.WriteU8(self.Reserved3)?;
    Ar.WriteU16(self.Reserved4)?;
    Ar.WriteU32(self.TocChunkPerfectHashSeedsCount)?;
    Ar.WriteU64(self.PartitionSize)?;
    Ar.WriteU32(self.TocChunksWithoutPerfectHashCount)?;
    Ar.WriteU32(self.Reserved7)?;
    for &Reserved in &self.Reserved8
    {
        Ar.WriteU64(Reserved)?;
    }

    Ok(())
}

} // impl FIoStoreTocHeader

/*
================
FIoOffsetAndLength
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FIoOffsetAndLength
{
    Offset: u64, // u40
    Length: u64, // u40
}

impl FIoOffsetAndLength
{
const U40_MAX: u64 = (1 << 40) - 1;

pub fn New(Offset: u64, Length: u64) -> Self
{
    assert!(Offset <= Self::U40_MAX, "Offset is too large");
    assert!(Length <= Self::U40_MAX, "Length is too large");

    Self { Offset, Length }
}

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let Data = Ar.ReadFixedBytes::<10>()?;

    let mut OffsetBytes = [0u8; 8];
    OffsetBytes[3..8].copy_from_slice(&Data[0..5]);
    let Offset = u64::from_be_bytes(OffsetBytes);

    let mut LengthBytes = [0u8; 8];
    LengthBytes[3..8].copy_from_slice(&Data[5..10]);
    let Length = u64::from_be_bytes(LengthBytes);

    Ok(Self { Offset, Length })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    assert!(self.Offset <= Self::U40_MAX, "Offset is too large");
    assert!(self.Length <= Self::U40_MAX, "Length is too large");

    let mut Data = [0u8; 10];
    Data[0..5].copy_from_slice(&self.Offset.to_be_bytes()[3..8]);
    Data[5..10].copy_from_slice(&self.Length.to_be_bytes()[3..8]);

    Ar.WriteBytes(&Data)?;

    Ok(())
}

pub fn Offset(&self) -> u64
{
    self.Offset
}

pub fn Length(&self) -> u64
{
    self.Length
}

} // impl FIoOffsetAndLength

/*
================
FIoStoreTocCompressedBlockEntry
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FIoStoreTocCompressedBlockEntry
{
    Offset: u64, // u40
    CompressedSize: u32, // u24
    UncompressedSize: u32, // u24
    CompressionMethodIndex: u8,
}

impl FIoStoreTocCompressedBlockEntry
{
const U40_MAX: u64 = (1 << 40) - 1;
const U24_MAX: u32 = (1 << 24) - 1;

pub fn New(Offset: u64, CompressedSize: u32, UncompressedSize: u32, CompressionMethodIndex: u8) -> Self
{
    assert!(Offset <= Self::U40_MAX, "Offset is too large: {}", Offset);
    assert!(CompressedSize <= Self::U24_MAX, "CompressedSize is too large: {}", CompressedSize);
    assert!(UncompressedSize <= Self::U24_MAX, "UncompressedSize is too large: {}", UncompressedSize);

    Self
    {
        Offset,
        CompressedSize,
        UncompressedSize,
        CompressionMethodIndex
    }
}

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let [OF0, OF1, OF2, OF3, OF4, CS0, CS1, CS2, US0, US1, US2, CMI] = Ar.ReadFixedBytes::<12>()?;

    let Offset = u64::from_le_bytes([OF0, OF1, OF2, OF3, OF4, 0, 0, 0]);
    let CompressedSize = u32::from_le_bytes([CS0, CS1, CS2, 0]);
    let UncompressedSize = u32::from_le_bytes([US0, US1, US2, 0]);

    Ok(Self
    {
        Offset,
        CompressedSize,
        UncompressedSize,
        CompressionMethodIndex: CMI,
    })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    assert!(self.Offset <= Self::U40_MAX, "Offset is too large: {}", self.Offset);
    assert!(self.CompressedSize <= Self::U24_MAX, "CompressedSize is too large: {}", self.CompressedSize);
    assert!(self.UncompressedSize <= Self::U24_MAX, "UncompressedSize is too large: {}", self.UncompressedSize);

    let OF: [u8; 8] = self.Offset.to_le_bytes();
    let CS: [u8; 4] = self.CompressedSize.to_le_bytes();
    let US: [u8; 4] = self.UncompressedSize.to_le_bytes();

    let Data =
        [
            OF[0], OF[1], OF[2], OF[3], OF[4],
            CS[0], CS[1], CS[2],
            US[0], US[1], US[2],
            self.CompressionMethodIndex
        ];

    Ar.WriteBytes(&Data)?;

    Ok(())
}

pub fn Offset(&self) -> u64
{
    self.Offset
}

pub fn CompressedSize(&self) -> u32
{
    self.CompressedSize
}

pub fn UncompressedSize(&self) -> u32
{
    self.UncompressedSize
}

pub fn CompressionMethodIndex(&self) -> u8
{
    self.CompressionMethodIndex
}

} // impl FIoStoreTocCompressedBlockEntry

/*
================
FIoStoreTocEntryMeta
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FIoStoreTocEntryMeta
{
    ChunkHash: FIoChunkHash,
    Flags: FIoStoreTocEntryMetaFlags,
}

impl FIoStoreTocEntryMeta
{

pub fn New(ChunkHash: FIoChunkHash, Flags: FIoStoreTocEntryMetaFlags) -> Self
{
    Self { ChunkHash, Flags }
}

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>, Version: EIoStoreTocVersion) -> Result<Self>
{
    if Version >= EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash
    {
        let HashBytes = Ar.ReadFixedBytes::<20>()?;
        let ChunkHash = FIoChunkHash::FromBytes(HashBytes);
        let Flags = FIoStoreTocEntryMetaFlags::Read(Ar)?;
        Ar.ReadFixedBytes::<3>()?; // Padding

        Ok(Self { ChunkHash, Flags })
    }
    else
    {
        let HashBytes = Ar.ReadFixedBytes::<32>()?;
        let ChunkHash = FIoChunkHash::FromBytes(HashBytes);
        let Flags = FIoStoreTocEntryMetaFlags::Read(Ar)?;

        Ok(Self { ChunkHash, Flags })
    }
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>, Version: EIoStoreTocVersion) -> Result<()>
{
    if Version >= EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash
    {
        let HashBytes = self.ChunkHash.AsBytes::<20>();
        Ar.WriteBytes(HashBytes)?;
        self.Flags.Write(Ar)?;
        Ar.WriteBytes(&[0u8; 3])?; // Padding
    }
    else
    {
        let HashBytes = self.ChunkHash.AsBytes::<32>();
        Ar.WriteBytes(HashBytes)?;
        self.Flags.Write(Ar)?;
    }

    Ok(())
}

pub fn ChunkHash(&self) -> &FIoChunkHash
{
    &self.ChunkHash
}

pub fn Flags(&self) -> FIoStoreTocEntryMetaFlags
{
    self.Flags
}

} // FIoStoreTocEntryMeta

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
EIoContainerFlags
================
*/

bitflags!
{
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct EIoContainerFlags: u8
    {
        const Compressed = 0b00001;
        const Encrypted  = 0b00010;
        const Signed     = 0b00100;
        const Indexed    = 0b01000;
        const OnDemand =   0b10000;
    }
}

impl EIoContainerFlags
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let Bits = Ar.ReadU8()?;

    let Flags = Self::from_bits(Bits)
        .with_context(|| format!("Unsupported EIoContainerFlags value: {Bits:b}"))?;

    Ok(Flags)
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU8(self.bits())?;
    Ok(())
}

} // impl EIoContainerFlags

/*
================
FIoStoreTocEntryMetaFlags
================
*/

bitflags!
{
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FIoStoreTocEntryMetaFlags: u8
    {
        const Compressed   = 1;
        const MemoryMapped = 2;
    }
}

impl FIoStoreTocEntryMetaFlags
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let Bits = Ar.ReadU8()?;

    let Flags = Self::from_bits(Bits)
        .with_context(|| format!("Unsupported FIoStoreTocEntryMetaFlags value: {Bits:b}"))?;

    Ok(Flags)
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU8(self.bits())?;
    Ok(())
}

} // impl FIoStoreTocEntryMetaFlags