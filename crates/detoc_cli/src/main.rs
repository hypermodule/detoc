#![allow(non_snake_case, non_upper_case_globals)]

mod commands;

use std::collections::HashMap;
use std::io::{self, BufWriter, Write};
use anyhow::Result;
use clap::{Parser, Subcommand};
use detoc::io::AesKey;
use detoc::common::FGuid;
use detoc::container::FIoStoreEnvironment;

#[derive(Parser, Debug)]
#[command(name = "detoc", version)]
pub struct CliArgs
{
    #[arg(short = 'a', long = "aes-key", global = true, value_parser = ParseAesKey)]
    pub AesKey: Option<AesKey>,

    #[command(subcommand)]
    pub Command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command
{
    /// Show info for .utoc (or directory of .utoc files)
    #[command(name = "info")]
    Info(commands::info::InfoArgs),

    /// List chunks in .utoc or directory
    #[command(name = "list")]
    List(commands::list::ListArgs),

    /// Extract assets from directory of .utoc files
    #[command(name = "unpack")]
    Unpack(commands::unpack::UnpackArgs),
}

fn ParseAesKey(Value: &str) -> Result<AesKey>
{
    AesKey::FromHexString(Value)
}

fn main() -> Result<()>
{
    let Args = CliArgs::parse();

    // TODO: Add support for multiple keys
    let mut AesKeys = HashMap::new();
    if let Some(Key) = Args.AesKey
    {
        AesKeys.insert(FGuid::default(), Key);
    }

    match Args.Command
    {
        Command::Info(InfoArgs) =>
        {
            let bIsDirectory = InfoArgs.Path.is_dir();
            let Env = FIoStoreEnvironment::Open(&InfoArgs.Path, &AesKeys)?;
            let mut Out = BufWriter::new(io::stdout().lock());
            commands::info::Run(&Env, bIsDirectory, &mut Out)?;
            Out.flush()?;
        }
        Command::List(ListArgs) =>
        {
            let Env = FIoStoreEnvironment::Open(&ListArgs.Utoc, &AesKeys)?;
            let mut Out = BufWriter::new(io::stdout().lock());
            commands::list::Run(&Env, &ListArgs, &mut Out)?;
            Out.flush()?;
        }
        Command::Unpack(UnpackArgs) =>
        {
            commands::unpack::Run(&UnpackArgs, &AesKeys)?;
        }
    }

    Ok(())
}
