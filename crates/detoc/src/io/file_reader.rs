use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use anyhow::{bail, Result};

pub struct FileReader
{
    File: File,
    Length: u64,
}

impl FileReader
{

pub fn Open(Path: impl AsRef<Path>) -> Result<Self>
{
    let mut File = File::open(Path)?;
    let Length = File.seek(SeekFrom::End(0))?;
    File.seek(SeekFrom::Start(0))?;

    Ok(Self { File, Length })
}

pub fn Length(&self) -> u64
{
    self.Length
}

pub fn ReadAt(&mut self, Offset: u64, Buffer: &mut [u8]) -> Result<()>
{
    let End = Offset.saturating_add(Buffer.len() as u64);
    if End > self.Length
    {
        bail!(
            "Attempted to read {} bytes at offset {}, but file length is {}",
            Buffer.len(),
            Offset,
            self.Length
        );
    }

    self.File.seek(SeekFrom::Start(Offset))?;
    self.File.read_exact(Buffer)?;
    
    Ok(())
}

} // impl FileReader
