use std::io::Write;
use std::path::PathBuf;
use anyhow::Result;
use clap::Args;
use detoc::container::FIoStoreEnvironment;

#[derive(Args, Debug)]
pub struct ListArgs
{
    #[arg(index = 1, value_name = "UTOC")]
    pub Utoc: PathBuf,

    /// List all chunks including overridden duplicates in patch containers
    #[arg(long = "all")]
    pub All: bool,

    /// Show chunk content hash
    #[arg(long = "hash")]
    pub Hash: bool,

    /// Show package ID
    #[arg(long = "package")]
    pub Package: bool,

    /// Show uncompressed chunk size
    #[arg(long = "size")]
    pub Size: bool,

    /// Show mounted chunk path
    #[arg(long = "path")]
    pub Path: bool,

    /// Show package store entry
    #[arg(long = "store")]
    pub Store: bool,
}

pub fn Run(_Env: &FIoStoreEnvironment, _Args: &ListArgs, _Out: &mut impl Write) -> Result<()>
{
    Ok(())
}
