use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use anyhow::Result;
use clap::Args;
use detoc::io::FAesKey;
use detoc::common::{EIoChunkType, FGuid};
use detoc::container::{FContainerOptions, FChunkInfo, FIoStoreEnvironment};

#[derive(Args, Debug)]
pub struct FListArgs
{
    #[arg(index = 1, value_name = "UTOC")]
    pub Utoc: PathBuf,

    /// List all chunks, including overridden duplicates in patch containers
    #[arg(long = "all")]
    pub bListAll: bool,

    /// Show chunk content hash
    #[arg(long = "hash")]
    pub bShowHash: bool,

    /// Show package ID
    #[arg(long = "package")]
    pub bShowPackageId: bool,

    /// Show uncompressed chunk size
    #[arg(long = "size")]
    pub bShowSize: bool,

    /// Show mounted chunk path
    #[arg(long = "path")]
    pub bShowPath: bool,
}

pub fn Run(Args: &FListArgs, AesKeys: HashMap<FGuid, FAesKey>, Out: &mut impl Write) -> Result<()>
{
    let Options = FContainerOptions { AesKeys, bParseContainerHeader: false };

    let Env = FIoStoreEnvironment::Open(&Args.Utoc, &Options)?;

    WriteHeader(Args, Out)?;

    if Args.bListAll
    {
        for Chunk in Env.ChunksAll()
        {
            WriteChunkLine(&Chunk, Args, Out)?;
        }
    }
    else
    {
        for Chunk in Env.Chunks()
        {
            WriteChunkLine(&Chunk, Args, Out)?;
        }
    }

    Ok(())
}

fn WriteHeader(Args: &FListArgs, Out: &mut impl Write) -> Result<()>
{
    write!(Out, "Container,ChunkId")?;

    if Args.bShowHash
    {
        write!(Out, ",Hash")?;
    }

    if Args.bShowPackageId
    {
        write!(Out, ",PackageId")?;
    }

    write!(Out, ",ChunkType")?;

    if Args.bShowSize
    {
        write!(Out, ",Size")?;
    }

    if Args.bShowPath
    {
        write!(Out, ",Path")?;
    }

    writeln!(Out)?;

    Ok(())
}

fn WriteChunkLine(Chunk: &FChunkInfo<'_>, Args: &FListArgs, Out: &mut impl Write) -> Result<()>
{
    let ChunkId = Chunk.Id();
    let ChunkType = ChunkId.ChunkType();

    write!(Out, "{},{}", Chunk.Container.Name, ChunkId.ToHexString())?;

    if Args.bShowHash
    {
        write!(Out, ",{}", hex::encode(Chunk.Hash().AsBytes()))?;
    }

    if Args.bShowPackageId
    {
        write!(Out, ",")?;
        if ChunkType == EIoChunkType::ExportBundleData
        {
            write!(Out, "{}", ChunkId.PackageId().Raw())?;
        }
    }

    write!(Out, ",{}", ChunkType.ToString())?;

    if Args.bShowSize
    {
        write!(Out, ",{}", Chunk.Size())?;
    }

    if Args.bShowPath
    {
        write!(Out, ",{}", Chunk.Path().as_deref().unwrap_or(""))?;
    }

    writeln!(Out)?;

    Ok(())
}
