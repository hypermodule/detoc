use std::io::{self, Write};
use std::path::{Path, PathBuf};
use anyhow::{Context, Result};
use tempfile::NamedTempFile;

pub struct FStagedFile
{
    TempFile: NamedTempFile,
    TargetPath: PathBuf,
}

impl FStagedFile
{

pub fn Create(TargetPath: impl Into<PathBuf>) -> Result<Self>
{
    let TargetPath = TargetPath.into();
    let Parent = match TargetPath.parent()
    {
        Some(Parent) if !Parent.as_os_str().is_empty() => Parent,
        _ => Path::new("."),
    };
    let Suffix = match TargetPath.extension().and_then(|Ext| Ext.to_str())
    {
        Some(Ext) => format!(".{}.tmp", Ext),
        None => ".tmp".to_string(),
    };

    let TempFile = tempfile::Builder::new()
        .prefix(".detoc-")
        .suffix(&Suffix)
        .tempfile_in(Parent)
        .with_context(|| format!("Failed to create temporary file for '{}'", TargetPath.display()))?;

    Ok(Self { TempFile, TargetPath })
}

pub fn StageBytes(TargetPath: impl Into<PathBuf>, Bytes: &[u8]) -> Result<Self>
{
    let mut Staged = Self::Create(TargetPath)?;
    Staged.TempFile.write_all(Bytes)
        .with_context(|| format!("Failed to write temporary file for '{}'", Staged.TargetPath.display()))?;

    Ok(Staged)
}

pub fn Commit(self) -> Result<()>
{
    self.TempFile.persist(&self.TargetPath)
        .map_err(|Error| Error.error)
        .with_context(|| format!("Failed to persist '{}'", self.TargetPath.display()))?;

    Ok(())
}

} // impl FStagedFile

impl Write for FStagedFile
{

fn write(&mut self, Buf: &[u8]) -> io::Result<usize>
{
    self.TempFile.write(Buf)
}

fn flush(&mut self) -> io::Result<()>
{
    self.TempFile.flush()
}

} // impl Write for FStagedFile

