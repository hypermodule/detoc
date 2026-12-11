use std::collections::HashMap;
use std::path::PathBuf;
use clap::Args;
use anyhow::{bail, Result, Context, ensure};
use detoc::common::{FGuid, FIoChunkId};
use detoc::container::{FContainerOptions, FIoStoreEnvironment};
use detoc::io::FAesKey;

#[derive(Debug, Args)]
pub struct FChunkArgs
{
    #[arg(index = 1, value_name = "PATH")]
    pub Input: PathBuf,

    #[arg(index = 2, value_name = "CHUNK_ID", value_parser = ParseChunkId)]
    pub ChunkId: FIoChunkId,

    /// Output path
    #[arg(short = 'o', long = "output")]
    pub Output: Option<PathBuf>,
}

pub fn Run(Args: &FChunkArgs, AesKeys: HashMap<FGuid, FAesKey>) -> Result<()>
{
    if !Args.Input.exists()
    {
        bail!("Cannot extract from '{}': No such file or directory", Args.Input.display());
    }

    let Options = FContainerOptions { AesKeys, bParseContainerHeader: false };
    let Env = FIoStoreEnvironment::Open(&Args.Input, &Options)?;
    ensure!(!Env.Containers.is_empty(), "No .utoc containers found in '{}'", Args.Input.display());

    let Chunk = Env.ReadChunk(Args.ChunkId)?;

    let OutPath = match &Args.Output
    {
        Some(Path) => Path.clone(),
        None => PathBuf::from(format!("{}.bin", Args.ChunkId.ToHexString())),
    };

    if let Some(Parent) = OutPath.parent() && !Parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(Parent)
            .with_context(|| format!("Failed to create directory '{}'", Parent.display()))?;
    }

    std::fs::write(&OutPath, Chunk)
        .with_context(|| format!("Failed to write file '{}'", OutPath.display()))?;

    Ok(())
}

fn ParseChunkId(Value: &str) -> Result<FIoChunkId>
{
    FIoChunkId::FromHexString(Value)
}
