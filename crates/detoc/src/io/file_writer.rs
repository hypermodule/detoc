use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use anyhow::Result;

pub struct FileWriter
{
    Stream: BufWriter<File>,
    Position: u64,
}

impl FileWriter
{

pub fn Create(Path: impl AsRef<Path>) -> Result<Self>
{
    let File = File::create(Path)?;
    Ok(Self { Stream: BufWriter::new(File), Position: 0 })
}

pub fn Position(&self) -> u64
{
    self.Position
}

pub fn WriteBytes(&mut self, Bytes: &[u8]) -> Result<()>
{
    self.Stream.write_all(Bytes)?;
    self.Position += Bytes.len() as u64;
    Ok(())
}

pub fn Flush(&mut self) -> Result<()>
{
    self.Stream.flush()?;
    Ok(())
}

} // impl FileWriter
