use std::io::Write;
use std::path::PathBuf;
use anyhow::Result;
use clap::Args;
use detoc::container::FIoStoreEnvironment;

#[derive(Args, Debug)]
pub struct InfoArgs
{
    #[arg(index = 1, value_name = "PATH")]
    pub Path: PathBuf,
}

pub fn Run(_Env: &FIoStoreEnvironment, _IsDirectory: bool, _Out: &mut impl Write) -> Result<()>
{
    Ok(())
}
