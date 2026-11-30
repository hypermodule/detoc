use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write;
use std::path::PathBuf;
use anyhow::Result;
use clap::Args;
use detoc::io::AesKey;
use detoc::common::{EIoChunkType, FGuid};
use detoc::container::{ContainerOptions, FChunkInfo, FIoStoreEnvironment};

#[derive(Args, Debug)]
pub struct ListArgs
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

    /// Show package store entry
    #[arg(long = "store")]
    pub bShowStoreEntry: bool,
}

// TODO: Piping into `head` gives an error?!
pub fn Run(Args: &ListArgs, AesKeys: HashMap<FGuid, AesKey>, Out: &mut impl Write) -> Result<()>
{
    let Options = ContainerOptions { AesKeys, bParseContainerHeader: Args.bShowStoreEntry };
    
    let Env = FIoStoreEnvironment::Open(&Args.Utoc, &Options)?;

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

fn WriteChunkLine(Chunk: &FChunkInfo<'_>, Args: &ListArgs, Out: &mut impl Write) -> Result<()>
{
    let ChunkId = Chunk.Id();
    let ChunkType = ChunkId.ChunkType();

    let mut Line = String::new();

    // TODO: Add column headers?

    write!(&mut Line, "{:30}", Chunk.Container.Name)?;
    write!(&mut Line, " {}", hex::encode(ChunkId.AsBytes()))?;

    if Args.bShowHash
    {
        let HashHex = hex::encode(Chunk.HashBytes());
        write!(&mut Line, " {}", HashHex)?;
    }

    if Args.bShowPackageId
    {
        let PackageId: Cow<'static, str> = if ChunkType == EIoChunkType::ExportBundleData
        {
            ChunkId.PackageId().Raw().to_string().into()
        }
        else
        {
            "-".into()
        };

        write!(&mut Line, " {:20}", PackageId)?;
    }

    write!(&mut Line, " {:20}", ChunkType.ToString())?;

    if Args.bShowSize
    {
        write!(&mut Line, " {:10}", Chunk.Size())?;
    }

    if Args.bShowPath
    {
        let Path = Chunk.Path();
        write!(&mut Line, " {}", Path.as_deref().unwrap_or("-"))?;
    }

    if Args.bShowStoreEntry
    {
        if ChunkType == EIoChunkType::ExportBundleData
        {
            match Chunk.Container.PackageStoreEntry(ChunkId.PackageId())
            {
                Some(Entry) => write!(&mut Line, " {:?}", Entry)?,
                None => write!(&mut Line, " -")?,
            }
        }
        else
        {
            write!(&mut Line, " -")?;
        }
    }

    writeln!(Out, "{}", Line)?;

    Ok(())
}
