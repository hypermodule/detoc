use std::fs;
use std::path::Path;
use anyhow::{Context, Result};
use sha1::{Sha1, Digest};
use crate::io::FBinaryWriter;

pub struct FEmptyPak;

impl FEmptyPak
{

pub fn Write<P: AsRef<Path>>(PakPath: P, MountPoint: &str) -> Result<()>
{
    let Bytes = Self::Build(MountPoint, 0)?;

    let PakPath = PakPath.as_ref();
    fs::write(PakPath, Bytes)
        .with_context(|| format!("Failed to write empty pak {:?}", PakPath))
}

pub fn Build(MountPoint: &str, PathHashSeed: u64) -> Result<Vec<u8>>
{
    const PAK_FILE_MAGIC: u32 = 0x5A6F12E1;
    const PAK_FILE_VERSION: i32 = 11;
    const COMPRESSION_METHOD_NAME_LENGTH: usize = 32;
    const MAX_COMPRESSION_METHODS: usize = 5;

    const BLANK_PATH_HASH_INDEX: [u8; 8] = [0; 8];
    const BLANK_FULL_DIRECTORY_INDEX: [u8; 4] = [0; 4];
    const PRIMARY_INDEX_FIXED_SIZE: usize = 100;

    let mut Ar = FBinaryWriter::New();

    // Primary index
    Ar.WriteFString(MountPoint)?;                                              // MountPoint
    let PrimaryIndexSize = Ar.Position() as usize + PRIMARY_INDEX_FIXED_SIZE;

    Ar.WriteI32(0)?;                                                           // NumEntries
    Ar.WriteU64(PathHashSeed)?;                                                // PathHashSeed

    Ar.WriteBoolean32(true)?;                                                  // bHasPathHashIndex
    Ar.WriteI64(PrimaryIndexSize as i64)?;                                     // PathHashIndexOffset
    Ar.WriteI64(BLANK_PATH_HASH_INDEX.len() as i64)?;                          // PathHashIndexSize
    Ar.WriteBytes(&Sha1::digest(&BLANK_PATH_HASH_INDEX))?;                     // PathHashIndexHash

    Ar.WriteBoolean32(true)?;                                                  // bHasFullDirectoryIndex
    Ar.WriteI64((PrimaryIndexSize + BLANK_PATH_HASH_INDEX.len()) as i64)?;     // FullDirectoryIndexOffset
    Ar.WriteI64(BLANK_FULL_DIRECTORY_INDEX.len() as i64)?;                     // FullDirectoryIndexSize
    Ar.WriteBytes(&Sha1::digest(&BLANK_FULL_DIRECTORY_INDEX))?;                // FullDirectoryIndexHash

    Ar.WriteByteTArray(&[])?;                                                  // EncodedPakEntries
    Ar.WriteI32(0)?;                                                           // FilesNum

    debug_assert_eq!(Ar.Position() as usize, PrimaryIndexSize);
    let PrimaryIndexHash = Sha1::digest(Ar.AsBytes());

    // Secondary index payloads
    Ar.WriteBytes(&BLANK_PATH_HASH_INDEX)?;                                    // PathHashIndex
    Ar.WriteBytes(&BLANK_FULL_DIRECTORY_INDEX)?;                               // FullDirectoryIndex

    // Footer
    Ar.WriteZeros(16)?;                                                        // EncryptionKeyGuid
    Ar.WriteU8(0)?;                                                            // bEncryptedIndex
    Ar.WriteU32(PAK_FILE_MAGIC)?;                                              // Magic
    Ar.WriteI32(PAK_FILE_VERSION)?;                                            // Version
    Ar.WriteI64(0)?;                                                           // IndexOffset
    Ar.WriteI64(PrimaryIndexSize as i64)?;                                     // IndexSize
    Ar.WriteBytes(&PrimaryIndexHash)?;                                         // IndexHash
    Ar.WriteZeros(COMPRESSION_METHOD_NAME_LENGTH * MAX_COMPRESSION_METHODS)?;  // CompressionMethods

    Ok(Ar.IntoBytes())
}

} // impl FEmptyPak

/*
================
Tests
================
*/

#[cfg(test)]
mod Tests
{

use std::fs;
use super::*;

#[test]
fn TestEmptyEditorPak() -> Result<()>
{
    let ActualPak = FEmptyPak::Build("/", 0x059C7A65)?;
    let ExpectedPak = fs::read("tests/UE5_4/ContainerExample/pakchunk7-Linux.pak")?;
    assert_eq!(ActualPak, ExpectedPak);

    Ok(())
}

#[test]
fn TestEmptyRepakPak() -> Result<()>
{
    let ActualPak = FEmptyPak::Build("../../../", 0)?;
    let ExpectedPak = fs::read("tests/empty.pak")?;
    assert_eq!(ActualPak, ExpectedPak);

    Ok(())
}

} // mod Tests
