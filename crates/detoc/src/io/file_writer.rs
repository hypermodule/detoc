use std::io::{BufWriter, Write};
use anyhow::Result;

pub struct FileWriter<W: Write>
{
    Stream: BufWriter<W>,
    Position: u64,
}

impl<W: Write> FileWriter<W>
{

pub fn FromWriter(Writer: W) -> Self
{
    Self { Stream: BufWriter::new(Writer), Position: 0 }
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

pub fn IntoInner(self) -> Result<W>
{
    Ok(self.Stream.into_inner().map_err(|Error| Error.into_error())?)
}

} // impl FileWriter<W>
