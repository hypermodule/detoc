use std::fs::File;
use std::path::Path;
use anyhow::{bail, Context, Result};

#[derive(Debug)]
pub struct FileReader
{
    File: File,
    Length: u64,
}

impl FileReader
{

pub fn Open(Path: impl AsRef<Path>) -> Result<Self>
{
    let Path = Path.as_ref();
    let File = File::open(Path).with_context(|| format!("Failed to open {:?}", Path))?;
    let Length = File.metadata()?.len();

    Ok(Self { File, Length })
}

pub fn Length(&self) -> u64
{
    self.Length
}

pub fn ReadAt(&self, Offset: u64, Buffer: &mut [u8]) -> Result<()>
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

    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        self.File.read_exact_at(Buffer, Offset)?;
    }

    #[cfg(windows)]
    {
        use std::io::{Error, ErrorKind};
        use std::os::windows::fs::FileExt;

        let mut Offset = Offset;
        let mut Buffer = Buffer;
        while !Buffer.is_empty()
        {
            match self.File.seek_read(Buffer, Offset)
            {
                Ok(0) => return Err(Error::from(ErrorKind::UnexpectedEof).into()),
                Ok(BytesRead) =>
                {
                    Buffer = &mut Buffer[BytesRead..];
                    Offset += BytesRead as u64;
                }
                Err(Error) if Error.kind() == ErrorKind::Interrupted => {}
                Err(Error) => return Err(Error.into()),
            }
        }
    }

    Ok(())
}

} // impl FileReader
